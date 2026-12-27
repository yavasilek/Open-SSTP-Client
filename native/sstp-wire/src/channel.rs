//! The TLS state and both directions of TUN traffic live on one Rust thread.
//! Never hold the TLS connection across a blocking read while a TUN packet waits.
use crate::{
    config::Network,
    tls::{self, Tls},
    traffic::Meter,
    transport,
    tunnel::Tunnel,
    Result,
};
use socket2::{Domain, Protocol, Socket, Type};
use std::{
    io::{self, ErrorKind, Read, Write},
    net::{TcpStream, ToSocketAddrs},
    os::fd::{AsRawFd, RawFd},
    sync::Arc,
    time::{Duration, Instant},
};

const TIMEOUT: Duration = Duration::from_secs(10);

const WRITE_ERROR: &str = "SSL: Socket write failed";

pub trait SocketControl {
    fn protect(&mut self, fd: RawFd) -> Result<()>;
    fn check_cancelled(&mut self) -> Result<()>;
    fn wake_fd(&self) -> RawFd {
        -1
    }
}

fn poll(
    socket: RawFd,
    events: libc::c_short,
    tun: Option<RawFd>,
    wake: RawFd,
    timeout: Duration,
) -> Result<(libc::c_short, bool)> {
    let mut fds = [
        libc::pollfd {
            fd: socket,
            events,
            revents: 0,
        },
        libc::pollfd {
            fd: tun.unwrap_or(-1),
            events: libc::POLLIN,
            revents: 0,
        },
        libc::pollfd {
            fd: wake,
            events: libc::POLLIN,
            revents: 0,
        },
    ];
    let ms = timeout.as_millis().min(i32::MAX as u128) as i32;
    // SAFETY: fds contains exactly three initialized pollfds. Owners are kept
    // alive by the caller. A negative descriptor is ignored by poll.
    let count = unsafe { libc::poll(fds.as_mut_ptr(), 3, ms) };
    if count < 0 {
        if io::Error::last_os_error().kind() == ErrorKind::Interrupted {
            return Ok((0, false));
        }
        return Err("VPN: Socket poll failed");
    }
    if fds[2].revents != 0 {
        return Err("VPN: Interrupted");
    }
    if fds[1].revents & (libc::POLLERR | libc::POLLHUP | libc::POLLNVAL) != 0 {
        return Err("VPN: Tunnel closed");
    }
    if fds[0].revents & libc::POLLNVAL != 0 {
        return Err("SSL: Invalid socket");
    }
    Ok((fds[0].revents, fds[1].revents & libc::POLLIN != 0))
}

fn blocked(e: &io::Error) -> bool {
    matches!(e.kind(), ErrorKind::WouldBlock | ErrorKind::Interrupted)
}

// Reuse idle TLS input space without waiting for the next TUN datagram.
fn batch(
    tun: &mut Tunnel,
    buf: &mut [u8],
    mtu: usize,
    v4: bool,
    v6: bool,
) -> Result<(usize, usize)> {
    let (mut used, mut bytes) = (0, 0);
    for _ in 0..8 {
        let Some(slot) = buf.get_mut(used..used + 8 + mtu) else {
            break;
        };
        let Some(n) = tun.read_ready(&mut slot[8..])? else {
            break;
        };
        if transport::wrap_ip(&mut slot[..8 + n], v4, v6)? {
            used += 8 + n;
            bytes += n;
        }
        if !tun.nonblocking() {
            break;
        }
    }
    Ok((used, bytes))
}

struct Interface {
    tun: Tunnel,
    meter: Arc<Meter>,
    since: Instant,
    mtu: usize,
    ipv4: bool,
    ipv6: bool,
}

pub struct Channel {
    tcp: TcpStream,
    pub tls: Option<Tls>,
    interface: Option<Interface>,
    stalled: Option<Instant>,
}

impl Channel {
    pub fn connect(host: &str, port: i32, platform: &mut impl SocketControl) -> Result<Self> {
        let addresses = (host, port as u16)
            .to_socket_addrs()
            .map_err(|_| "SSL: DNS lookup failed")?;
        let start = Instant::now();
        for addr in addresses {
            platform.check_cancelled()?;
            let Ok(sock) =
                Socket::new(Domain::for_address(addr), Type::STREAM, Some(Protocol::TCP))
            else {
                continue;
            };
            sock.set_nonblocking(true)
                .map_err(|_| "SSL: Cannot configure TCP")?;
            // Android must exempt the socket before the first outgoing SYN.
            platform.protect(sock.as_raw_fd())?;
            if let Err(e) = sock.connect(&addr.into()) {
                if e.raw_os_error() != Some(libc::EINPROGRESS) {
                    continue;
                }
                loop {
                    platform.check_cancelled()?;
                    if start.elapsed() >= TIMEOUT {
                        return Err("SSL: TCP connection timed out");
                    }
                    if poll(
                        sock.as_raw_fd(),
                        libc::POLLOUT,
                        None,
                        platform.wake_fd(),
                        TIMEOUT.saturating_sub(start.elapsed()),
                    )?
                    .0 != 0
                    {
                        break;
                    }
                }
                if !matches!(sock.take_error(), Ok(None)) {
                    continue;
                }
            }
            let tcp: TcpStream = sock.into();
            let _ = tcp.set_nodelay(true);
            return Ok(Self {
                tcp,
                tls: None,
                interface: None,
                stalled: None,
            });
        }
        Err("SSL: Cannot connect to server")
    }

    pub fn activate(&mut self, fd: RawFd, plan: &Network) -> Result<()> {
        let mtu = usize::from(plan.mtu);
        if !(68..=2000).contains(&mtu) {
            return Err("IP: Invalid MTU");
        }
        self.interface = Some(Interface {
            tun: Tunnel::duplicate(fd)?,
            meter: Meter::start(),
            since: Instant::now(),
            mtu,
            ipv4: plan.addresses.iter().any(|(ip, _)| ip.is_ipv4()),
            ipv6: plan.addresses.iter().any(|(ip, _)| ip.is_ipv6()),
        });
        Ok(())
    }

    pub fn diagnostic(&self) -> Option<String> {
        let iface = self.interface.as_ref()?;
        Some(iface.meter.diagnostic(iface.since.elapsed().as_secs()))
    }

    pub fn deliver(&mut self, packet: &[u8]) -> Result<()> {
        let iface = self.interface.as_mut().ok_or("IP: Missing tunnel")?;
        iface.tun.write(packet)?;
        iface.meter.received(packet.len());
        Ok(())
    }

    fn flush_tls(&mut self) -> Result<()> {
        let Some(tls) = &mut self.tls else {
            return Ok(());
        };
        while tls.connection.wants_write() {
            match tls.connection.write_tls(&mut self.tcp) {
                Ok(0) => return Err(WRITE_ERROR),
                Ok(_) => self.stalled = None,
                Err(e) if blocked(&e) => {
                    if self.stalled.get_or_insert_with(Instant::now).elapsed() >= TIMEOUT {
                        return Err("SSL: Write timeout");
                    }
                    break;
                }
                Err(_) => return Err(WRITE_ERROR),
            }
        }
        Ok(())
    }

    fn receive_tls(&mut self) -> Result<()> {
        let tls = self.tls.as_mut().ok_or("SSL: TLS not started")?;
        match tls.connection.read_tls(&mut self.tcp) {
            Ok(0) => return Err("SSTP_CONTROL: Connection closed by server"),
            Ok(_) => {
                tls.connection
                    .process_new_packets()
                    .map_err(tls::describe)?;
            }
            Err(e) if blocked(&e) => (),
            Err(_) => return Err("SSL: Socket read failed"),
        }
        self.flush_tls()
    }

    pub fn handshake(&mut self, tls: Tls, platform: &mut impl SocketControl) -> Result<Vec<u8>> {
        self.tls = Some(tls);
        let start = Instant::now();
        self.flush_tls()?;
        loop {
            platform.check_cancelled()?;
            if start.elapsed() >= TIMEOUT {
                return Err("SSL: TLS handshake timed out");
            }
            let tls = self.tls.as_ref().ok_or("SSL: TLS not started")?;
            if !tls.connection.is_handshaking() && !tls.connection.wants_write() {
                return tls.peer();
            }
            let events = if tls.connection.wants_write() {
                libc::POLLOUT
            } else {
                libc::POLLIN
            };
            if poll(
                self.tcp.as_raw_fd(),
                events,
                None,
                platform.wake_fd(),
                TIMEOUT.saturating_sub(start.elapsed()),
            )?
            .0 == 0
            {
                continue;
            }
            if events == libc::POLLOUT {
                self.flush_tls()?;
            } else {
                self.receive_tls()?;
            }
        }
    }

    pub fn send(&mut self, mut data: &[u8], platform: &mut impl SocketControl) -> Result<()> {
        if let Some(tls) = &mut self.tls {
            tls.connection
                .writer()
                .write_all(data)
                .map_err(|_| WRITE_ERROR)?;
            return self.flush_tls();
        }
        // Only the proxy CONNECT request precedes the handshake.
        let start = Instant::now();
        while !data.is_empty() {
            platform.check_cancelled()?;
            if start.elapsed() >= TIMEOUT {
                return Err("PROXY: Write timeout");
            }
            match self.tcp.write(data) {
                Ok(0) => return Err("PROXY: Socket closed"),
                Ok(n) => data = &data[n..],
                Err(e) if blocked(&e) => {
                    poll(
                        self.tcp.as_raw_fd(),
                        libc::POLLOUT,
                        None,
                        platform.wake_fd(),
                        TIMEOUT.saturating_sub(start.elapsed()),
                    )?;
                }
                Err(_) => return Err("PROXY: Socket write failed"),
            }
        }
        Ok(())
    }

    pub fn read(
        &mut self,
        buf: &mut [u8],
        platform: &mut impl SocketControl,
        timeout: Duration,
    ) -> Result<i32> {
        if let Some(tls) = &mut self.tls {
            match tls.connection.reader().read(buf) {
                Ok(0) => return Ok(-1),
                Ok(n) => return Ok(n as i32),
                Err(e) if blocked(&e) => (),
                Err(_) => return Err("SSL: TLS read failed"),
            }
        }
        // Backpressure applies only to the TUN uplink. Always allow inbound
        // packets, TLS control messages and SSTP timers to make progress.
        let writing = self
            .tls
            .as_ref()
            .is_some_and(|t| t.connection.wants_write());
        let events = if writing {
            libc::POLLIN | libc::POLLOUT
        } else {
            libc::POLLIN
        };
        let tun = self
            .interface
            .as_ref()
            .filter(|_| !writing)
            .map(|t| t.tun.fd());
        let wait = self.stalled.map_or(timeout, |s| {
            timeout.min(TIMEOUT.saturating_sub(s.elapsed()))
        });
        let (ready, outgoing) =
            match poll(self.tcp.as_raw_fd(), events, tun, platform.wake_fd(), wait) {
                Err("VPN: Interrupted") => return Ok(-2),
                result => result?,
            };
        if writing {
            self.flush_tls()?;
        }
        if ready & (libc::POLLIN | libc::POLLERR | libc::POLLHUP) != 0 {
            if self.tls.is_some() {
                self.receive_tls()?;
            } else {
                return match self.tcp.read(buf) {
                    Ok(0) => Ok(-1),
                    Ok(n) => Ok(n as i32),
                    Err(e) if blocked(&e) => Ok(0),
                    Err(_) => Err("PROXY: Socket read failed"),
                };
            }
        }
        if let Some(iface) = self.interface.as_mut().filter(|_| outgoing) {
            let mut fallback;
            let scratch = if buf.len() < iface.mtu + 8 {
                fallback = [0; 2008];
                &mut fallback[..]
            } else {
                buf
            };
            let (used, bytes) = batch(&mut iface.tun, scratch, iface.mtu, iface.ipv4, iface.ipv6)?;
            if used > 0 {
                self.send(&scratch[..used], platform)?;
                if let Some(iface) = &self.interface {
                    iface.meter.sent(bytes);
                }
            }
        }
        // Yield to the session clock before draining the next record.
        Ok(0)
    }

    pub fn close(&mut self) {
        if let Some(tls) = &mut self.tls {
            if !tls.connection.is_handshaking() {
                tls.connection.send_close_notify();
                let _ = self.flush_tls();
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::unix::net::UnixDatagram;
    #[test]
    fn bursts_preserve_datagram_boundaries_and_are_bounded() {
        let (a, b) = UnixDatagram::pair().unwrap();
        b.set_nonblocking(true).unwrap();
        let mut tun = Tunnel::duplicate(b.as_raw_fd()).unwrap();
        let mut frame = [0; 20];
        frame[0] = 0x45;
        frame[3] = 20;
        for n in 0..9 {
            frame[19] = n;
            a.send(&frame).unwrap();
        }
        let mut buf = [0; 500];
        assert_eq!(batch(&mut tun, &mut buf, 20, true, false), Ok((224, 160)));
        for n in 0..8 {
            assert_eq!(buf[n * 28 + 27], n as u8);
        }
        assert_eq!(batch(&mut tun, &mut buf, 20, true, false), Ok((28, 20)));
        assert_eq!(buf[27], 8);
    }
    #[test]
    #[ignore = "Local TUN batch benchmark"]
    fn benchmark_tun_bursts() {
        for width in [1, 8] {
            let (a, b) = UnixDatagram::pair().unwrap();
            b.set_nonblocking(true).unwrap();
            let mut tun = Tunnel::duplicate(b.as_raw_fd()).unwrap();
            let mut frame = [0; 1400];
            frame[0] = 0x45;
            frame[2..4].copy_from_slice(&1400u16.to_be_bytes());
            let mut buf = vec![0; 1408 * width];
            let mut batches = 0;
            let mut bytes = 0;
            for _ in 0..10000 {
                for _ in 0..8 {
                    a.send(&frame).unwrap();
                }
                for _ in 0..8 / width {
                    bytes += batch(&mut tun, &mut buf, 1400, true, false).unwrap().1;
                    batches += 1;
                }
            }
            assert_eq!(bytes, 112_000_000);
            println!("width={width} bytes={bytes} batches={batches}");
        }
    }
}
