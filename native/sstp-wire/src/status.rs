#[cfg(not(target_os = "android"))]
use crate::Result;
use serde::Deserialize;
use std::net::IpAddr;

// The lookup is untrusted text. Never render an error page, hostname or
// private tunnel address as the VPN's public exit address.
pub fn public_ip(response: &[u8]) -> Option<String> {
    let ip = std::str::from_utf8(response)
        .ok()?
        .trim()
        .parse::<IpAddr>()
        .ok()?
        .to_canonical();
    let valid = match ip {
        IpAddr::V4(v4) => {
            let [a, b, ..] = v4.octets();
            a != 0
                && a < 224
                && !v4.is_loopback()
                && !v4.is_link_local()
                && !v4.is_private()
                && !v4.is_documentation()
                && !(a == 100 && (64..128).contains(&b))
                && !(a == 198 && (18..=19).contains(&b))
        }
        IpAddr::V6(v6) => {
            let [a, b, ..] = v6.segments();
            (0x2000..0x4000).contains(&a) && (a, b) != (0x2001, 0xdb8)
        }
    };
    valid.then(|| ip.to_string())
}

#[derive(Deserialize, serde::Serialize)]
pub struct Link {
    #[serde(default)]
    pub ru: bool,
    pub protocol: String,
    pub suite: String,
    pub addresses: Vec<String>,
    pub dns: Vec<String>,
    pub routes: Vec<String>,
    pub allow: Option<bool>,
    pub apps: Vec<String>,
}

#[cfg(not(target_os = "android"))]
pub fn summary(data: &[u8]) -> Result<String> {
    let link: Link = serde_json::from_slice(data).map_err(|_| "VPN: Invalid link properties")?;
    Ok(format(link))
}

pub fn format(link: Link) -> String {
    let tr = |en, ru| if link.ru { ru } else { en };
    let list = |items: &[String]| {
        if items.is_empty() {
            tr("Not specified", "Не задано").to_owned()
        } else {
            items.join(", ")
        }
    };
    let mut lines = vec![
        format!(
            "{}  {}",
            tr("IP address", "IP-адрес"),
            list(&link.addresses)
        ),
        format!("DNS  {}", list(&link.dns)),
        format!("{}  {}", tr("Protocol", "Протокол"), link.protocol),
        format!("{}  {}", tr("Cipher suite", "Шифр"), link.suite),
    ];
    if !link.routes.is_empty() {
        lines.push(tr("\nRoutes", "\nМаршруты").to_owned());
        lines.extend(link.routes);
    }
    if let Some(allow) = link.allow {
        lines.push(
            if allow {
                tr("\nAllowed apps", "\nРазрешённые приложения")
            } else {
                tr("\nDisallowed apps", "\nИсключённые приложения")
            }
            .to_owned(),
        );
        lines.extend(link.apps);
    }
    lines.join("\n")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_accepts_a_single_public_ip_literal() {
        assert_eq!(public_ip(b"8.8.8.8\n").as_deref(), Some("8.8.8.8"));
        assert_eq!(
            public_ip(b"2606:4700:4700::1111").as_deref(),
            Some("2606:4700:4700::1111")
        );
        for data in [
            "",
            "8.8.8.8\nother",
            "<html>",
            "localhost",
            "10.1.1.1",
            "100.64.0.1",
            "127.0.0.1",
            "fe80::1",
            "::1",
            "::ffff:192.168.1.1",
        ] {
            assert_eq!(public_ip(data.as_bytes()), None, "{data}");
        }
    }
    #[test]
    fn summary_uses_live_link_and_active_app_policy() {
        let result = summary(br#"{"protocol":"TLSv1.3","suite":"A","addresses":["172.16.0.2"],"dns":[],"routes":["0.0.0.0/0"],"allow":false,"apps":["Example"]}"#).unwrap();
        assert!(result.contains("Not specified"));
        assert!(result.contains("0.0.0.0/0\n\nDisallowed apps\nExample"));
    }

    #[test]
    fn localizes_connected_summary_and_keeps_all_addresses() {
        let result = summary(br#"{"ru":true,"protocol":"TLSv1.3","suite":"AES","addresses":["10.0.0.2","fd00::1"],"dns":["10.0.0.1"],"routes":["0.0.0.0/0","::/0"],"allow":true,"apps":["Browser"]}"#).unwrap();
        assert!(result.contains("IP-адрес  10.0.0.2, fd00::1"));
        assert!(result.contains("DNS  10.0.0.1"));
        assert!(result.contains("Протокол  TLSv1.3\nШифр  AES"));
        assert!(result.contains("Маршруты\n0.0.0.0/0\n::/0"));
        assert!(result.contains("Разрешённые приложения\nBrowser"));
    }
}
