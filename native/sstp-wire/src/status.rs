use crate::Result;
use serde::Deserialize;

#[derive(Deserialize)]
struct Link {
    #[serde(default)]
    ru: bool,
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
    Ok(lines.join("\n"))
}

#[cfg(test)]
mod tests {
    use super::*;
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
