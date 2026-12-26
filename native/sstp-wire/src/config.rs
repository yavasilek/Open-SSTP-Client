use crate::Result;
use serde::{Deserialize, Serialize};
use std::{
    collections::BTreeMap,
    net::{IpAddr, Ipv4Addr},
};
use zeroize::Zeroize;

// These are the same five maps used in exported profiles since the Kotlin client.
#[derive(Default, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Profile {
    #[serde(default)]
    pub boolean_setting: BTreeMap<String, bool>,
    #[serde(default)]
    pub int_setting: BTreeMap<String, i32>,
    #[serde(default)]
    pub string_setting: BTreeMap<String, String>,
    #[serde(default)]
    pub set_setting: BTreeMap<String, Vec<String>>,
    #[serde(default)]
    pub uri_setting: BTreeMap<String, String>,
}

impl Drop for Profile {
    fn drop(&mut self) {
        for name in ["HOME_PASSWORD", "PROXY_PASSWORD"] {
            if let Some(s) = self.string_setting.get_mut(name) {
                s.zeroize();
            }
        }
    }
}

pub const PAP: &str = "PAP";
pub const CHAP: &str = "MSCHAPv2";
pub const EAP: &str = "EAP-MSCHAPv2";

impl Profile {
    pub fn parse(data: &[u8]) -> Result<Self> {
        let data = data.strip_prefix(b"\xef\xbb\xbf").unwrap_or(data);
        let profile: Self = serde_json::from_slice(data).map_err(|_| "PROFILE: Invalid JSON")?;
        if profile.string_setting.is_empty()
            && profile.int_setting.is_empty()
            && profile.boolean_setting.is_empty()
            && profile.uri_setting.is_empty()
            && profile.set_setting.is_empty()
        {
            return Err("PROFILE: Empty profile");
        }
        Ok(profile)
    }

    pub fn string(&self, key: &str) -> &str {
        self.string_setting
            .get(key)
            .map(String::as_str)
            .unwrap_or_default()
    }

    pub fn flag(&self, key: &str) -> bool {
        self.boolean_setting.get(key).copied().unwrap_or(matches!(
            key,
            "SSL_DO_VERIFY"
                | "PPP_IPv4_ENABLED"
                | "DNS_DO_REQUEST_ADDRESS"
                | "ROUTE_DO_ADD_DEFAULT_ROUTE"
        ))
    }

    pub fn int(&self, key: &str) -> i32 {
        self.int_setting.get(key).copied().unwrap_or(match key {
            "SSL_PORT" => 443,
            "PROXY_PORT" => 8080,
            "PPP_MRU" | "PPP_MTU" => 1500,
            "PPP_AUTH_TIMEOUT" | "RECONNECTION_COUNT" => 3,
            "RECONNECTION_INTERVAL" => 10,
            _ => 0,
        })
    }

    pub fn auth(&self, name: &str) -> bool {
        self.set_setting
            .get("PPP_AUTH_PROTOCOLS")
            .map_or(name == PAP || name == CHAP, |s| s.iter().any(|v| v == name))
    }

    pub fn host(&self) -> &str {
        self.string("HOME_HOSTNAME").trim()
    }

    pub fn static_ip(&self) -> Result<Option<Ipv4Addr>> {
        if self.flag("PPP_IPv4_ENABLED") && self.flag("PPP_DO_REQUEST_STATIC_IPv4_ADDRESS") {
            return self
                .string("PPP_STATIC_IPv4_ADDRESS")
                .trim()
                .parse()
                .map(Some)
                .map_err(|_| "IPCP: Invalid static IPv4 address");
        }
        Ok(None)
    }

    pub fn validate(&self) -> Result<()> {
        fn check_host(host: &str) -> bool {
            !host.is_empty()
                && host.len() <= 255
                && !host
                    .chars()
                    .any(|c| c.is_control() || c.is_whitespace() || "/?#@".contains(c))
        }
        if !check_host(self.host()) {
            return Err("SSL: Enter a server hostname without a URL scheme");
        }
        if !(1..=65535).contains(&self.int("SSL_PORT")) {
            return Err("SSL: Invalid port");
        }
        if self.flag("PROXY_DO_USE_PROXY")
            && (!check_host(self.string("PROXY_HOSTNAME").trim())
                || !(1..=65535).contains(&self.int("PROXY_PORT")))
        {
            return Err("PROXY: Invalid host or port");
        }
        if self.flag("SSL_DO_USE_CUSTOM_SNI") && !check_host(self.string("SSL_CUSTOM_SNI")) {
            return Err("SSL: Invalid SNI hostname");
        }
        if self.flag("SSL_DO_SPECIFY_CERT")
            && self
                .uri_setting
                .get("SSL_CERT_DIR")
                .is_none_or(String::is_empty)
        {
            return Err("CERT: Select a trusted certificates folder in Advanced settings.");
        }
        if self.flag("SSL_DO_SELECT_SUITES")
            && self.set_setting.get("SSL_SUITES").is_none_or(Vec::is_empty)
        {
            return Err("SSL: Select at least one cipher suite");
        }
        if !self.flag("PPP_IPv4_ENABLED") && !self.flag("PPP_IPv6_ENABLED") {
            return Err("PPP: Enable IPv4 or IPv6");
        }
        for k in ["PPP_MRU", "PPP_MTU"] {
            if !(68..=2000).contains(&self.int(k)) {
                return Err("PPP: MTU and MRU must be between 68 and 2000");
            }
        }
        if ![PAP, CHAP, EAP].iter().any(|name| self.auth(name)) {
            return Err("PPP: Select an authentication protocol");
        }
        if self.int("PPP_AUTH_TIMEOUT") < 1 {
            return Err("PPP: Invalid authentication timeout");
        }
        if self.flag("RECONNECTION_ENABLED")
            && (self.int("RECONNECTION_COUNT") < 1 || self.int("RECONNECTION_INTERVAL") < 1)
        {
            return Err("VPN: Invalid reconnection count or interval");
        }
        self.static_ip()?;
        self.routes()?;
        self.custom_dns()?;
        Ok(())
    }

    fn custom_dns(&self) -> Result<Option<IpAddr>> {
        if !self.flag("DNS_DO_USE_CUSTOM_SERVER") {
            return Ok(None);
        }
        self.string("DNS_CUSTOM_ADDRESS")
            .trim()
            .parse()
            .map(Some)
            .map_err(|_| "DNS: Invalid address")
    }

    fn routes(&self) -> Result<Vec<(String, u8)>> {
        let mut routes = Vec::new();
        for (family, default, private) in [
            (
                "PPP_IPv4_ENABLED",
                "0.0.0.0",
                &[("10.0.0.0", 8), ("172.16.0.0", 12), ("192.168.0.0", 16)][..],
            ),
            ("PPP_IPv6_ENABLED", "::", &[("fc00::", 7)][..]),
        ] {
            if !self.flag(family) {
                continue;
            }
            if self.flag("ROUTE_DO_ADD_DEFAULT_ROUTE") {
                routes.push((default.to_owned(), 0));
            }
            if self.flag("ROUTE_DO_ROUTE_PRIVATE_ADDRESSES") {
                routes.extend(private.iter().map(|(ip, len)| (ip.to_string(), *len)));
            }
        }
        if self.flag("ROUTE_DO_ADD_CUSTOM_ROUTES") {
            const INVALID: &str = "ROUTE: Invalid network or prefix length";
            for line in self
                .string("ROUTE_CUSTOM_ROUTES")
                .lines()
                .map(str::trim)
                .filter(|s| !s.is_empty())
            {
                let (ip, prefix) = line.split_once('/').ok_or(INVALID)?;
                let ip: IpAddr = ip.parse().map_err(|_| INVALID)?;
                let prefix: u8 = prefix.parse().map_err(|_| INVALID)?;
                let (bits, value) = match ip {
                    IpAddr::V4(v) => (32, u128::from(u32::from(v))),
                    IpAddr::V6(v) => (128, u128::from(v)),
                };
                if prefix > bits || value.trailing_zeros() < u32::from(bits - prefix) {
                    return Err(INVALID);
                }
                routes.push((ip.to_string(), prefix));
            }
        }
        Ok(routes)
    }

    pub fn network(&self, ip: [u8; 4], dns: [u8; 4], id: [u8; 8]) -> Result<Network> {
        let mut plan = Network {
            mtu: self.int("PPP_MTU") as u16,
            routes: self.routes()?,
            addresses: vec![],
            dns: vec![],
            apps: None,
        };
        if self.flag("PPP_IPv4_ENABLED") {
            if ip == [0; 4] {
                return Err("IPv4: ERR_INVALID_ADDRESS");
            }
            plan.addresses.push((Ipv4Addr::from(ip).to_string(), 32));
        }
        if self.flag("PPP_IPv6_ENABLED") {
            if id == [0; 8] {
                return Err("IPv6: ERR_INVALID_ADDRESS");
            }
            let addr = (0xfe80u128 << 112) | u128::from(u64::from_be_bytes(id));
            plan.addresses
                .push((std::net::Ipv6Addr::from(addr).to_string(), 64));
        }
        if let Some(custom) = self.custom_dns()? {
            plan.dns.push(custom.to_string());
        }
        if self.flag("PPP_IPv4_ENABLED") && dns != [0; 4] {
            let server = Ipv4Addr::from(dns).to_string();
            if !plan.dns.contains(&server) {
                plan.dns.push(server);
            }
        }
        if self.flag("ROUTE_DO_ENABLE_APP_BASED_RULE") {
            plan.apps = Some(AppRules {
                allow: self.string("ROUTE_APP_LIST_TYPE") != "Disallowed Apps",
                packages: self
                    .set_setting
                    .get("ROUTE_SELECTED_APPS")
                    .cloned()
                    .unwrap_or_default(),
            });
        }
        Ok(plan)
    }
}

#[derive(Serialize)]
pub struct Network {
    pub mtu: u16,
    pub addresses: Vec<(String, u8)>,
    pub dns: Vec<String>,
    pub routes: Vec<(String, u8)>,
    pub apps: Option<AppRules>,
}

#[derive(Serialize)]
pub struct AppRules {
    pub allow: bool,
    pub packages: Vec<String>,
}
