//! The UI schema lives next to the profile codec. A field has one definition
//! for its editor, availability, localized label and allowed values.
use crate::{
    config::{Profile, CHAP, EAP, PAP},
    profile::{ALLOWED, DISALLOWED},
    tls,
};

#[derive(Clone, Copy, PartialEq)]
pub enum Kind {
    Text,
    Secret,
    Number,
    Lines,
    Toggle,
    Single,
    Multi,
    Folder,
    Apps,
}

#[derive(Clone, Copy)]
pub struct Field {
    pub key: &'static str,
    pub en: &'static str,
    pub ru: &'static str,
    pub kind: Kind,
    pub requires: &'static str,
}

impl Field {
    pub fn title(&self, ru: bool) -> &'static str {
        if ru {
            self.ru
        } else {
            self.en
        }
    }
    pub fn enabled(&self, p: &Profile) -> bool {
        self.requires.is_empty()
            || (p.flag(self.requires)
                && (self.key != "PPP_STATIC_IPv4_ADDRESS" || p.flag("PPP_IPv4_ENABLED")))
    }
    pub fn options(&self) -> Vec<String> {
        match self.key {
            "SSL_VERSION" => tls::VERSIONS.map(String::from).to_vec(),
            "SSL_SUITES" => tls::suites(),
            "PPP_AUTH_PROTOCOLS" => [PAP, CHAP, EAP].map(String::from).to_vec(),
            "ROUTE_APP_LIST_TYPE" => [ALLOWED, DISALLOWED].map(String::from).to_vec(),
            _ => vec![],
        }
    }
    pub fn hint(&self) -> &'static str {
        match self.key {
            "HOME_HOSTNAME" => "vpn.example.com",
            "PPP_STATIC_IPv4_ADDRESS" => "192.168.0.1",
            "DNS_CUSTOM_ADDRESS" => "10.0.0.1",
            "ROUTE_CUSTOM_ROUTES" => "192.168.1.0/24\n2001:db8::/32",
            _ => "",
        }
    }
}
macro_rules! field {
    ($key:literal, $kind:ident, $en:literal, $ru:literal $(,$dep:literal)?) => {
        Field {key:$key,kind:Kind::$kind,en:$en,ru:$ru,requires:concat!("" $(,$dep)?)}
    };
}
pub const HOME: &[Field] = &[
    field!("HOME_HOSTNAME", Text, "Hostname", "Сервер"),
    field!("HOME_USERNAME", Text, "Username", "Логин"),
    field!("HOME_PASSWORD", Secret, "Password", "Пароль"),
];
pub const APPS: &[Field] = &[
    field!("ROUTE_APP_LIST_TYPE", Single, "List type", "Режим списка"),
    field!(
        "ROUTE_DO_SHOW_BACKGROUND_APPS",
        Toggle,
        "Show background apps",
        "Показать фоновые приложения"
    ),
];

pub struct Section(pub &'static str, pub &'static str, pub &'static [Field]);
pub const BASIC: &[Section] = &[
    Section(
        "Connection",
        "Подключение",
        &[
            field!("SSL_PORT", Number, "Port", "Порт"),
            field!(
                "PPP_AUTH_PROTOCOLS",
                Multi,
                "Authentication",
                "Аутентификация"
            ),
            field!(
                "RECONNECTION_ENABLED",
                Toggle,
                "Reconnect automatically",
                "Переподключаться автоматически"
            ),
        ],
    ),
    Section(
        "DNS and routing",
        "DNS и маршрутизация",
        &[
            field!(
                "DNS_DO_REQUEST_ADDRESS",
                Toggle,
                "Request DNS from server",
                "Получать DNS от сервера"
            ),
            field!(
                "ROUTE_DO_ADD_DEFAULT_ROUTE",
                Toggle,
                "Add default route",
                "Весь трафик через VPN"
            ),
            field!(
                "ROUTE_DO_ROUTE_PRIVATE_ADDRESSES",
                Toggle,
                "Route private networks",
                "Частные сети через VPN"
            ),
            field!(
                "ROUTE_DO_ADD_CUSTOM_ROUTES",
                Toggle,
                "Use custom routes",
                "Свои маршруты"
            ),
            field!(
                "ROUTE_CUSTOM_ROUTES",
                Lines,
                "Edit routes",
                "Список маршрутов",
                "ROUTE_DO_ADD_CUSTOM_ROUTES"
            ),
            field!(
                "ROUTE_DO_ENABLE_APP_BASED_RULE",
                Toggle,
                "App-based rules",
                "Правила для приложений"
            ),
            field!(
                "ROUTE_SELECTED_APPS",
                Apps,
                "Select apps",
                "Выбрать приложения",
                "ROUTE_DO_ENABLE_APP_BASED_RULE"
            ),
        ],
    ),
];
pub const ADVANCED: &[Section] = &[
    Section(
        "TLS",
        "TLS",
        &[
            field!("SSL_VERSION", Single, "TLS version", "Версия TLS"),
            field!(
                "SSL_DO_VERIFY",
                Toggle,
                "Verify hostname",
                "Проверять имя сервера"
            ),
            field!(
                "SSL_DO_SPECIFY_CERT",
                Toggle,
                "Specify trusted certificates",
                "Свои доверенные сертификаты"
            ),
            field!(
                "SSL_CERT_DIR",
                Folder,
                "Certificates folder",
                "Папка сертификатов",
                "SSL_DO_SPECIFY_CERT"
            ),
            field!(
                "SSL_DO_SELECT_SUITES",
                Toggle,
                "Use selected cipher suites only",
                "Только выбранные шифры"
            ),
            field!(
                "SSL_SUITES",
                Multi,
                "Cipher suites",
                "Наборы шифров",
                "SSL_DO_SELECT_SUITES"
            ),
            field!(
                "SSL_DO_USE_CUSTOM_SNI",
                Toggle,
                "Custom SNI",
                "Своё имя SNI"
            ),
            field!(
                "SSL_CUSTOM_SNI",
                Text,
                "SNI hostname",
                "Имя для SNI",
                "SSL_DO_USE_CUSTOM_SNI"
            ),
        ],
    ),
    Section(
        "HTTP proxy",
        "HTTP-прокси",
        &[
            field!(
                "PROXY_DO_USE_PROXY",
                Toggle,
                "Use HTTP proxy",
                "Использовать прокси"
            ),
            field!(
                "PROXY_HOSTNAME",
                Text,
                "Proxy hostname",
                "Сервер прокси",
                "PROXY_DO_USE_PROXY"
            ),
            field!(
                "PROXY_PORT",
                Number,
                "Proxy port",
                "Порт прокси",
                "PROXY_DO_USE_PROXY"
            ),
            field!(
                "PROXY_USERNAME",
                Text,
                "Proxy username (optional)",
                "Логин прокси (необязательно)",
                "PROXY_DO_USE_PROXY"
            ),
            field!(
                "PROXY_PASSWORD",
                Secret,
                "Proxy password (optional)",
                "Пароль прокси (необязательно)",
                "PROXY_DO_USE_PROXY"
            ),
        ],
    ),
    Section(
        "PPP",
        "PPP",
        &[
            field!("PPP_MRU", Number, "MRU", "MRU"),
            field!("PPP_MTU", Number, "MTU", "MTU"),
            field!(
                "PPP_AUTH_TIMEOUT",
                Number,
                "Authentication timeout (s)",
                "Тайм-аут аутентификации (с)"
            ),
            field!("PPP_IPv4_ENABLED", Toggle, "Enable IPv4", "Включить IPv4"),
            field!(
                "PPP_DO_REQUEST_STATIC_IPv4_ADDRESS",
                Toggle,
                "Request static IPv4",
                "Запрашивать статический IPv4",
                "PPP_IPv4_ENABLED"
            ),
            field!(
                "PPP_STATIC_IPv4_ADDRESS",
                Text,
                "Static IPv4 address",
                "Статический IPv4",
                "PPP_DO_REQUEST_STATIC_IPv4_ADDRESS"
            ),
            field!("PPP_IPv6_ENABLED", Toggle, "Enable IPv6", "Включить IPv6"),
        ],
    ),
    Section(
        "DNS",
        "DNS",
        &[
            field!(
                "DNS_DO_USE_CUSTOM_SERVER",
                Toggle,
                "Use custom DNS",
                "Свой DNS-сервер"
            ),
            field!(
                "DNS_CUSTOM_ADDRESS",
                Text,
                "DNS server address",
                "Адрес DNS-сервера",
                "DNS_DO_USE_CUSTOM_SERVER"
            ),
        ],
    ),
    Section(
        "Reconnection",
        "Переподключение",
        &[
            field!(
                "RECONNECTION_COUNT",
                Number,
                "Retry count",
                "Число попыток",
                "RECONNECTION_ENABLED"
            ),
            field!(
                "RECONNECTION_INTERVAL",
                Number,
                "Retry interval (s)",
                "Интервал (с)",
                "RECONNECTION_ENABLED"
            ),
        ],
    ),
    Section(
        "Log",
        "Журнал",
        &[
            field!("LOG_DO_SAVE_LOG", Toggle, "Save log", "Записывать журнал"),
            field!(
                "LOG_DIR",
                Folder,
                "Log folder",
                "Папка журнала",
                "LOG_DO_SAVE_LOG"
            ),
        ],
    ),
];

pub fn all() -> impl Iterator<Item = &'static Field> {
    HOME.iter()
        .chain(APPS)
        .chain(BASIC.iter().chain(ADVANCED).flat_map(|section| section.2))
}
