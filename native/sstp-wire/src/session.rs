use crate::{
    config::{Network, Profile},
    crypto::{call_connected, Challenge},
    ppp::*,
    wire::*,
    Result,
};
use zeroize::Zeroizing;

pub trait Output {
    fn send(&mut self, data: &[u8]) -> Result<()>;
    fn activate(&mut self, plan: Network) -> Result<()>;
    fn deliver(&mut self, data: &[u8]) -> Result<()>;
}

#[derive(PartialEq, Eq, Debug, Copy, Clone)]
enum Phase {
    Connect,
    Configure(u16),
    Authenticate,
    Online,
}

pub struct Session<'a> {
    cfg: &'a Profile,
    cert: Vec<u8>,
    phase: Phase,
    negotiation: Negotiation,
    nonce: [u8; 32],
    algorithm: u8,
    challenge: Option<Challenge>,
    eap_success: Option<u8>,
    next_id: u8,
    sent_id: u8,
    local_ack: bool,
    attempts: u8,
    next_retry: u64,
    deadline: u64,
    // All deadlines are elapsed milliseconds from the same monotonic clock.
    last_sstp: u64,
    last_ppp: u64,
    pending_sstp_echo: bool,
    pending_ppp_echo: bool,
}

impl<'a> Session<'a> {
    pub fn start(cfg: &'a Profile, cert: Vec<u8>, out: &mut impl Output) -> Result<Self> {
        let negotiation = Negotiation::new(cfg)?;
        out.send(&REQUEST)?;
        Ok(Self {
            cfg,
            cert,
            phase: Phase::Connect,
            negotiation,
            nonce: [0; 32],
            algorithm: 0,
            challenge: None,
            eap_success: None,
            next_id: 0,
            sent_id: 0,
            local_ack: false,
            attempts: 1,
            next_retry: 60_000,
            deadline: 180_000,
            last_sstp: 0,
            last_ppp: 0,
            pending_sstp_echo: false,
            pending_ppp_echo: false,
        })
    }

    fn id(&mut self) -> u8 {
        let id = self.next_id;
        self.next_id = id.wrapping_add(1);
        id
    }

    fn configure(&mut self, protocol: u16, now: u64, out: &mut impl Output) -> Result<()> {
        self.phase = Phase::Configure(protocol);
        self.attempts = 0;
        self.deadline = now + 30_000;
        self.send_request(protocol, now, out)
    }

    fn send_request(&mut self, protocol: u16, now: u64, out: &mut impl Output) -> Result<()> {
        if self.attempts >= 10 {
            return Err("PPP: ERR_COUNT_EXHAUSTED");
        }
        self.attempts += 1;
        self.next_retry = now + 3000;
        self.sent_id = self.id();
        self.local_ack = false;
        out.send(&packet(
            protocol,
            1,
            self.sent_id,
            &self.negotiation.request(protocol)?,
        )?)
    }

    pub fn next_wait(&self, now: u64) -> std::time::Duration {
        let due = match self.phase {
            Phase::Online => (self.last_sstp + if self.pending_sstp_echo { 40000 } else { 20000 })
                .min(self.last_ppp + if self.pending_ppp_echo { 40000 } else { 20000 }),
            Phase::Configure(_) => self.deadline.min(self.next_retry),
            Phase::Connect if self.attempts < 3 => self.deadline.min(self.next_retry),
            _ => self.deadline,
        };
        std::time::Duration::from_millis(due.saturating_sub(now))
    }
    pub fn tick(&mut self, now: u64, out: &mut impl Output) -> Result<()> {
        if self.phase != Phase::Online && now >= self.deadline {
            return Err(match self.phase {
                Phase::Connect => "SSTP_REQUEST: ERR_TIMEOUT",
                Phase::Configure(LCP) => "LCP: ERR_TIMEOUT",
                Phase::Configure(IPCP) => "IPCP: ERR_TIMEOUT",
                Phase::Configure(IPV6CP) => "IPV6CP: ERR_TIMEOUT",
                Phase::Authenticate => match self.negotiation.auth {
                    PAP => "PAP: ERR_TIMEOUT",
                    CHAP => "CHAP: ERR_TIMEOUT",
                    _ => "EAP: ERR_TIMEOUT",
                },
                _ => "PPP: ERR_TIMEOUT",
            });
        }
        if now >= self.next_retry {
            match self.phase {
                Phase::Connect if self.attempts < 3 => {
                    self.attempts += 1;
                    self.next_retry = now + 60_000;
                    out.send(&REQUEST)?;
                }
                Phase::Configure(protocol) => self.send_request(protocol, now, out)?,
                _ => (),
            }
        }
        if self.phase == Phase::Online {
            if now >= self.last_sstp + 40_000 {
                return Err("SSTP_CONTROL: ERR_TIMEOUT");
            }
            if now >= self.last_ppp + 40_000 {
                return Err("PPP: ERR_TIMEOUT");
            }
            if now >= self.last_sstp + 20_000 && !self.pending_sstp_echo {
                self.pending_sstp_echo = true;
                out.send(&control(8))?;
            }
            if now >= self.last_ppp + 20_000 && !self.pending_ppp_echo {
                self.pending_ppp_echo = true;
                out.send(&packet(LCP, 9, self.id(), &[0; 4])?)?;
            }
        }
        Ok(())
    }

    pub fn receive(&mut self, frame: &[u8], now: u64, out: &mut impl Output) -> Result<()> {
        if length(frame)? != frame.len() {
            return Err(MALFORMED);
        }
        self.last_sstp = now;
        self.pending_sstp_echo = false;
        if frame[1] == 1 {
            return self.control(&frame[4..], now, out);
        }
        if self.phase == Phase::Connect || frame[4..6] != [0xff, 3] {
            return Err("SSTP_DATA: ERR_UNKNOWN_TYPE");
        }
        self.last_ppp = now;
        self.pending_ppp_echo = false;
        let protocol = word(&frame[6..])?;
        let body = &frame[8..];
        match protocol {
            IP | IPV6 => {
                if self.phase == Phase::Online && self.enabled(protocol) {
                    check_ip(protocol, body)?;
                    if body.len() > self.negotiation.mru as usize {
                        return Err("IP: ERR_INVALID_PACKET_SIZE");
                    }
                    out.deliver(body)?;
                }
                Ok(())
            }
            LCP | IPCP | IPV6CP if self.enabled(protocol) => {
                let (code, id, data) = decode(body)?;
                if protocol == LCP && code > 4 {
                    return self.lcp(code, id, data, out);
                }
                self.config_packet(protocol, code, id, data, now, out)
            }
            PAP | CHAP | EAP
                if self.phase == Phase::Authenticate && protocol == self.negotiation.auth =>
            {
                let (code, id, data) = decode(body)?;
                self.authenticate(code, id, data, now, out)
            }
            PAP | CHAP | EAP => Ok(()), // late or unsolicited authentication frames
            _ => {
                let end = frame.len().min(self.cfg.int("PPP_MTU") as usize + 2);
                out.send(&packet(LCP, 8, self.id(), &frame[6..end])?)
            }
        }
    }

    fn enabled(&self, protocol: u16) -> bool {
        match protocol {
            IP | IPCP => self.cfg.flag("PPP_IPv4_ENABLED"),
            IPV6 | IPV6CP => self.cfg.flag("PPP_IPv6_ENABLED"),
            _ => true,
        }
    }

    fn control(&mut self, data: &[u8], now: u64, out: &mut impl Output) -> Result<()> {
        match word(data)? {
            2 if self.phase == Phase::Connect => {
                if data.len() != 44 || data[2..8] != [0, 1, 0, 4, 0, 40] {
                    return Err(MALFORMED);
                }
                self.algorithm = match data[11] & 3 {
                    2 | 3 => 2,
                    1 => 1,
                    _ => return Err("SSTP_HASH: ERR_UNKNOWN_TYPE"),
                };
                self.nonce.copy_from_slice(&data[12..]);
                self.configure(LCP, now, out)
            }
            3 => Err("SSTP_REQUEST: ERR_NEGATIVE_ACKNOWLEDGED"),
            5 => Err("SSTP_CONTROL: ERR_ABORT_REQUESTED"),
            6 => {
                out.send(&control(7))?;
                Err("SSTP_CONTROL: ERR_DISCONNECT_REQUESTED")
            }
            8 => out.send(&control(9)),
            9 => Ok(()),
            _ => Err("SSTP_CONTROL: ERR_UNEXPECTED_MESSAGE"),
        }
    }

    fn lcp(&mut self, code: u8, id: u8, data: &[u8], out: &mut impl Output) -> Result<()> {
        match code {
            5 => {
                out.send(&packet(LCP, 6, id, &[])?)?;
                Err("PPP: ERR_TERMINATE_REQUESTED")
            }
            7 => Err("PPP: ERR_CODE_REJECTED"),
            8 => Err("PPP: ERR_PROTOCOL_REJECTED"),
            9 if data.len() >= 4 => {
                let mut reply = data.to_vec();
                reply[..4].fill(0);
                out.send(&packet(LCP, 10, id, &reply)?)
            }
            6 | 10 | 11 | 12 | 13 => Ok(()),
            _ => Err("LCP: ERR_UNEXPECTED_MESSAGE"),
        }
    }

    fn config_packet(
        &mut self,
        protocol: u16,
        code: u8,
        id: u8,
        data: &[u8],
        now: u64,
        out: &mut impl Output,
    ) -> Result<()> {
        let current = self.phase == Phase::Configure(protocol);
        if code == 1 {
            // Never renegotiate authentication after entering the network phase.
            let network_phase =
                matches!(self.phase, Phase::Configure(IPCP | IPV6CP) | Phase::Online);
            if !(current || network_phase && protocol != LCP) {
                return Ok(());
            }
            let response = self
                .negotiation
                .peer_request(self.cfg, protocol, id, data)?;
            out.send(&response)?;
        } else if current && id == self.sent_id && !self.local_ack {
            match code {
                2 => {
                    if data != self.negotiation.request(protocol)? {
                        return Err("PPP: ERR_INVALID_ACK");
                    }
                    self.local_ack = true;
                }
                3 | 4 => {
                    self.negotiation.revise(self.cfg, protocol, code, data)?;
                    return self.send_request(protocol, now, out);
                }
                _ => return Err("PPP: ERR_UNEXPECTED_MESSAGE"),
            }
        }
        if !current || !self.local_ack {
            return Ok(());
        }
        match protocol {
            LCP if self.negotiation.peer_lcp => {
                self.phase = Phase::Authenticate;
                self.deadline = now + self.cfg.int("PPP_AUTH_TIMEOUT") as u64 * 1000;
                if self.negotiation.auth == PAP {
                    self.sent_id = self.id();
                    let request = Zeroizing::new(pap_request(self.cfg, self.sent_id)?);
                    out.send(&request)?;
                }
                Ok(())
            }
            IPCP if self.negotiation.peer_ip => {
                if self.enabled(IPV6) {
                    self.configure(IPV6CP, now, out)
                } else {
                    self.online(out)
                }
            }
            IPV6CP if self.negotiation.peer_ipv6 => self.online(out),
            _ => Ok(()),
        }
    }

    fn online(&mut self, out: &mut impl Output) -> Result<()> {
        let n = &self.negotiation;
        out.activate(self.cfg.network(n.ip, n.dns, n.ipv6)?)?;
        self.phase = Phase::Online;
        Ok(())
    }

    fn authenticate(
        &mut self,
        code: u8,
        id: u8,
        data: &[u8],
        now: u64,
        out: &mut impl Output,
    ) -> Result<()> {
        match self.negotiation.auth {
            PAP => {
                if id != self.sent_id {
                    return Ok(());
                }
                pap_ack(code, data)?;
            }
            CHAP => {
                if code == 1 {
                    let response = self.challenge(id, data)?;
                    return out.send(&packet(CHAP, 2, id, &response)?);
                }
                if code != 3 {
                    return Err(AUTH_FAILURE);
                }
                self.verify(id, data)?;
            }
            EAP => match code {
                1 => return self.eap_request(id, data, out),
                3 if self.eap_success == Some(id) && data.is_empty() => (),
                _ => return Err(AUTH_FAILURE),
            },
            _ => return Err(AUTH_FAILURE),
        }
        let keys = self.challenge.as_ref().map_or(&[0; 32], |c| &*c.keys);
        out.send(&call_connected(
            self.algorithm,
            &self.nonce,
            &self.cert,
            keys,
        )?)?;
        self.challenge = None;
        self.cert = Vec::new(); // The channel binding has been sent.
        self.configure(if self.enabled(IP) { IPCP } else { IPV6CP }, now, out)
    }

    fn challenge(&mut self, id: u8, data: &[u8]) -> Result<Vec<u8>> {
        if data.first() != Some(&16) || data.len() < 17 {
            return Err(MALFORMED);
        }
        let username = self.cfg.string("HOME_USERNAME");
        let c = Challenge::new(id, &data[1..17], username, self.cfg.string("HOME_PASSWORD"))?;
        let mut response = vec![0; 50];
        response[0] = 49;
        response[1..17].copy_from_slice(&c.peer);
        response[25..49].copy_from_slice(&c.response);
        response.extend(username.as_bytes());
        self.challenge = Some(c);
        self.eap_success = None;
        Ok(response)
    }

    fn verify(&self, id: u8, data: &[u8]) -> Result<()> {
        self.challenge
            .as_ref()
            .ok_or(AUTH_FAILURE)?
            .verify(id, data)
    }

    fn eap_request(&mut self, id: u8, data: &[u8], out: &mut impl Output) -> Result<()> {
        let response = match data {
            [1, ..] => {
                let mut body = vec![1];
                body.extend(self.cfg.string("HOME_USERNAME").as_bytes());
                body
            }
            [2, ..] => vec![2],
            [26, inner @ ..] => {
                let (code, inner_id, body) = decode(inner)?;
                match code {
                    1 => {
                        let value = self.challenge(inner_id, body)?;
                        let mut response = vec![26, 2, inner_id];
                        response.extend(((value.len() + 4) as u16).to_be_bytes());
                        response.extend(value);
                        response
                    }
                    3 => {
                        self.verify(inner_id, body)?;
                        self.eap_success = Some(id);
                        vec![26, 3]
                    }
                    _ => return Err(AUTH_FAILURE),
                }
            }
            [] => return Err(MALFORMED),
            _ => vec![3, 26],
        };
        out.send(&packet(EAP, 2, id, &response)?)
    }
}
