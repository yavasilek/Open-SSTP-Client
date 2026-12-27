use crate::Result;
use serde::Deserialize;

#[derive(Deserialize)]
struct Link {
    protocol: String,
    suite: String,
    addresses: Vec<String>,
    dns: Vec<String>,
    routes: Vec<String>,
    allow: Option<bool>,
    apps: Vec<String>,
}

pub fn summary(data: &[u8]) -> Result<String> {
    let link: Link = serde_json::from_slice(data).map_err(|_| "VPN: Invalid link properties")?;
    let mut lines = vec![
        "[SSL/TLS Parameters]".to_owned(),
        format!("PROTOCOL: {}", link.protocol),
        format!("SUITE: {}", link.suite),
    ];
    lines.push("\n[Assigned IP Address]".to_owned());
    lines.extend(link.addresses);
    lines.push("\n[DNS Server Address]".to_owned());
    if link.dns.is_empty() {
        lines.push("Not specified".to_owned());
    }
    lines.extend(link.dns);
    lines.push("\n[Routing]".to_owned());
    lines.extend(link.routes);
    if let Some(allow) = link.allow {
        lines.push(
            if allow {
                "\n[Allowed Apps]"
            } else {
                "\n[Disallowed Apps]"
            }
            .to_owned(),
        );
        lines.extend(link.apps);
    }
    Ok(lines.join("\n"))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn summary_uses_live_link_and_active_app_policy() {
        let result = summary(br#"{"protocol":"TLSv1.3","suite":"A","addresses":["172.16.0.2"],"dns":[],"routes":["0.0.0.0/0"],"allow":false,"apps":["Example"]}"#).unwrap();
        assert!(result.contains("Not specified"));
        assert!(result.contains("0.0.0.0/0\n\n[Disallowed Apps]\nExample"));
    }
}
