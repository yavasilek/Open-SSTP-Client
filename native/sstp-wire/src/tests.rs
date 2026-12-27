use crate::{
    config::{Network, Profile},
    ppp::{pap_ack, Negotiation},
    session::{Output, Session},
    transport::{self, Transport},
    wire::*,
    Result,
};
use std::collections::VecDeque;

#[derive(Default)]
struct Peer {
    input: VecDeque<Vec<u8>>,
    sent: Vec<Vec<u8>>,
    plan: Option<Network>,
    packets: Vec<Vec<u8>>,
    tls: bool,
}

impl Output for Peer {
    fn send(&mut self, data: &[u8]) -> Result<()> {
        self.sent.push(data.to_vec());
        Ok(())
    }
    fn deliver(&mut self, data: &[u8]) -> Result<()> {
        self.packets.push(data.to_vec());
        Ok(())
    }
    fn activate(&mut self, plan: Network) -> Result<()> {
        assert!(self.plan.replace(plan).is_none());
        Ok(())
    }
}
impl Transport for Peer {
    fn connect(&mut self, _host: &str, _port: i32) -> Result<()> {
        Ok(())
    }
    fn start_tls(&mut self, cfg: &Profile) -> Result<Vec<u8>> {
        assert_eq!((cfg.host(), cfg.int("SSL_PORT")), ("vpn.example", 443));
        self.tls = true;
        Ok(vec![0x30, 0])
    }
    fn read_network(&mut self, buf: &mut [u8], _: std::time::Duration) -> Result<i32> {
        let Some(next) = self.input.pop_front() else {
            return Ok(-2);
        };
        buf[..next.len()].copy_from_slice(&next);
        Ok(next.len() as i32)
    }
}
fn profile() -> Profile {
    Profile::parse(br#"{"stringSetting":{"HOME_HOSTNAME":"vpn.example","HOME_USERNAME":"User","HOME_PASSWORD":"clientPass"}}"#).unwrap()
}

fn ack() -> Vec<u8> {
    let mut frame = vec![0x10, 1, 0, 48, 0, 2, 0, 1, 0, 4, 0, 40, 0, 0, 0, 3];
    frame.extend(0..32);
    frame
}

fn ipv4() -> Vec<u8> {
    let mut packet = vec![0; 20];
    packet[0] = 0x45;
    packet[3] = 20;
    packet
}

#[test]
fn connect_pap_ipcp_data_echo_disconnect() {
    let mut peer = Peer::default();
    let mut combined = b"HTTP/1.1 200 OK\r\n\r\n".to_vec();
    combined.extend(&ack()[..3]);
    peer.input.push_back(combined);
    peer.input.push_back(ack()[3..].to_vec());
    let mut stream = vec![];
    stream.extend(packet(LCP, 2, 0, &[1, 4, 5, 220]).unwrap());
    stream.extend(packet(LCP, 1, 90, &[3, 4, 0xc0, 0x23]).unwrap());
    stream.extend(packet(PAP, 2, 1, b"\x02OK").unwrap());
    let ip = [3, 6, 10, 9, 16, 2, 129, 6, 10, 9, 16, 1];
    stream.extend(packet(IPCP, 3, 2, &ip).unwrap());
    stream.extend(packet(IPCP, 1, 91, &ip[..6]).unwrap());
    stream.extend(packet(IPCP, 2, 3, &ip).unwrap());
    stream.extend(prefix(IP, 20).unwrap());
    stream.extend(ipv4());
    stream.extend(control(8));
    stream.extend(packet(LCP, 9, 92, &[0; 4]).unwrap());
    // Include a partial frame, an idle poll and then a full TLS read.
    let split = stream.len() - 5;
    peer.input.push_back(stream[..split].to_vec());
    peer.input.push_back(vec![]);
    let mut tail = stream[split..].to_vec();
    for _ in 0..2048 {
        tail.extend(control(8));
    }
    peer.input.push_back(tail[..transport::IO_SIZE].to_vec());
    peer.input.push_back(tail[transport::IO_SIZE..].to_vec());
    transport::run(&profile(), &mut peer).unwrap();
    assert_eq!(
        peer.sent
            .iter()
            .filter(|p| p.as_slice() == control(9))
            .count(),
        2049
    );
    assert_eq!(peer.sent.last().unwrap(), &control(6));
    assert!(peer.tls);
    assert!(peer.sent[0].starts_with(b"SSTP_DUPLEX_POST /sra_"));
    assert_eq!(peer.sent[1], REQUEST);
    assert_eq!(
        peer.sent[4],
        packet(PAP, 1, 1, b"\x04User\x0aclientPass").unwrap()
    );
    assert_eq!(peer.sent[5].len(), 112);
    assert_eq!(peer.sent[5][15], 2);
    assert_eq!(peer.packets, vec![ipv4()]);
    assert_eq!(
        &peer.sent[peer.sent.len() - 2051..peer.sent.len() - 2048],
        &[
            control(9).to_vec(),
            packet(LCP, 10, 92, &[0; 4]).unwrap(),
            control(9).to_vec()
        ]
    );
    let plan = peer.plan.unwrap();
    assert_eq!(plan.addresses, vec![("10.9.16.2".parse().unwrap(), 32)]);
    assert_eq!(plan.routes, vec![("0.0.0.0".into(), 0)]);
    assert_eq!(plan.dns, vec!["10.9.16.1"]);
    assert!(plan.apps.is_none());
}

#[test]
fn bad_headers_and_ppp_lengths_fail_before_dispatch() {
    for frame in [
        &[16, 1, 0, 7][..],
        &[16, 0, 0, 0],
        &[32, 1, 0, 8],
        &[16, 1, 16, 0],
    ] {
        assert!(length(frame).is_err());
    }
    assert_eq!(length(&REQUEST), Ok(14));
    assert!(decode(&[2, 1, 0, 5]).is_err());
    assert!(options(&[1, 0]).is_err());
    assert!(options(&[1, 8, 0, 0]).is_err());
    assert!(options(&[1]).is_err());
    assert!(prefix(IP, 4090).is_err());
}

#[test]
fn every_fragment_boundary_yields_the_same_frames() {
    let data = [ack(), control(8).to_vec()].concat();
    for split in 0..=data.len() {
        let mut pending = vec![];
        let mut received = vec![];
        for part in [&data[..split], &data[split..]] {
            pending.extend(part);
            let n = consume(&pending, |f| {
                received.push(f.to_vec());
                Ok(())
            })
            .unwrap();
            pending.drain(..n);
        }
        assert_eq!(received, vec![ack(), control(8).to_vec()]);
        assert!(pending.is_empty());
    }
}

#[test]
fn pap_consumes_exactly_the_message_and_accepts_empty_acks() {
    for data in [&[][..], &[0], b"\x02OK"] {
        assert!(pap_ack(2, data).is_ok());
    }
    assert!(pap_ack(2, b"\x03OK").is_err());
    assert!(pap_ack(3, b"\x02NO").is_err());
}

#[test]
fn proxy_does_not_treat_an_error_containing_200_as_success() {
    let mut cfg = profile();
    cfg.boolean_setting
        .insert("PROXY_DO_USE_PROXY".into(), true);
    cfg.string_setting
        .insert("PROXY_HOSTNAME".into(), "proxy.example".into());
    let mut peer = Peer::default();
    peer.input
        .push_back(b"HTTP/1.1 407 Error 200\r\n\r\n".to_vec());
    assert_eq!(
        transport::run(&cfg, &mut peer),
        Err("PROXY: ERR_AUTHENTICATION_FAILED")
    );
    assert!(peer.sent[0].starts_with(b"CONNECT vpn.example:443"));
    assert!(!peer.tls);
}

#[test]
fn truncated_or_oversized_response_does_not_start_sstp() {
    for parts in [vec![b"HTTP/1.1 200".to_vec()], vec![vec![b'X'; 16384]; 2]] {
        let mut peer = Peer {
            input: parts.into(),
            ..Peer::default()
        };
        assert!(transport::run(&profile(), &mut peer).is_err());
        assert_eq!(peer.sent.len(), 1);
    }
}

#[test]
fn no_plain_password_when_pap_disabled() {
    let mut cfg = profile();
    cfg.set_setting
        .insert("PPP_AUTH_PROTOCOLS".into(), vec!["MSCHAPv2".into()]);
    let mut n = Negotiation::new(&cfg).unwrap();
    assert_eq!(
        n.peer_request(&cfg, LCP, 23, &[3, 4, 0xc0, 0x23]).unwrap(),
        packet(LCP, 3, 23, &[3, 5, 0xc2, 0x23, 0x81]).unwrap()
    );
    assert!(!n.peer_lcp);
}

#[test]
fn bad_authenticator_never_opens_tunnel() {
    let cfg = profile();
    let mut peer = Peer::default();
    let mut client = Session::start(&cfg, vec![1], &mut peer).unwrap();
    let mut challenge = vec![16];
    challenge.extend(0..16);
    for frame in [
        ack(),
        packet(LCP, 1, 2, &[3, 5, 0xc2, 0x23, 0x81]).unwrap(),
        packet(LCP, 2, 0, &[1, 4, 5, 220]).unwrap(),
        packet(CHAP, 1, 3, &challenge).unwrap(),
    ] {
        client.receive(&frame, 0, &mut peer).unwrap();
    }
    assert_eq!(peer.sent.last().unwrap()[12], 49);
    assert!(client
        .receive(&packet(CHAP, 3, 3, b"S=wrong").unwrap(), 1, &mut peer)
        .is_err());
    assert!(peer.plan.is_none());
}

#[test]
fn eap_success_requires_verified_mschapv2() {
    let mut cfg = profile();
    cfg.set_setting
        .insert("PPP_AUTH_PROTOCOLS".into(), vec!["EAP-MSCHAPv2".into()]);
    let mut peer = Peer::default();
    let mut client = Session::start(&cfg, vec![], &mut peer).unwrap();
    for frame in [
        ack(),
        packet(LCP, 1, 2, &[3, 4, 0xc2, 0x27]).unwrap(),
        packet(LCP, 2, 0, &[1, 4, 5, 220]).unwrap(),
        packet(EAP, 1, 3, &[1]).unwrap(),
    ] {
        client.receive(&frame, 0, &mut peer).unwrap();
    }
    assert_eq!(
        peer.sent.last().unwrap(),
        &packet(EAP, 2, 3, b"\x01User").unwrap()
    );
    assert!(client
        .receive(&packet(EAP, 3, 3, &[]).unwrap(), 1, &mut peer)
        .is_err());
}

#[test]
fn negotiated_ipv6_and_custom_routes() {
    let mut cfg = profile();
    cfg.boolean_setting.insert("PPP_IPv6_ENABLED".into(), true);
    cfg.boolean_setting
        .insert("ROUTE_DO_ADD_CUSTOM_ROUTES".into(), true);
    cfg.string_setting.insert(
        "ROUTE_CUSTOM_ROUTES".into(),
        "192.168.1.0/24\r\n\n2001:db8::/32".into(),
    );
    let mut n = Negotiation::new(&cfg).unwrap();
    n.revise(&cfg, IPV6CP, 3, &[1, 10, 0, 0, 0, 0, 0, 0, 0, 1])
        .unwrap();
    let plan = cfg.network([10, 0, 0, 1], [0; 4], n.ipv6).unwrap();
    assert_eq!(plan.addresses[1], ("fe80::1".parse().unwrap(), 64));
    assert_eq!(
        plan.routes,
        vec![
            ("0.0.0.0".into(), 0),
            ("::".into(), 0),
            ("192.168.1.0".into(), 24),
            ("2001:db8::".into(), 32)
        ]
    );
}

#[test]
fn outgoing_frames_keep_their_ip_version() {
    let mut v6 = vec![0; 40];
    v6[0] = 0x60;
    let mut v4 = [vec![0; 8], ipv4()].concat();
    let mut v6 = [vec![0; 8], v6].concat();
    assert!(!transport::wrap_ip(&mut v6, true, false).unwrap());
    assert!(transport::wrap_ip(&mut v4, true, true).unwrap());
    assert!(transport::wrap_ip(&mut v6, true, true).unwrap());
    assert_eq!(&v4[..8], &[16, 0, 0, 28, 255, 3, 0, 33]);
    assert_eq!(&v6[..8], &[16, 0, 0, 48, 255, 3, 0, 87]);
}

#[test]
fn timeout_and_disconnect_are_bounded() {
    let cfg = profile();
    let mut peer = Peer::default();
    let mut client = Session::start(&cfg, vec![], &mut peer).unwrap();
    client.tick(60_000, &mut peer).unwrap();
    client.tick(120_000, &mut peer).unwrap();
    assert_eq!(peer.sent.len(), 3);
    assert_eq!(
        client.tick(180_000, &mut peer),
        Err("SSTP_REQUEST: ERR_TIMEOUT")
    );
    assert!(client.receive(&control(6), 180_001, &mut peer).is_err());
    assert_eq!(peer.sent.last().unwrap(), &control(7));
}
