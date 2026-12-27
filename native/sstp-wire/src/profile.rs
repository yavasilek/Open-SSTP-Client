//! The exported five-map format is independent of SharedPreferences, where
//! numbers and URIs are strings. Both directions use the same allowlist.
#[cfg(not(target_os = "android"))]
use crate::config::EAP;
use crate::{
    config::{Profile, CHAP, PAP},
    Result,
};
use serde_json::{json, Value};
use std::collections::BTreeMap;

pub const ALLOWED: &str = "Allowed Apps";
pub const DISALLOWED: &str = "Disallowed Apps";

fn entries<T>(items: impl IntoIterator<Item = (&'static str, T)>) -> BTreeMap<String, T> {
    items.into_iter().map(|(k, v)| (k.to_owned(), v)).collect()
}

impl Default for Profile {
    fn default() -> Self {
        Self {
            boolean_setting: entries([
                ("SSL_DO_VERIFY", true),
                ("SSL_DO_SPECIFY_CERT", false),
                ("SSL_DO_SELECT_SUITES", false),
                ("SSL_DO_USE_CUSTOM_SNI", false),
                ("PROXY_DO_USE_PROXY", false),
                ("PPP_IPv4_ENABLED", true),
                ("PPP_DO_REQUEST_STATIC_IPv4_ADDRESS", false),
                ("PPP_IPv6_ENABLED", false),
                ("DNS_DO_REQUEST_ADDRESS", true),
                ("DNS_DO_USE_CUSTOM_SERVER", false),
                ("ROUTE_DO_ADD_DEFAULT_ROUTE", true),
                ("ROUTE_DO_ROUTE_PRIVATE_ADDRESSES", false),
                ("ROUTE_DO_ADD_CUSTOM_ROUTES", false),
                ("ROUTE_DO_ENABLE_APP_BASED_RULE", false),
                ("ROUTE_DO_SHOW_BACKGROUND_APPS", false),
                ("RECONNECTION_ENABLED", false),
                ("LOG_DO_SAVE_LOG", false),
            ]),
            int_setting: entries([
                ("SSL_PORT", 443),
                ("PROXY_PORT", 8080),
                ("PPP_MRU", 1500),
                ("PPP_MTU", 1500),
                ("PPP_AUTH_TIMEOUT", 3),
                ("RECONNECTION_COUNT", 3),
                ("RECONNECTION_INTERVAL", 10),
            ]),
            string_setting: entries(
                [
                    ("HOME_HOSTNAME", ""),
                    ("HOME_USERNAME", ""),
                    ("HOME_PASSWORD", ""),
                    ("SSL_VERSION", "DEFAULT"),
                    ("SSL_CUSTOM_SNI", ""),
                    ("PROXY_HOSTNAME", ""),
                    ("PROXY_USERNAME", ""),
                    ("PROXY_PASSWORD", ""),
                    ("PPP_STATIC_IPv4_ADDRESS", ""),
                    ("DNS_CUSTOM_ADDRESS", ""),
                    ("ROUTE_CUSTOM_ROUTES", ""),
                    ("ROUTE_APP_LIST_TYPE", ALLOWED),
                ]
                .map(|(k, v)| (k, v.to_owned())),
            ),
            set_setting: entries([
                ("SSL_SUITES", vec![]),
                ("PPP_AUTH_PROTOCOLS", vec![PAP.to_owned(), CHAP.to_owned()]),
                ("ROUTE_SELECTED_APPS", vec![]),
            ]),
            uri_setting: entries([("SSL_CERT_DIR", String::new()), ("LOG_DIR", String::new())]),
        }
    }
}

fn overlay<T>(target: &mut BTreeMap<String, T>, source: &mut BTreeMap<String, T>) -> usize {
    let before = source.len();
    for (k, v) in target {
        if let Some(value) = source.remove(k) {
            *v = value;
        }
    }
    before - source.len()
}

impl Profile {
    pub fn parse(data: &[u8]) -> Result<Self> {
        let data = data.strip_prefix(b"\xef\xbb\xbf").unwrap_or(data);
        let mut raw: Self = serde_json::from_slice(data).map_err(|_| "PROFILE: Invalid JSON")?;
        let mut cfg = Self::default();
        let count = overlay(&mut cfg.boolean_setting, &mut raw.boolean_setting)
            + overlay(&mut cfg.int_setting, &mut raw.int_setting)
            + overlay(&mut cfg.string_setting, &mut raw.string_setting)
            + overlay(&mut cfg.set_setting, &mut raw.set_setting)
            + overlay(&mut cfg.uri_setting, &mut raw.uri_setting);
        if count == 0 {
            return Err("PROFILE: Empty profile");
        }
        Ok(cfg)
    }

    pub fn from_preferences(data: &[u8]) -> Result<Self> {
        let mut flat: serde_json::Map<String, Value> =
            serde_json::from_slice(data).map_err(|_| "PROFILE: Invalid preferences")?;
        let mut cfg = Self::default();
        cfg.patch(&mut flat);
        Ok(cfg)
    }

    pub fn patch(&mut self, flat: &mut serde_json::Map<String, Value>) {
        let cfg = self;
        for (key, value) in &mut cfg.boolean_setting {
            if let Some(v) = flat.get(key).and_then(Value::as_bool) {
                *value = v;
            }
        }
        for (key, value) in &mut cfg.int_setting {
            if let Some(v) = flat
                .get(key)
                .and_then(Value::as_str)
                .and_then(|s| s.parse().ok())
            {
                *value = v;
            }
        }
        for (key, value) in &mut cfg.string_setting {
            if let Some(Value::String(v)) = flat.remove(key) {
                if matches!(key.as_str(), "HOME_PASSWORD" | "PROXY_PASSWORD") {
                    zeroize::Zeroize::zeroize(value);
                }
                *value = v;
            }
        }
        for key in ["SSL_CERT_DIR", "LOG_DIR"] {
            if let Some(Value::String(v)) = flat.remove(key) {
                cfg.uri_setting.insert(key.to_owned(), v);
            }
        }
        for (key, value) in &mut cfg.set_setting {
            if let Some(Value::Array(items)) = flat.remove(key) {
                *value = items
                    .into_iter()
                    .filter_map(|v| match v {
                        Value::String(item) => Some(item),
                        _ => None,
                    })
                    .collect();
            }
        }
        cfg.normalize();
    }

    pub fn normalize(&mut self) {
        for value in self.set_setting.values_mut() {
            // Missing keys and explicit defaults must produce the same export.
            value.sort();
            value.dedup();
        }
        self.uri_setting.retain(|_, value| !value.is_empty());
    }

    pub fn preferences(&self) -> Value {
        let mut flat = serde_json::Map::new();
        for (k, v) in &self.boolean_setting {
            flat.insert(k.clone(), Value::Bool(*v));
        }
        for (k, v) in &self.int_setting {
            flat.insert(k.clone(), Value::String(v.to_string()));
        }
        for (k, v) in self.string_setting.iter().chain(&self.uri_setting) {
            flat.insert(k.clone(), Value::String(v.clone()));
        }
        for (k, v) in &self.set_setting {
            flat.insert(k.clone(), json!(v));
        }
        Value::Object(flat)
    }

    #[cfg(not(target_os = "android"))]
    pub fn summary(&self) -> String {
        format!(
            "[Hostname]\n{}\n\n[Username]\n{}\n\n[Port Number]\n{}",
            self.host(),
            self.string("HOME_USERNAME"),
            self.int("SSL_PORT")
        )
    }
}

#[cfg(not(target_os = "android"))]
pub fn settings() -> Value {
    json!({
        "defaults": Profile::default().preferences(),
        "tlsVersions": crate::tls::VERSIONS,
        "tlsSuites": crate::tls::suites(),
        "auth": [PAP, CHAP, EAP],
        "appLists": [ALLOWED, DISALLOWED],
        "advanced": crate::ui::advanced_keys()
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn implicit_and_explicit_defaults_migrate_to_one_profile() {
        let default_values = Profile::default().preferences().to_string();
        let implicit = Profile::from_preferences(b"{}").unwrap();
        let explicit = Profile::from_preferences(default_values.as_bytes()).unwrap();
        assert_eq!(implicit.preferences(), explicit.preferences());
    }

    #[test]
    fn imports_partial_profiles_without_transient_state() {
        let profile = Profile::parse(br#"{"stringSetting":{"HOME_HOSTNAME":"vpn.example","HOME_STATUS":"spoof"},"booleanSetting":{"ROOT_STATE":true,"HOME_CONNECTOR":true},"intSetting":{"RECONNECTION_LIFE":60}}"#).unwrap();
        let flat = profile.preferences();
        for key in [
            "ROOT_STATE",
            "HOME_CONNECTOR",
            "HOME_STATUS",
            "RECONNECTION_LIFE",
        ] {
            assert!(flat.get(key).is_none());
        }
        assert_eq!(flat["SSL_PORT"], "443");
        assert_eq!(flat["ROUTE_DO_ADD_DEFAULT_ROUTE"], true);
        assert_eq!(flat["SSL_DO_VERIFY"], true);
        assert_eq!(flat["ROUTE_DO_ENABLE_APP_BASED_RULE"], false);
        assert!(Profile::parse(br#"{"booleanSetting":{"ROOT_STATE":true}}"#).is_err());
    }

    #[test]
    fn profile_roundtrip_and_summary() {
        let flat = json!({"HOME_HOSTNAME":"vpn.example","SSL_PORT":"8443","HOME_PASSWORD":"sample",
            "SSL_CERT_DIR":"content://tree/ca","PPP_AUTH_PROTOCOLS":[EAP],"PROFILE.other":"ignored",
            "ROUTE_DO_ADD_DEFAULT_ROUTE":false});
        let cfg = Profile::from_preferences(flat.to_string().as_bytes()).unwrap();
        let exported = serde_json::to_vec(&cfg).unwrap();
        let parsed = Profile::parse(&exported).unwrap();
        assert!(!parsed.summary().contains("sample"));
        assert!(parsed.summary().contains("8443"));
        assert_eq!(parsed.int("SSL_PORT"), 8443);
        assert!(!parsed.auth(PAP) && parsed.auth(EAP));
        assert_eq!(parsed.preferences()["SSL_CERT_DIR"], "content://tree/ca");
        assert_eq!(parsed.preferences()["HOME_PASSWORD"], "sample");
        assert!(!parsed.flag("ROUTE_DO_ADD_DEFAULT_ROUTE"));
        assert!(!String::from_utf8(exported).unwrap().contains("ignored"));
    }
}
