//! Interrupt network waits on an Android network change or a user stop.
//! Generation IDs keep late callbacks from an earlier service out of the new one.
use crate::Result;
#[cfg(any(target_os = "linux", target_os = "android"))]
use std::os::fd::{FromRawFd, OwnedFd};
use std::{
    collections::BTreeMap,
    os::fd::{AsRawFd, RawFd},
    sync::{
        atomic::{AtomicBool, AtomicI64, Ordering},
        Arc, Mutex, Weak,
    },
    time::{Duration, Instant},
};

static NEXT: AtomicI64 = AtomicI64::new(1);
static ACTIVE: Mutex<Weak<Signal>> = Mutex::new(Weak::new());
const ERROR: &str = "VPN: Cannot open wake descriptor";

#[derive(Default)]
struct Paths {
    networks: BTreeMap<i64, i32>,
    initialized: bool,
    changed: bool,
}
impl Paths {
    fn update(&mut self, id: i64, rank: i32) -> bool {
        let best = |m: &BTreeMap<i64, i32>| m.iter().max_by_key(|(_, v)| *v).map(|(k, _)| *k);
        let old = best(&self.networks);
        if rank == 0 {
            self.networks.remove(&id);
        } else {
            self.networks.insert(id, rank);
        }
        let new = best(&self.networks);
        let wake = self.initialized && old != new;
        self.initialized |= new.is_some();
        self.changed |= wake;
        wake
    }
}

pub struct Signal {
    pub id: i64,
    stop: AtomicBool,
    paths: Mutex<Paths>,
    #[cfg(any(target_os = "linux", target_os = "android"))]
    event: OwnedFd,
    #[cfg(not(any(target_os = "linux", target_os = "android")))]
    pair: (
        std::os::unix::net::UnixDatagram,
        std::os::unix::net::UnixDatagram,
    ),
}

impl Signal {
    fn new() -> Result<Self> {
        #[cfg(any(target_os = "linux", target_os = "android"))]
        let event = {
            // SAFETY: eventfd returns a newly owned descriptor or a negative error code.
            let fd = unsafe { libc::eventfd(0, libc::EFD_NONBLOCK | libc::EFD_CLOEXEC) };
            if fd < 0 {
                return Err(ERROR);
            }
            unsafe { OwnedFd::from_raw_fd(fd) }
        };
        #[cfg(not(any(target_os = "linux", target_os = "android")))]
        let pair = {
            let p = std::os::unix::net::UnixDatagram::pair().map_err(|_| ERROR)?;
            p.0.set_nonblocking(true).map_err(|_| ERROR)?;
            p.1.set_nonblocking(true).map_err(|_| ERROR)?;
            p
        };
        Ok(Self {
            id: NEXT.fetch_add(1, Ordering::Relaxed),
            stop: AtomicBool::new(false),
            paths: Mutex::default(),
            #[cfg(any(target_os = "linux", target_os = "android"))]
            event,
            #[cfg(not(any(target_os = "linux", target_os = "android")))]
            pair,
        })
    }
    pub fn register() -> Result<Arc<Self>> {
        let s = Arc::new(Self::new()?);
        let mut current = ACTIVE.lock().map_err(|_| ERROR)?;
        if let Some(prev) = current.upgrade() {
            prev.signal(0, -1)
        }
        *current = Arc::downgrade(&s);
        Ok(s)
    }
    pub fn fd(&self) -> RawFd {
        #[cfg(any(target_os = "linux", target_os = "android"))]
        return self.event.as_raw_fd();
        #[cfg(not(any(target_os = "linux", target_os = "android")))]
        return self.pair.0.as_raw_fd();
    }
    fn signal(&self, network: i64, rank: i32) {
        // Serialize the state change and its wakeup with the reader's drain.
        let mut paths = self.paths.lock().unwrap_or_else(|e| e.into_inner());
        if rank < 0 {
            self.stop.store(true, Ordering::Release)
        } else if !paths.update(network, rank) {
            return;
        }
        #[cfg(any(target_os = "linux", target_os = "android"))]
        let fd = self.fd();
        #[cfg(not(any(target_os = "linux", target_os = "android")))]
        let fd = self.pair.1.as_raw_fd();
        // SAFETY: the native-endian event value is exactly eight bytes.
        // A full nonblocking descriptor is already readable.
        let value = 1u64.to_ne_bytes();
        while unsafe { libc::write(fd, value.as_ptr().cast(), 8) } < 0
            && std::io::Error::last_os_error().kind() == std::io::ErrorKind::Interrupted
        {}
    }
    pub fn stopped(&self) -> bool {
        self.stop.load(Ordering::Acquire)
    }
    pub fn wait(&self, interval: Duration) -> Result<()> {
        let start = Instant::now();
        let mut p = libc::pollfd {
            fd: self.fd(),
            events: libc::POLLIN,
            revents: 0,
        };
        while !self.stopped() && start.elapsed() < interval {
            let ms = interval
                .saturating_sub(start.elapsed())
                .as_millis()
                .clamp(1, i32::MAX as u128);
            // SAFETY: p is a single initialized descriptor for this entire call.
            let n = unsafe { libc::poll(&mut p, 1, ms as i32) };
            if n > 0 {
                break;
            }
            if n < 0 && std::io::Error::last_os_error().kind() != std::io::ErrorKind::Interrupted {
                return Err(ERROR);
            }
        }
        Ok(())
    }
    pub fn handover(&self) -> Result<bool> {
        self.handover_with_poll(Duration::from_secs(30))
    }
    fn handover_with_poll(&self, poll_interval: Duration) -> Result<bool> {
        let mut retry = false;
        loop {
            let offline = {
                let mut state = self.paths.lock().map_err(|_| ERROR)?;
                if self.stopped() {
                    return Ok(false);
                }
                if state.changed {
                    retry = true;
                    state.changed = false;
                    let mut bytes = [0u8; 8];
                    // SAFETY: a valid writable buffer, one reader, nonblocking descriptor.
                    while unsafe { libc::read(self.fd(), bytes.as_mut_ptr().cast(), 8) } > 0 {}
                }
                // After observing a validated path, do not reopen sockets until
                // a replacement exists. A timer is not evidence of connectivity.
                state.initialized && state.networks.is_empty()
            };
            if self.stopped() {
                return Ok(false);
            }
            if !offline {
                return Ok(retry);
            }
            // Wake on path restoration or explicit stop. The timeout only
            // bounds the poll; it never permits an offline reconnect.
            self.wait(poll_interval)?;
        }
    }
}

#[no_mangle]
pub extern "system" fn Java_kittoku_osc_io_NativeClient_signal(
    _: jni::JNIEnv,
    _: jni::objects::JObject,
    id: i64,
    network: i64,
    rank: i32,
) {
    if let Some(s) = ACTIVE
        .lock()
        .ok()
        .and_then(|p| p.upgrade())
        .filter(|s| s.id == id)
    {
        s.signal(network, rank)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn wake_interrupts_idle_and_stop_wins_over_handover() {
        let s = Arc::new(Signal::new().unwrap());
        let control = s.clone();
        let t = std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(15));
            control.signal(0, -1)
        });
        let now = Instant::now();
        s.wait(Duration::from_secs(20)).unwrap();
        assert!(s.stopped() && now.elapsed() < Duration::from_secs(1));
        t.join().unwrap();
    }
    #[test]
    fn losing_the_only_route_waits_for_a_replacement() {
        let s = Arc::new(Signal::new().unwrap());
        s.signal(2, 2);
        s.signal(2, 0);
        let phone = s.clone();
        let t = std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(10));
            phone.signal(3, 1)
        });
        assert!(s.handover().unwrap());
        t.join().unwrap();
        assert!(!s.handover().unwrap());
    }
    #[test]
    fn offline_poll_timeout_does_not_reopen_socket() {
        let s = Arc::new(Signal::new().unwrap());
        s.signal(2, 2);
        s.signal(2, 0);
        let phone = s.clone();
        let t = std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(40));
            phone.signal(3, 1);
        });
        let now = Instant::now();
        assert!(s.handover_with_poll(Duration::from_millis(5)).unwrap());
        assert!(now.elapsed() >= Duration::from_millis(35));
        t.join().unwrap();
        assert!(!s.handover().unwrap());
    }
    #[test]
    fn explicit_stop_cancels_wait_after_last_path_lost() {
        let s = Arc::new(Signal::new().unwrap());
        s.signal(2, 2);
        s.signal(2, 0);
        let phone = s.clone();
        let t = std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(15));
            phone.signal(0, -1);
        });
        let now = Instant::now();
        assert!(!s.handover().unwrap());
        assert!(s.stopped() && now.elapsed() < Duration::from_secs(1));
        t.join().unwrap();
    }
    #[test]
    fn validated_underlay_change_only_once() {
        let s = Signal::new().unwrap();
        s.signal(1, 1);
        assert!(!s.handover().unwrap());
        s.signal(2, 2);
        assert!(s.handover().unwrap());
        s.signal(2, 2);
        assert!(!s.handover().unwrap());
        s.signal(2, 0);
        assert!(s.handover().unwrap());
        s.signal(2, 2);
        s.signal(0, -1);
        assert!(!s.handover().unwrap());
    }
}
