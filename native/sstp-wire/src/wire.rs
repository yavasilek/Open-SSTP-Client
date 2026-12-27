use crate::Result;

pub const LCP: u16 = 0xc021;
pub const PAP: u16 = 0xc023;
pub const CHAP: u16 = 0xc223;
pub const EAP: u16 = 0xc227;
pub const IPCP: u16 = 0x8021;
pub const IPV6CP: u16 = 0x8057;
pub const IP: u16 = 0x21;
pub const IPV6: u16 = 0x57;
pub const MAX_PACKET: usize = 0xfff;
pub const MALFORMED: &str = "INCOMING: ERR_PARSING_FAILED";

pub fn word(bytes: &[u8]) -> Result<u16> {
    match bytes {
        [a, b, ..] => Ok(u16::from_be_bytes([*a, *b])),
        _ => Err(MALFORMED),
    }
}

pub fn length(header: &[u8]) -> Result<usize> {
    if !matches!(word(header)?, 0x1000 | 0x1001) {
        return Err("INCOMING: ERR_UNKNOWN_TYPE");
    }
    let len = word(&header[2..])? as usize;
    if !(8..=MAX_PACKET).contains(&len) {
        return Err("INCOMING: ERR_INVALID_PACKET_SIZE");
    }
    Ok(len)
}

pub fn control(kind: u8) -> [u8; 8] {
    [0x10, 1, 0, 8, 0, kind, 0, 0]
}

pub const REQUEST: [u8; 14] = [0x10, 1, 0, 14, 0, 1, 0, 1, 0, 1, 0, 6, 0, 1];

pub fn prefix(protocol: u16, payload: usize) -> Result<[u8; 8]> {
    if payload > MAX_PACKET - 8 {
        return Err("OUTGOING: ERR_INVALID_PACKET_SIZE");
    }
    let [a, b] = ((8 + payload) as u16).to_be_bytes();
    let [c, d] = protocol.to_be_bytes();
    Ok([0x10, 0, a, b, 0xff, 3, c, d])
}

pub fn packet(protocol: u16, code: u8, id: u8, body: &[u8]) -> Result<Vec<u8>> {
    let mut frame = prefix(protocol, 4 + body.len())?.to_vec();
    frame.extend([code, id]);
    frame.extend(((body.len() + 4) as u16).to_be_bytes());
    frame.extend(body);
    Ok(frame)
}

pub fn decode(bytes: &[u8]) -> Result<(u8, u8, &[u8])> {
    match bytes {
        [code, id, a, b, body @ ..] if u16::from_be_bytes([*a, *b]) as usize == bytes.len() => {
            Ok((*code, *id, body))
        }
        _ => Err(MALFORMED),
    }
}

pub fn options(mut data: &[u8]) -> Result<Vec<&[u8]>> {
    let mut fields = Vec::new();
    while !data.is_empty() {
        let len = *data.get(1).ok_or(MALFORMED)? as usize;
        if len < 2 || len > data.len() {
            return Err(MALFORMED);
        }
        fields.push(&data[..len]);
        data = &data[len..];
    }
    Ok(fields)
}

pub fn check_ip(protocol: u16, data: &[u8]) -> Result<()> {
    match protocol {
        IP if data.len() >= 20
            && data[0] >> 4 == 4
            && data[0] & 15 >= 5
            && (data[0] & 15) as usize * 4 <= data.len()
            && word(&data[2..])? as usize == data.len() =>
        {
            Ok(())
        }
        IPV6 if data.len() >= 40
            && data[0] >> 4 == 6
            && word(&data[4..])? as usize + 40 == data.len() =>
        {
            Ok(())
        }
        _ => Err("IP: ERR_INVALID_PACKET_SIZE"),
    }
}

// The caller retains incomplete data across socket timeouts and TLS records.
pub fn consume(data: &[u8], mut receive: impl FnMut(&[u8]) -> Result<()>) -> Result<usize> {
    let mut start = 0;
    while data.len() - start >= 4 {
        let end = start + length(&data[start..])?;
        if end > data.len() {
            break;
        }
        receive(&data[start..end])?;
        start = end;
    }
    Ok(start)
}
