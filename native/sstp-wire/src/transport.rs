use crate::{
    config::Profile,
    session::{Output, Session},
    wire::*,
    Result,
};
use base64::{engine::general_purpose::STANDARD, Engine};
use std::time::{Duration, Instant};
use zeroize::Zeroizing;

pub trait Transport: Output {
    fn connect(&mut self, host: &str, port: i32) -> Result<()>;
    fn start_tls(&mut self, host: &str, port: i32) -> Result<Vec<u8>>;
    fn read_network(&mut self, buffer: &mut [u8]) -> Result<i32>;
}

pub const IO_SIZE: usize = 16384;
const HEADER_LIMIT: usize = 32768;
const STOP: i32 = -2;
const EOF: i32 = -1;

fn http_response(io: &mut impl Transport, leftover: &mut Vec<u8>) -> Result<u16> {
    let deadline = Instant::now() + Duration::from_secs(10);
    let mut buf = [0; IO_SIZE];
    loop {
        if Instant::now() >= deadline {
            return Err("HTTP: ERR_TIMEOUT");
        }
        let count = io.read_network(&mut buf)?;
        match count {
            STOP => return Err("VPN: Stopped"),
            EOF => return Err("HTTP: Incomplete response"),
            0 => continue,
            _ => (),
        }
        let start = leftover.len().saturating_sub(3);
        leftover.extend_from_slice(buf.get(..count as usize).ok_or(MALFORMED)?);
        if let Some(pos) = leftover[start..].windows(4).position(|w| w == b"\r\n\r\n") {
            let end = start + pos + 4;
            if end > HEADER_LIMIT {
                return Err("HTTP: Header too large");
            }
            let status = leftover[..end]
                .split(|b| *b == b'\r')
                .next()
                .ok_or(MALFORMED)?;
            let mut fields = status.split(|b| *b == b' ').filter(|s| !s.is_empty());
            if !matches!(fields.next(), Some(b"HTTP/1.0" | b"HTTP/1.1")) {
                return Err("HTTP: Invalid response");
            }
            let code = fields
                .next()
                .filter(|s| s.len() == 3)
                .and_then(|v| std::str::from_utf8(v).ok())
                .and_then(|s| s.parse::<u16>().ok())
                .filter(|c| (100..=599).contains(c))
                .ok_or("HTTP: Invalid status")?;
            leftover.drain(..end);
            return Ok(code);
        }
        if leftover.len() >= HEADER_LIMIT {
            return Err("HTTP: Header too large");
        }
    }
}

fn guid() -> Result<String> {
    let mut bytes = [0u8; 16];
    getrandom::getrandom(&mut bytes).map_err(|_| "SSTP_REQUEST: No random source")?;
    bytes[6] = bytes[6] & 15 | 64;
    bytes[8] = bytes[8] & 63 | 128;
    let hex = format!("{:032x}", u128::from_be_bytes(bytes));
    Ok(format!(
        "{}-{}-{}-{}-{}",
        &hex[..8],
        &hex[8..12],
        &hex[12..16],
        &hex[16..20],
        &hex[20..]
    ))
}

pub fn run(cfg: &Profile, io: &mut impl Transport) -> Result<()> {
    cfg.validate()?;
    let host = cfg.host();
    let port = cfg.int("SSL_PORT");
    let authority = if host.parse::<std::net::Ipv6Addr>().is_ok() {
        format!("[{host}]")
    } else {
        host.to_owned()
    };
    let mut pending = Vec::with_capacity(IO_SIZE + MAX_PACKET);
    if cfg.flag("PROXY_DO_USE_PROXY") {
        io.connect(cfg.string("PROXY_HOSTNAME").trim(), cfg.int("PROXY_PORT"))?;
        let user = cfg.string("PROXY_USERNAME");
        let password = cfg.string("PROXY_PASSWORD");
        let mut request = Zeroizing::new(format!("CONNECT {authority}:{port} HTTP/1.1\r\nHost: {authority}:{port}\r\nSSTPVERSION: 1.0\r\n"));
        if !user.is_empty() || !password.is_empty() {
            let credentials = Zeroizing::new(format!("{user}:{password}"));
            request.push_str("Proxy-Authorization: Basic ");
            STANDARD.encode_string(credentials.as_bytes(), &mut request);
            request.push_str("\r\n");
        }
        request.push_str("\r\n");
        io.send(request.as_bytes())?;
        match http_response(io, &mut pending)? {
            200 if pending.is_empty() => (),
            403 | 407 => return Err("PROXY: ERR_AUTHENTICATION_FAILED"),
            _ => return Err("PROXY: ERR_UNEXPECTED_MESSAGE"),
        }
    } else {
        io.connect(host, port)?;
    }
    let cert = io.start_tls(host, port)?;
    let id = guid()?;
    let request = format!("SSTP_DUPLEX_POST /sra_{{BA195980-CD49-458b-9E23-C84EE0ADCD75}}/ HTTP/1.1\r\nContent-Length: 18446744073709551615\r\nHost: {authority}\r\nSSTPCORRELATIONID: {{{id}}}\r\n\r\n");
    io.send(request.as_bytes())?;
    if http_response(io, &mut pending)? != 200 {
        return Err("SSTP_REQUEST: ERR_UNEXPECTED_MESSAGE");
    }

    let mut session = Session::start(cfg, cert, io)?;
    let start = Instant::now();
    let mut buf = [0; IO_SIZE];
    loop {
        let now = start.elapsed().as_millis() as u64;
        let used = consume(&pending, |frame| session.receive(frame, now, io))?;
        pending.drain(..used);
        session.tick(now, io)?;
        match io.read_network(&mut buf)? {
            STOP => {
                io.send(&control(6))?;
                return Ok(());
            }
            EOF => return Err("SSTP_CONTROL: Connection closed by server"),
            0 => (), // timeout lets the clock advance even when the peer is silent
            n => pending.extend_from_slice(buf.get(..n as usize).ok_or(MALFORMED)?),
        }
    }
}

pub trait Uplink {
    fn read_tun(&mut self, buffer: &mut [u8]) -> Result<i32>;
    fn send_ip(&mut self, packet: &[u8]) -> Result<()>;
}

pub fn pump(io: &mut impl Uplink, mtu: i32, ipv4: bool, ipv6: bool) -> Result<()> {
    if !(68..=2000).contains(&mtu) {
        return Err("IP: Invalid MTU");
    }
    let mut frame = [0; 2008];
    loop {
        let n = io.read_tun(&mut frame[8..8 + mtu as usize])?;
        if n == STOP {
            return Ok(());
        }
        if n <= 0 || n > mtu {
            return Err("OUTGOING: Tunnel closed");
        }
        let protocol = match frame[8] >> 4 {
            4 if ipv4 => IP,
            6 if ipv6 => IPV6,
            4 | 6 => continue,
            _ => return Err("OUTGOING: ERR_UNKNOWN_TYPE"),
        };
        let end = n as usize + 8;
        check_ip(protocol, &frame[8..end])?;
        frame[..8].copy_from_slice(&prefix(protocol, n as usize)?);
        io.send_ip(&frame[..end])?;
    }
}
