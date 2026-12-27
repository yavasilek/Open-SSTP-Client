//! Android owns the ParcelFileDescriptor. The native poll loop owns a single
//! duplicate for reading and writing, dropped before the Android interface.
use crate::Result;
use std::{
    fs::File,
    io::{Error, ErrorKind, Read, Write},
    os::fd::{AsRawFd, FromRawFd, RawFd},
};

pub struct Tunnel(File, bool);

impl Tunnel {
    pub fn duplicate(fd: RawFd) -> Result<Self> {
        // SAFETY: fcntl validates the integer descriptor. F_DUPFD_CLOEXEC
        // returns a new owned descriptor or a negative error code.
        let owned = unsafe { libc::fcntl(fd, libc::F_DUPFD_CLOEXEC, 0) };
        if owned < 0 {
            return Err("VPN: Invalid tunnel descriptor");
        }
        // SAFETY: the successful duplicate has no other owner.
        let file = unsafe { File::from_raw_fd(owned) };
        // SAFETY: the duplicate is valid for this call.
        let flags = unsafe { libc::fcntl(owned, libc::F_GETFL) };
        Ok(Self(file, flags >= 0 && flags & libc::O_NONBLOCK != 0))
    }

    pub fn nonblocking(&self) -> bool {
        self.1
    }

    fn ready(&self, events: libc::c_short) -> Result<bool> {
        let mut fd = libc::pollfd {
            fd: self.0.as_raw_fd(),
            events,
            revents: 0,
        };
        // SAFETY: fd points to one initialized pollfd, and self retains the
        // descriptor for this bounded wait.
        let n = unsafe { libc::poll(&mut fd, 1, 250) };
        if n == 0 || n < 0 && Error::last_os_error().kind() == ErrorKind::Interrupted {
            return Ok(false);
        }
        if n < 0 || fd.revents & events == 0 {
            return Err("VPN: Tunnel closed");
        }
        Ok(true)
    }

    pub fn fd(&self) -> RawFd {
        self.0.as_raw_fd()
    }

    pub fn read_ready(&mut self, bytes: &mut [u8]) -> Result<Option<usize>> {
        match self.0.read(bytes) {
            Ok(n) => Ok(Some(n)),
            Err(e) if matches!(e.kind(), ErrorKind::WouldBlock | ErrorKind::Interrupted) => {
                Ok(None)
            }
            Err(_) => Err("OUTGOING: Cannot read tunnel"),
        }
    }

    pub fn write(&mut self, bytes: &[u8]) -> Result<()> {
        // TUN writes are datagrams. Never send a partial remainder as a new packet.
        for _ in 0..2 {
            match self.0.write(bytes) {
                Ok(n) if n == bytes.len() => return Ok(()),
                Err(e) if e.kind() == ErrorKind::WouldBlock => {
                    if !self.ready(libc::POLLOUT)? {
                        break;
                    }
                }
                Err(e) if e.kind() == ErrorKind::Interrupted => continue,
                _ => return Err("INCOMING: Cannot write tunnel"),
            }
        }
        Err("INCOMING: Tunnel write timed out")
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::unix::net::UnixDatagram;

    #[test]
    fn bounded_idle_read_and_bidirectional_packets() {
        let (a, b) = UnixDatagram::pair().unwrap();
        let mut tun = Tunnel::duplicate(a.as_raw_fd()).unwrap();
        let mut buf = [0; 16];
        assert!(!tun.ready(libc::POLLIN).unwrap());
        b.send(b"from-android").unwrap();
        assert_eq!(tun.read_ready(&mut buf).unwrap(), Some(12));
        assert_eq!(&buf[..12], b"from-android");
        tun.write(b"to-android").unwrap();
        assert_eq!(b.recv(&mut buf).unwrap(), 10);
        assert_eq!(&buf[..10], b"to-android");
        drop(tun);
        a.send(b"original still open").unwrap();
    }
}
