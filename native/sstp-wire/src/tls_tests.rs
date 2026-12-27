//! Loopback tests exercise the real rustls record layer and the native TCP
//! poll loop. Test keys exist only for the lifetime of each test.
use crate::{
    channel::{Channel, SocketControl},
    config::Profile,
    tls::Tls,
    Result,
};
use rustls::{pki_types::PrivatePkcs8KeyDer, ServerConfig, ServerConnection, StreamOwned};
use std::{
    io::{Read, Write},
    net::TcpListener,
    sync::Arc,
    thread,
    time::{Duration, Instant},
};

#[derive(Default)]
struct Platform {
    protected: bool,
    cancel: bool,
}
impl SocketControl for Platform {
    fn protect(&mut self, fd: i32) -> Result<()> {
        assert!(fd >= 0);
        self.protected = true;
        Ok(())
    }
    fn check_cancelled(&mut self) -> Result<()> {
        if self.cancel {
            Err("VPN: Stopped")
        } else {
            Ok(())
        }
    }
}

fn profile(host: &str, version: &str) -> Profile {
    let mut cfg = Profile::default();
    cfg.string_setting
        .insert("HOME_HOSTNAME".into(), host.into());
    cfg.string_setting
        .insert("SSL_VERSION".into(), version.into());
    cfg
}

struct Peer {
    channel: Channel,
    platform: Platform,
    cert: Vec<u8>,
    server: thread::JoinHandle<Option<String>>,
}

fn peer() -> Peer {
    peer_with(
        rcgen::CertificateParams::new(vec!["router.test".into(), "127.0.0.1".into()]).unwrap(),
    )
}

fn peer_with(params: rcgen::CertificateParams) -> Peer {
    let key = rcgen::KeyPair::generate().unwrap();
    let leaf = params.self_signed(&key).unwrap().der().clone();
    let config = ServerConfig::builder_with_provider(Arc::new(crate::tls::provider()))
        .with_safe_default_protocol_versions()
        .unwrap()
        .with_no_client_auth()
        .with_single_cert(
            vec![leaf.clone()],
            PrivatePkcs8KeyDer::from(key.serialize_der()).into(),
        )
        .unwrap();
    let listener = TcpListener::bind(("127.0.0.1", 0)).unwrap();
    let port = listener.local_addr().unwrap().port();
    let server = thread::spawn(move || {
        let (tcp, _) = listener.accept().unwrap();
        tcp.set_read_timeout(Some(Duration::from_secs(3))).unwrap();
        let conn = ServerConnection::new(Arc::new(config)).unwrap();
        let mut stream = StreamOwned::new(conn, tcp);
        let mut buf = [0; 4];
        if stream.read_exact(&mut buf).is_err() {
            return None;
        }
        if buf == [16, 0, 0, 28] {
            let mut frame = [0; 28];
            frame[..4].copy_from_slice(&buf);
            stream.read_exact(&mut frame[4..]).unwrap();
            assert_eq!(frame[4..8], [255, 3, 0, 33]);
            stream.write_all(&frame).unwrap();
        } else {
            assert_eq!(&buf, b"ping");
            stream.write_all(b"pong").unwrap();
        }
        stream.flush().unwrap();
        stream.conn.server_name().map(str::to_owned)
    });
    let mut platform = Platform::default();
    let channel = Channel::connect("127.0.0.1", port.into(), &mut platform).unwrap();
    assert!(platform.protected);
    Peer {
        channel,
        platform,
        cert: leaf.to_vec(),
        server,
    }
}

#[test]
fn verified_tls12_and_tls13_records_return_exact_leaf_for_sstp_binding() {
    for (version, host) in [("TLSv1.2", "router.test"), ("TLSv1.3", "127.0.0.1")] {
        let mut cfg = profile(host, version);
        cfg.boolean_setting
            .insert("SSL_DO_USE_CUSTOM_SNI".into(), true);
        cfg.string_setting
            .insert("SSL_CUSTOM_SNI".into(), "edge.test".into());
        let Peer {
            mut channel,
            mut platform,
            cert,
            server,
        } = peer();
        let tls = Tls::new(&cfg, vec![cert.clone()]).unwrap();
        let seen = channel.handshake(tls, &mut platform).unwrap();
        assert_eq!(seen, cert);
        let (negotiated, cipher) = channel.tls.as_ref().unwrap().parameters().unwrap();
        assert_eq!(negotiated, version);
        assert!(crate::tls::suites().contains(&cipher));
        channel.send(b"ping", &mut platform).unwrap();
        let mut buf = [0; 16];
        let start = Instant::now();
        while channel
            .read(&mut buf, &mut platform, std::time::Duration::from_secs(1))
            .unwrap()
            == 0
        {
            assert!(start.elapsed() < Duration::from_secs(3));
        }
        assert_eq!(&buf[..4], b"pong");
        assert_eq!(server.join().unwrap().as_deref(), Some("edge.test"));
    }
}

#[test]
fn custom_sni_cannot_substitute_for_the_endpoint_identity() {
    let mut cfg = profile("other.test", "DEFAULT");
    cfg.boolean_setting
        .insert("SSL_DO_USE_CUSTOM_SNI".into(), true);
    cfg.string_setting
        .insert("SSL_CUSTOM_SNI".into(), "router.test".into());
    let Peer {
        mut channel,
        mut platform,
        cert,
        server,
    } = peer();
    let tls = Tls::new(&cfg, vec![cert]).unwrap();
    let error = channel.handshake(tls, &mut platform).unwrap_err();
    assert!(error.contains("does not match"));
    drop(channel);
    assert_eq!(server.join().unwrap(), None);
}

#[test]
fn unknown_issuer_rejected_even_with_hostname_switch_off() {
    let mut cfg = profile("router.test", "DEFAULT");
    cfg.boolean_setting.insert("SSL_DO_VERIFY".into(), false);
    let Peer {
        mut channel,
        mut platform,
        cert,
        server,
    } = peer();
    // Distinct subject, not just a new key with the same issuer DN.
    let mut params = rcgen::CertificateParams::new(vec!["unrelated.test".into()]).unwrap();
    params
        .distinguished_name
        .push(rcgen::DnType::CommonName, "Unrelated issuer");
    let unrelated = params
        .self_signed(&rcgen::KeyPair::generate().unwrap())
        .unwrap();
    let tls = Tls::new(&cfg, vec![unrelated.der().to_vec()]).unwrap();
    let rejected = tls.rejected.clone();
    assert_eq!(
        channel.handshake(tls, &mut platform).unwrap_err(),
        "CERT_PATH: ERR_VERIFICATION_FAILED"
    );
    assert_eq!(rejected.get(), Some(&cert));
    drop(channel);
    assert_eq!(server.join().unwrap(), None);
}

#[test]
fn incompatible_or_missing_trust_and_tls_options_fail_closed() {
    let mut cfg = profile("router.test", "TLSv1.3");
    assert!(Tls::new(&cfg, Vec::new()).is_err());
    assert!(Tls::new(&cfg, vec![vec![0; 10]]).is_err());
    cfg.boolean_setting
        .insert("SSL_DO_SELECT_SUITES".into(), true);
    cfg.set_setting.insert(
        "SSL_SUITES".into(),
        vec!["TLS_ECDHE_RSA_WITH_AES_128_GCM_SHA256".into()],
    );
    assert!(cfg.validate().is_err());
    cfg.set_setting
        .insert("SSL_SUITES".into(), vec!["TLS_AES_128_GCM_SHA256".into()]);
    cfg.validate().unwrap();
    cfg.string_setting
        .insert("SSL_VERSION".into(), "TLSv1.1".into());
    assert!(cfg.validate().is_err());
    cfg.string_setting
        .insert("SSL_VERSION".into(), "DEFAULT".into());
    cfg.boolean_setting
        .insert("SSL_DO_SPECIFY_CERT".into(), true);
    assert!(cfg.validate().is_err());
}

#[test]
fn cancellation_interrupts_silent_handshake() {
    let listener = TcpListener::bind(("127.0.0.1", 0)).unwrap();
    let mut platform = Platform::default();
    let mut channel = Channel::connect(
        "127.0.0.1",
        listener.local_addr().unwrap().port().into(),
        &mut platform,
    )
    .unwrap();
    let (_tcp, _) = listener.accept().unwrap();
    let ca = rcgen::generate_simple_self_signed(vec!["router.test".into()]).unwrap();
    let tls = Tls::new(
        &profile("router.test", "DEFAULT"),
        vec![ca.cert.der().to_vec()],
    )
    .unwrap();
    platform.cancel = true;
    assert_eq!(
        channel.handshake(tls, &mut platform).unwrap_err(),
        "VPN: Stopped"
    );
}

#[test]
fn expired_certificate_rejected_before_sstp() {
    let mut params = rcgen::CertificateParams::new(vec!["router.test".into()]).unwrap();
    params.not_after = rcgen::date_time_ymd(2000, 1, 1);
    let Peer {
        mut channel,
        mut platform,
        cert,
        server,
    } = peer_with(params);
    let tls = Tls::new(&profile("router.test", "DEFAULT"), vec![cert]).unwrap();
    assert!(channel
        .handshake(tls, &mut platform)
        .unwrap_err()
        .contains("expired"));
    drop(channel);
    assert_eq!(server.join().unwrap(), None);
}

#[test]
fn native_loop_moves_tun_datagrams_in_both_directions() {
    use std::os::{fd::AsRawFd, unix::net::UnixDatagram};
    let Peer {
        mut channel,
        mut platform,
        cert,
        server,
    } = peer();
    let cfg = profile("router.test", "DEFAULT");
    let tls = Tls::new(&cfg, vec![cert]).unwrap();
    channel.handshake(tls, &mut platform).unwrap();
    let (tun, device) = UnixDatagram::pair().unwrap();
    tun.set_nonblocking(true).unwrap();
    device
        .set_read_timeout(Some(Duration::from_secs(2)))
        .unwrap();
    let network = cfg.network([10, 0, 0, 2], [10, 0, 0, 1], [0; 8]).unwrap();
    channel.activate(tun.as_raw_fd(), &network).unwrap();
    assert_eq!(crate::traffic::display(0, false)[5], "0 B");
    let mut packet = [0; 20];
    packet[0] = 0x45;
    packet[3] = 20;
    device.send(&packet).unwrap();
    let mut buf = [0; 28];
    let mut offset = 0;
    let start = Instant::now();
    while offset < buf.len() {
        let n = channel
            .read(
                &mut buf[offset..],
                &mut platform,
                std::time::Duration::from_secs(1),
            )
            .unwrap();
        assert!(n >= 0 && start.elapsed() < Duration::from_secs(3));
        offset += n as usize;
    }
    assert_eq!(
        crate::traffic::display(1000, false)[3..],
        ["0 B", "20 B", "20 B"]
    );
    channel.deliver(&buf[8..]).unwrap();
    assert_eq!(
        crate::traffic::display(2000, false)[3..],
        ["20 B", "20 B", "40 B"]
    );
    let mut delivered = [0; 20];
    assert_eq!(device.recv(&mut delivered).unwrap(), 20);
    assert_eq!(delivered, packet);
    drop(channel);
    assert_eq!(crate::traffic::display(3000, false)[5], "0 B");
    assert_eq!(server.join().unwrap().as_deref(), Some("router.test"));
}
