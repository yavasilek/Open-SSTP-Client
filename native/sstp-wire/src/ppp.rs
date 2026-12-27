use crate::{
    config::{self, Profile},
    wire::*,
    Result,
};

pub const AUTH_FAILURE: &str = "PPP: ERR_AUTHENTICATION_FAILED";
const MRU: u8 = 1;
const AUTH: u8 = 3;
const IP_ADDRESS: u8 = 3;
const DNS: u8 = 129;
const INTERFACE_ID: u8 = 1;

pub struct Negotiation {
    pub mru: u16,
    request_mru: bool,
    pub auth: u16,
    pub ip: [u8; 4],
    pub dns: [u8; 4],
    pub ipv6: [u8; 8],
    request_dns: bool,
    // PPP requires acknowledgements in both directions. A peer can start
    // IPv6CP while this side is still waiting for IPCP.
    pub peer_lcp: bool,
    pub peer_ip: bool,
    pub peer_ipv6: bool,
}

impl Negotiation {
    pub fn new(cfg: &Profile) -> Result<Self> {
        Ok(Self {
            mru: cfg.int("PPP_MRU") as u16,
            request_mru: true,
            auth: 0,
            ip: cfg.static_ip()?.map_or([0; 4], |ip| ip.octets()),
            dns: [0; 4],
            ipv6: [0; 8],
            request_dns: cfg.flag("DNS_DO_REQUEST_ADDRESS"),
            peer_lcp: false,
            peer_ip: false,
            peer_ipv6: false,
        })
    }

    pub fn request(&self, protocol: u16) -> Result<Vec<u8>> {
        let mut body = vec![];
        match protocol {
            LCP => {
                if self.request_mru {
                    body.extend([MRU, 4]);
                    body.extend(self.mru.to_be_bytes());
                }
            }
            IPCP => {
                body.extend([IP_ADDRESS, 6]);
                body.extend(self.ip);
                if self.request_dns {
                    body.extend([DNS, 6]);
                    body.extend(self.dns);
                }
            }
            IPV6CP => {
                body.extend([INTERFACE_ID, 10]);
                body.extend(self.ipv6);
            }
            _ => return Err(MALFORMED),
        }
        Ok(body)
    }

    // RFC 1661: reject unknown options first, NAK unsupported values second.
    // The ACK must be an exact copy, including option order.
    pub fn peer_request(
        &mut self,
        cfg: &Profile,
        protocol: u16,
        id: u8,
        data: &[u8],
    ) -> Result<Vec<u8>> {
        let mut reject = Vec::new();
        let mut nak = Vec::new();
        let mut auth = None;
        let mut peer_mru = 1500;
        for field in options(data)? {
            match (protocol, field) {
                (LCP, [MRU, 4, hi, lo]) => peer_mru = u16::from_be_bytes([*hi, *lo]),
                (LCP, [AUTH, _, rest @ ..]) if auth.is_none() => {
                    auth = Some(match rest {
                        [0xc0, 0x23] if cfg.auth(config::PAP) => PAP,
                        [0xc2, 0x23, 0x81] if cfg.auth(config::CHAP) => CHAP,
                        [0xc2, 0x27] if cfg.auth(config::EAP) => EAP,
                        _ => 0,
                    });
                }
                (LCP, [5, 6, ..])
                | (IPCP, [IP_ADDRESS, 6, ..])
                | (IPV6CP, [INTERFACE_ID, 10, ..]) => (),
                _ => reject.extend_from_slice(field),
            }
        }
        if protocol == LCP {
            let mtu = cfg.int("PPP_MTU") as u16;
            if peer_mru < mtu {
                nak.extend([MRU, 4]);
                nak.extend(mtu.to_be_bytes());
            }
            match auth {
                None | Some(0) => {
                    if cfg.auth(config::EAP) {
                        nak.extend([AUTH, 4, 0xc2, 0x27]);
                    } else if cfg.auth(config::CHAP) {
                        nak.extend([AUTH, 5, 0xc2, 0x23, 0x81]);
                    } else if cfg.auth(config::PAP) {
                        nak.extend([AUTH, 4, 0xc0, 0x23]);
                    } else {
                        return Err("LCP_AUTH: ERR_OPTION_REJECTED");
                    }
                }
                Some(method) => self.auth = method,
            }
        }
        let (code, body) = if !reject.is_empty() {
            (4, reject.as_slice())
        } else if !nak.is_empty() {
            (3, nak.as_slice())
        } else {
            (2, data)
        };
        match protocol {
            LCP => self.peer_lcp = code == 2,
            IPCP => self.peer_ip = code == 2,
            IPV6CP => self.peer_ipv6 = code == 2,
            _ => return Err(MALFORMED),
        }
        packet(protocol, code, id, body)
    }

    pub fn revise(&mut self, cfg: &Profile, protocol: u16, code: u8, data: &[u8]) -> Result<()> {
        for field in options(data)? {
            match (protocol, code, field) {
                (LCP, 3, [MRU, 4, a, b]) => {
                    self.mru = u16::from_be_bytes([*a, *b]).clamp(68, cfg.int("PPP_MRU") as u16)
                }
                (LCP, 4, [MRU, 4, ..]) => {
                    if cfg.int("PPP_MRU") < 1500 {
                        return Err("LCP_MRU: ERR_OPTION_REJECTED");
                    }
                    self.request_mru = false;
                    self.mru = 1500;
                }
                (IPCP, 3, [IP_ADDRESS, 6, address @ ..]) => {
                    if cfg.static_ip()?.is_some() {
                        return Err("IPCP: ERR_ADDRESS_REJECTED");
                    }
                    self.ip.copy_from_slice(address);
                }
                (IPCP, 4, [IP_ADDRESS, ..]) => return Err("IPCP_IP: ERR_OPTION_REJECTED"),
                (IPCP, 3, [DNS, 6, address @ ..]) if self.request_dns => {
                    self.dns.copy_from_slice(address)
                }
                (IPCP, 4, [DNS, ..]) => {
                    self.request_dns = false;
                    self.dns = [0; 4];
                }
                (IPV6CP, 3, [INTERFACE_ID, 10, id @ ..]) => self.ipv6.copy_from_slice(id),
                (IPV6CP, 4, [INTERFACE_ID, ..]) => {
                    return Err("IPV6CP_IDENTIFIER: ERR_OPTION_REJECTED")
                }
                _ => (),
            }
        }
        Ok(())
    }
}

pub fn pap_request(cfg: &Profile, id: u8) -> Result<Vec<u8>> {
    let mut body = zeroize::Zeroizing::new(Vec::new());
    for key in ["HOME_USERNAME", "HOME_PASSWORD"] {
        let data = cfg.string(key).as_bytes();
        body.push(u8::try_from(data.len()).map_err(|_| "PAP: Credentials are too long")?);
        body.extend(data);
    }
    packet(PAP, 1, id, &body)
}

pub fn pap_ack(code: u8, body: &[u8]) -> Result<()> {
    // Some servers omit the optional empty message length.
    if let Some((&size, message)) = body.split_first() {
        if message.len() != size as usize {
            return Err(MALFORMED);
        }
    }
    match code {
        2 => Ok(()),
        3 => Err(AUTH_FAILURE),
        _ => Err("PAP: ERR_UNEXPECTED_MESSAGE"),
    }
}
