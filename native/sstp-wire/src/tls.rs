//! TLS and certificate verification for SSTP. Android supplies trust anchors
//! only. The peer identity is the configured VPN endpoint even with custom SNI.
use crate::{config::Profile, Result};
use rustls::{
    client::{
        danger::{HandshakeSignatureValid, ServerCertVerified, ServerCertVerifier},
        verify_server_cert_signed_by_trust_anchor, verify_server_name,
    },
    crypto::{
        ring, verify_tls12_signature, verify_tls13_signature, CryptoProvider,
        WebPkiSupportedAlgorithms,
    },
    pki_types::{CertificateDer, DnsName, ServerName, UnixTime},
    server::ParsedCertificate,
    version::{TLS12, TLS13},
    CertificateError, ClientConfig, ClientConnection, DigitallySignedStruct, Error,
    ProtocolVersion, RootCertStore, SignatureScheme, SupportedCipherSuite,
    SupportedProtocolVersion,
};
use std::sync::{Arc, OnceLock};

pub const VERSIONS: [&str; 3] = ["DEFAULT", "TLSv1.3", "TLSv1.2"];
const INVALID_NAME: &str = "SSL: Invalid server name or IP address";
const WRONG_NAME: &str = "SSL: Server certificate does not match the VPN hostname";
const NO_SUITE: &str = "SSL: No compatible cipher suites. Check TLS settings in Advanced.";
const UNTRUSTED: &str = "CERT_PATH: ERR_VERIFICATION_FAILED";

// Keep the IANA names used by Android profiles, including the three TLS 1.3 suites.
fn suite_name(suite: SupportedCipherSuite) -> String {
    format!("{:?}", suite.suite()).replacen("TLS13_", "TLS_", 1)
}

// ring provides the conventional TLS 1.2/1.3 groups on all four Android
// ABIs without adding a second native build system to the APK.
#[expect(deprecated, reason = "ring has no post-quantum groups")]
pub(crate) fn provider() -> CryptoProvider {
    ring::default_provider()
}

pub fn suites() -> Vec<String> {
    provider()
        .cipher_suites
        .into_iter()
        .map(suite_name)
        .collect()
}

struct Options {
    provider: CryptoProvider,
    versions: Vec<&'static SupportedProtocolVersion>,
    identity: ServerName<'static>,
    sni: ServerName<'static>,
}

impl Profile {
    pub fn cert_directory(&self) -> Result<&str> {
        if !self.flag("SSL_DO_SPECIFY_CERT") {
            return Ok("");
        }
        self.uri_setting
            .get("SSL_CERT_DIR")
            .map(String::as_str)
            .filter(|s| !s.is_empty())
            .ok_or("CERT: Select a trusted certificates folder in Advanced settings.")
    }

    fn tls_options(&self) -> Result<Options> {
        let identity = ServerName::try_from(self.host().to_owned()).map_err(|_| INVALID_NAME)?;
        let sni = if self.flag("SSL_DO_USE_CUSTOM_SNI") {
            let name = DnsName::try_from(self.string("SSL_CUSTOM_SNI").to_owned())
                .map_err(|_| "SSL: Invalid SNI hostname")?;
            ServerName::DnsName(name)
        } else {
            identity.clone()
        };
        let versions: Vec<&'static SupportedProtocolVersion> = match self.string("SSL_VERSION") {
            "DEFAULT" => vec![&TLS13, &TLS12],
            "TLSv1.3" => vec![&TLS13],
            "TLSv1.2" => vec![&TLS12],
            _ => return Err("SSL: Choose DEFAULT, TLSv1.2 or TLSv1.3 in Advanced settings"),
        };
        let mut provider = provider();
        if self.flag("SSL_DO_SELECT_SUITES") {
            let allowed = self.set_setting.get("SSL_SUITES").ok_or(NO_SUITE)?;
            provider
                .cipher_suites
                .retain(|s| allowed.contains(&suite_name(*s)));
        }
        provider
            .cipher_suites
            .retain(|s| versions.contains(&s.version()));
        if provider.cipher_suites.is_empty() {
            return Err(NO_SUITE);
        }
        Ok(Options {
            provider,
            versions,
            identity,
            sni,
        })
    }

    pub fn validate_tls(&self) -> Result<()> {
        self.cert_directory()?;
        self.tls_options().map(|_| ())
    }
}

// The name sent in ClientHello can differ from the name to authenticate.
// Use rustls' WebPKI checks and provider for both versions. The legacy hostname
// switch affects only the SAN check, never path, expiry, EKU or signatures.
#[derive(Debug)]
struct EndpointVerifier {
    anchors: RootCertStore,
    algorithms: WebPkiSupportedAlgorithms,
    identity: Option<ServerName<'static>>,
    rejected: Arc<OnceLock<Vec<u8>>>,
}

impl ServerCertVerifier for EndpointVerifier {
    fn verify_server_cert(
        &self,
        leaf: &CertificateDer<'_>,
        intermediates: &[CertificateDer<'_>],
        _sni: &ServerName<'_>,
        _ocsp: &[u8],
        now: UnixTime,
    ) -> std::result::Result<ServerCertVerified, Error> {
        let cert = ParsedCertificate::try_from(leaf)?;
        verify_server_cert_signed_by_trust_anchor(
            &cert,
            &self.anchors,
            intermediates,
            now,
            self.algorithms.all,
        )
        .inspect_err(|err| {
            if matches!(
                err,
                Error::InvalidCertificate(CertificateError::UnknownIssuer)
            ) {
                let _ = self.rejected.set(leaf.as_ref().to_vec());
            }
        })?;
        if let Some(identity) = &self.identity {
            verify_server_name(&cert, identity)?;
        }
        Ok(ServerCertVerified::assertion())
    }

    fn verify_tls12_signature(
        &self,
        message: &[u8],
        cert: &CertificateDer<'_>,
        dss: &DigitallySignedStruct,
    ) -> std::result::Result<HandshakeSignatureValid, Error> {
        verify_tls12_signature(message, cert, dss, &self.algorithms)
    }

    fn verify_tls13_signature(
        &self,
        message: &[u8],
        cert: &CertificateDer<'_>,
        dss: &DigitallySignedStruct,
    ) -> std::result::Result<HandshakeSignatureValid, Error> {
        verify_tls13_signature(message, cert, dss, &self.algorithms)
    }

    fn supported_verify_schemes(&self) -> Vec<SignatureScheme> {
        self.algorithms.supported_schemes()
    }
}

pub struct Tls {
    pub connection: ClientConnection,
    pub rejected: Arc<OnceLock<Vec<u8>>>,
}

impl Tls {
    #[cfg(test)]
    pub fn new(cfg: &Profile, roots: Vec<Vec<u8>>) -> Result<Self> {
        let mut anchors = RootCertStore::empty();
        for der in roots {
            Self::add_root(&mut anchors, der, cfg.flag("SSL_DO_SPECIFY_CERT"))?;
        }
        Self::with_anchors(cfg, anchors)
    }

    // Ignore unsupported system anchors, but fail closed on a malformed
    // explicitly selected certificate. DER can be dropped after each add.
    pub fn add_root(anchors: &mut RootCertStore, der: Vec<u8>, custom: bool) -> Result<()> {
        if anchors.add(CertificateDer::from(der)).is_err() && custom {
            return Err("CERT: ERR_PARSING_FAILED");
        }
        Ok(())
    }

    pub fn with_anchors(cfg: &Profile, anchors: RootCertStore) -> Result<Self> {
        if anchors.is_empty() {
            return Err("CERT: No usable trusted certificates");
        }
        let options = cfg.tls_options()?;
        let rejected = Arc::new(OnceLock::new());
        let verifier = EndpointVerifier {
            anchors,
            algorithms: options.provider.signature_verification_algorithms,
            identity: cfg.flag("SSL_DO_VERIFY").then_some(options.identity),
            rejected: rejected.clone(),
        };
        let config = ClientConfig::builder_with_provider(Arc::new(options.provider))
            .with_protocol_versions(&options.versions)
            .map_err(|_| NO_SUITE)?
            .dangerous()
            .with_custom_certificate_verifier(Arc::new(verifier))
            .with_no_client_auth();
        let connection = ClientConnection::new(Arc::new(config), options.sni)
            .map_err(|_| "SSL: Cannot start TLS")?;
        Ok(Self {
            connection,
            rejected,
        })
    }

    pub fn peer(&self) -> Result<Vec<u8>> {
        if self.connection.is_handshaking() {
            return Err("SSL: Incomplete handshake");
        }
        self.connection
            .peer_certificates()
            .and_then(|chain| chain.first())
            .map(|cert| cert.as_ref().to_vec())
            .ok_or("SSL: Server certificate missing")
    }

    pub fn parameters(&self) -> Result<(&'static str, String)> {
        let protocol = match self.connection.protocol_version() {
            Some(ProtocolVersion::TLSv1_3) => "TLSv1.3",
            Some(ProtocolVersion::TLSv1_2) => "TLSv1.2",
            _ => return Err("SSL: No TLS version negotiated"),
        };
        let suite = self.connection.negotiated_cipher_suite().ok_or(NO_SUITE)?;
        Ok((protocol, suite_name(suite)))
    }
}

pub fn describe(err: Error) -> &'static str {
    match err {
        Error::InvalidCertificate(
            CertificateError::NotValidForName | CertificateError::NotValidForNameContext { .. },
        ) => WRONG_NAME,
        Error::InvalidCertificate(
            CertificateError::Expired | CertificateError::ExpiredContext { .. },
        ) => "CERT: Certificate expired. Check the server and device time.",
        Error::InvalidCertificate(
            CertificateError::NotValidYet | CertificateError::NotValidYetContext { .. },
        ) => "CERT: Certificate not yet valid. Check the device time.",
        Error::InvalidCertificate(_) => UNTRUSTED,
        Error::AlertReceived(_) => "SSL: Server sent a TLS alert",
        Error::PeerIncompatible(_) => "SSL: No compatible TLS parameters",
        _ => "SSL: Invalid TLS message",
    }
}
