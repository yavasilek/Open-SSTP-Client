//! TLS policy is derived from the session profile and the capabilities of
//! the actual Android provider, including a user-selected trust store.
use crate::{config::Profile, Result};
use serde::{Deserialize, Serialize};

pub const CONNECT_MS: i32 = 10_000;
pub const READ_MS: i32 = 1_000;

#[derive(Deserialize)]
struct Supported {
    versions: Vec<String>,
    suites: Vec<String>,
}

#[derive(Serialize)]
pub struct Plan<'a> {
    host: &'a str,
    verify: bool,
    version: Option<&'a str>,
    sni: Option<&'a str>,
    suites: Option<Vec<String>>,
    handshake_ms: i32,
    read_ms: i32,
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

    pub fn tls_plan(&self, capabilities: &[u8]) -> Result<Plan<'_>> {
        let supported: Supported = serde_json::from_slice(capabilities)
            .map_err(|_| "SSL: Cannot read provider capabilities")?;
        let version = self.string("SSL_VERSION");
        let version = (version != "DEFAULT").then_some(version);
        if version.is_some_and(|v| !supported.versions.iter().any(|s| s == v)) {
            return Err("SSL: Unsupported TLS version");
        }
        let suites = if self.flag("SSL_DO_SELECT_SUITES") {
            let selected = self
                .set_setting
                .get("SSL_SUITES")
                .ok_or("SSL: Select at least one cipher suite")?;
            let suites: Vec<_> = supported
                .suites
                .into_iter()
                .filter(|s| selected.contains(s))
                .collect();
            if suites.is_empty() {
                return Err("SSL: No supported cipher suites");
            }
            Some(suites)
        } else {
            None
        };
        Ok(Plan {
            host: self.host(),
            verify: self.flag("SSL_DO_VERIFY"),
            version,
            sni: self
                .flag("SSL_DO_USE_CUSTOM_SNI")
                .then(|| self.string("SSL_CUSTOM_SNI")),
            suites,
            handshake_ms: CONNECT_MS,
            read_ms: READ_MS,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    const PROVIDER: &[u8] = br#"{"versions":["TLSv1.3","TLSv1.2"],"suites":["A","B"]}"#;
    #[test]
    fn tls_defaults_and_explicit_options() {
        let mut cfg = Profile::parse(br#"{"stringSetting":{"HOME_HOSTNAME":"vpn.example","SSL_CUSTOM_SNI":"sni.example","HOME_PASSWORD":"secret"}}"#).unwrap();
        let plan = cfg.tls_plan(PROVIDER).unwrap();
        assert!(
            plan.verify && plan.version.is_none() && plan.sni.is_none() && plan.suites.is_none()
        );
        assert!(!serde_json::to_string(&plan).unwrap().contains("secret"));
        cfg.boolean_setting
            .insert("SSL_DO_USE_CUSTOM_SNI".into(), true);
        assert!(cfg.validate_android(23).is_err());
        cfg.validate_android(24).unwrap();
        cfg.boolean_setting
            .insert("SSL_DO_SELECT_SUITES".into(), true);
        cfg.set_setting
            .insert("SSL_SUITES".into(), vec!["unknown".into()]);
        assert!(cfg.tls_plan(PROVIDER).is_err());
        cfg.set_setting
            .get_mut("SSL_SUITES")
            .unwrap()
            .push("B".into());
        let plan = cfg.tls_plan(PROVIDER).unwrap();
        assert_eq!(plan.suites.unwrap(), ["B"]);
        assert_eq!(plan.sni, Some("sni.example"));
        assert_eq!(plan.host, "vpn.example");
        cfg.string_setting
            .insert("SSL_VERSION".into(), "TLSv1.4".into());
        assert!(cfg.tls_plan(PROVIDER).is_err());
        cfg.boolean_setting
            .insert("SSL_DO_SPECIFY_CERT".into(), true);
        assert!(cfg.cert_directory().is_err());
    }
}
