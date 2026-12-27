use super::fields::{self, Field, Kind};
use crate::{config::Profile, profile::DISALLOWED};
use serde::Deserialize;
use serde_json::{json, Value};
use std::collections::BTreeSet;

const PAGE_SIZE: usize = 28;
pub const SAVED: &str = "PROFILE.";
pub const ADVANCED: &str = "show_advanced_settings";
const SELECTED: &str = "ROUTE_SELECTED_APPS";

#[derive(Deserialize, Default)]
#[serde(default)]
pub struct State {
    pub route: String,
    pub ru: bool,
    pub dark: bool,
    pub density: f32,
    pub version: String,
    pub sdk: i32,
    pub active: bool,
    pub established: bool,
    pub status: String,
    pub advanced: bool,
    pub profiles: Vec<String>,
    pub apps: Option<Vec<(String, String)>>,
    pub icons: Vec<i32>,
    pub prefs: Value,
    #[serde(skip)]
    pub profile: Profile,
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Control {
    Open,
    Switch(bool),
    Check(bool),
    Note,
    Warning,
}
pub struct Row {
    pub action: String,
    pub title: String,
    pub detail: String,
    pub control: Control,
    pub enabled: bool,
}
impl Row {
    fn new(action: &str, title: &str, detail: &str, control: Control) -> Self {
        Self {
            action: action.into(),
            title: title.into(),
            detail: detail.into(),
            control,
            enabled: true,
        }
    }
    fn link(action: &str, title: &str) -> Self {
        Self::new(action, title, "", Control::Open)
    }
}
pub struct Card(pub &'static str, pub Vec<Row>);

pub struct Dialog {
    pub title: String,
    pub message: String,
    pub action: String,
    pub ok: &'static str,
    pub alternate: Option<(&'static str, String)>,
    pub editor: Option<(Kind, String, &'static str)>,
    pub choices: Vec<String>,
    pub checked: Vec<bool>,
    pub multi: bool,
}

pub enum Effect {
    Draw(String),
    Store(Value),
    Prompt(Dialog),
    Command(&'static str, String),
    Menu,
    Message(String),
    None,
}

fn stored(key: &str, value: impl serde::Serialize) -> Effect {
    Effect::Store(json!({(key):value}))
}

impl State {
    pub fn init(&mut self) -> crate::Result<()> {
        let flat = zeroize::Zeroizing::new(
            serde_json::to_vec(&self.prefs).map_err(|_| "Invalid preferences")?,
        );
        self.prefs = Value::Null;
        self.profile = Profile::from_preferences(&flat)?;
        self.profiles.sort_by_cached_key(|name| name.to_lowercase());
        if let Some(apps) = self.apps.as_mut() {
            apps.sort_by_cached_key(|(_, label)| label.to_lowercase());
        }
        Ok(())
    }

    pub fn tr(&self, en: &'static str, ru: &'static str) -> &'static str {
        if self.ru {
            ru
        } else {
            en
        }
    }
    pub fn tabs(&self) -> [(&'static str, &'static str); 3] {
        [
            ("home", self.tr("Home", "Главная")),
            ("settings", self.tr("Settings", "Настройки")),
            ("profiles", self.tr("Profiles", "Профили")),
        ]
    }
    pub fn menu(&self) -> Vec<(&'static str, &'static str)> {
        let mut items = vec![
            ("save", self.tr("Save profile", "Сохранить профиль")),
            ("profiles", self.tr("Load profile", "Загрузить профиль")),
            ("import", self.tr("Import profile", "Импорт профиля")),
            ("export", self.tr("Export profile", "Экспорт профиля")),
            ("reset", self.tr("Restore defaults", "Сбросить настройки")),
        ];
        if self.sdk >= 24 {
            items.insert(0, ("tile", self.tr("Add VPN tile", "Добавить плитку VPN")));
        }
        items
    }

    pub fn connected(&self) -> bool {
        self.active && self.established
    }
    pub fn headline(&self) -> &'static str {
        if self.connected() {
            self.tr("Connected", "Подключено")
        } else if self.active {
            self.tr("Connecting…", "Подключение…")
        } else {
            self.tr("Disconnected", "Отключено")
        }
    }

    fn list_summary(&self) -> &'static str {
        if self.profile.string("ROUTE_APP_LIST_TYPE") == DISALLOWED {
            self.tr("Disallowed apps", "Исключённые приложения")
        } else {
            self.tr("Allowed apps", "Разрешённые приложения")
        }
    }

    fn rows(&self, items: &[Field]) -> Vec<Row> {
        let p = &self.profile;
        items
            .iter()
            .map(|f| {
                let k = f.key;
                let mut row = Row::link(k, f.title(self.ru));
                let empty = self.tr("Not set", "Не задано");
                row.detail = match f.kind {
                    Kind::Toggle => {
                        row.control = Control::Switch(p.flag(k));
                        String::new()
                    }
                    Kind::Secret => {
                        if p.string(k).is_empty() {
                            empty.into()
                        } else {
                            "••••••••".into()
                        }
                    }
                    Kind::Number => p.int(k).to_string(),
                    Kind::Folder => p
                        .uri_setting
                        .get(k)
                        .filter(|v| !v.is_empty())
                        .map(|v| v.rsplit('/').next().unwrap_or(v).replace("%3A", ":"))
                        .unwrap_or_else(|| empty.into()),
                    Kind::Lines => {
                        if p.string(k).is_empty() {
                            empty.into()
                        } else {
                            p.string(k).lines().collect::<Vec<_>>().join(", ")
                        }
                    }
                    Kind::Apps => format!("{} · {}", self.list_summary(), p.set_setting[k].len()),
                    Kind::Single if k == "ROUTE_APP_LIST_TYPE" => self.list_summary().into(),
                    Kind::Multi if k == "SSL_SUITES" => format!(
                        "{} {}",
                        self.tr("Selected", "Выбрано"),
                        p.set_setting[k].len()
                    ),
                    Kind::Multi => p.set_setting[k].join(", "),
                    _ => {
                        if p.string(k).is_empty() {
                            empty.into()
                        } else {
                            p.string(k).into()
                        }
                    }
                };
                row.enabled = f.enabled(p);
                row
            })
            .collect()
    }

    pub fn cards(&self, route: &str) -> Vec<Card> {
        if route.starts_with("apps:") {
            return self.app_cards(route);
        }
        let tr = |en, ru| self.tr(en, ru);
        match route {
            "settings" => {
                let mut cards = Vec::new();
                let sections = |items: &[fields::Section]| {
                    items
                        .iter()
                        .map(|s| Card(tr(s.0, s.1), self.rows(s.2)))
                        .collect::<Vec<_>>()
                };
                cards.extend(sections(fields::BASIC));
                cards.push(Card(
                    "",
                    vec![Row::new(
                        ADVANCED,
                        tr("Advanced settings", "Расширенные настройки"),
                        "TLS, SNI, HTTP, PPP, DNS",
                        Control::Switch(self.advanced),
                    )],
                ));
                if self.advanced {
                    cards.extend(sections(fields::ADVANCED));
                }
                cards.push(Card(
                    "",
                    vec![Row::new(
                        "project",
                        tr("Project on GitHub", "Проект на GitHub"),
                        &self.version,
                        Control::Open,
                    )],
                ));
                cards
            }
            "profiles" => {
                let mut cards = vec![Card(
                    tr("Current configuration", "Текущие настройки"),
                    vec![
                        Row::link("save", tr("Save profile", "Сохранить профиль")),
                        Row::link("import", tr("Import from file", "Импорт из файла")),
                        Row::link("export", tr("Export to file", "Экспорт в файл")),
                    ],
                )];
                let mut profiles: Vec<Row> = self
                    .profiles
                    .iter()
                    .map(|n| Row::link(&format!("profile:{n}"), n))
                    .collect();
                if profiles.is_empty() {
                    profiles.push(Row::new(
                        "",
                        tr("No saved profiles", "Нет сохранённых профилей"),
                        "",
                        Control::Note,
                    ));
                }
                cards.push(Card(tr("Saved profiles", "Сохранённые профили"), profiles));
                cards.push(Card(
                    "",
                    vec![Row::new(
                        "reset",
                        tr("Restore defaults", "Сбросить настройки"),
                        "",
                        Control::Warning,
                    )],
                ));
                cards
            }
            _ => {
                let mut cards = Vec::new();
                if !self.status.is_empty() && !self.connected() {
                    cards.push(Card(
                        tr("Connection status", "Состояние подключения"),
                        vec![Row::new("", &self.status, "", Control::Warning)],
                    ));
                }
                cards.push(Card(
                    tr("VPN server", "VPN-сервер"),
                    self.rows(fields::HOME),
                ));
                if self.connected() && !self.status.is_empty() {
                    cards.push(Card(
                        tr("Connection details", "Параметры подключения"),
                        vec![Row::new("", &self.status, "", Control::Note)],
                    ));
                }
                let mut quick = vec![Row::link("import", tr("Import profile", "Импорт профиля"))];
                if self.sdk >= 24 {
                    quick.push(Row::link("tile", tr("Add VPN tile", "Добавить плитку VPN")));
                }
                cards.push(Card(tr("Quick actions", "Быстрые действия"), quick));
                cards
            }
        }
    }

    fn app_page<'a>(&self, route: &'a str) -> (usize, &'a str) {
        let mut parts = route.splitn(3, ':').skip(1);
        (
            parts.next().and_then(|v| v.parse().ok()).unwrap_or(0),
            parts.next().unwrap_or(""),
        )
    }

    fn matches(&self, query: &str) -> Vec<&(String, String)> {
        let q = query.to_lowercase();
        self.apps
            .iter()
            .flatten()
            .filter(|(id, label)| {
                q.is_empty() || id.to_lowercase().contains(&q) || label.to_lowercase().contains(&q)
            })
            .collect()
    }

    fn app_cards(&self, route: &str) -> Vec<Card> {
        let (offset, query) = self.app_page(route);
        let tr = |en, ru| self.tr(en, ru);
        let mut options = self.rows(fields::APPS);
        options.push(Row::new(
            "search",
            tr("Search apps", "Поиск приложений"),
            query,
            Control::Open,
        ));
        let mut cards = vec![Card(
            tr("Application rules", "Правила для приложений"),
            options,
        )];
        if self.apps.is_none() {
            cards.push(Card(
                "",
                vec![Row::new(
                    "",
                    tr("Loading apps…", "Загрузка приложений…"),
                    "",
                    Control::Note,
                )],
            ));
            return cards;
        }
        let apps = self.matches(query);
        let selected = &self.profile.set_setting[SELECTED];
        if !apps.is_empty() {
            cards.push(Card(
                "",
                vec![
                    Row::link(
                        "choose_all",
                        tr("Select all matches", "Выбрать все найденные"),
                    ),
                    Row::link(
                        "clear_all",
                        tr("Clear matching apps", "Снять выделение с найденных"),
                    ),
                ],
            ));
        }
        let mut rows = vec![];
        if offset > 0 {
            rows.push(Row::link(
                &format!("apps:{}:{query}", offset.saturating_sub(PAGE_SIZE)),
                tr("Previous page", "Предыдущая страница"),
            ));
        }
        for (id, label) in apps.iter().skip(offset).take(PAGE_SIZE).copied() {
            rows.push(Row::new(
                &format!("app:{id}"),
                label,
                id,
                Control::Check(selected.contains(id)),
            ));
        }
        if offset.saturating_add(PAGE_SIZE) < apps.len() {
            rows.push(Row::link(
                &format!("apps:{}:{query}", offset + PAGE_SIZE),
                tr("Next page", "Следующая страница"),
            ));
        }
        if rows.is_empty() {
            rows.push(Row::new(
                "",
                tr("No apps found", "Приложения не найдены"),
                "",
                Control::Note,
            ));
        }
        cards.push(Card(self.list_summary(), rows));
        cards
    }

    fn dialog(&self, title: &str, action: &str) -> Dialog {
        Dialog {
            title: title.into(),
            message: String::new(),
            action: action.into(),
            ok: self.tr("Save", "Сохранить"),
            alternate: None,
            editor: None,
            choices: vec![],
            checked: vec![],
            multi: false,
        }
    }

    fn edit(&self, f: &Field) -> Effect {
        let p = &self.profile;
        let k = f.key;
        if !f.enabled(p) {
            return Effect::None;
        }
        let mut d = self.dialog(f.title(self.ru), &format!("apply:{k}"));
        match f.kind {
            Kind::Toggle => return stored(k, !p.flag(k)),
            Kind::Apps => return Effect::Draw("apps:0:".into()),
            Kind::Folder => return Effect::Command("folder", k.into()),
            Kind::Single | Kind::Multi => {
                d.multi = f.kind == Kind::Multi;
                d.choices = f.options();
                d.checked = d
                    .choices
                    .iter()
                    .map(|v| {
                        if d.multi {
                            p.set_setting[k].contains(v)
                        } else {
                            v == p.string(k)
                        }
                    })
                    .collect();
                if self.ru && k == "ROUTE_APP_LIST_TYPE" {
                    d.choices = vec![
                        "Разрешённые приложения".into(),
                        "Исключённые приложения".into(),
                    ];
                }
            }
            kind => {
                let value = if kind == Kind::Number {
                    p.int(k).to_string()
                } else {
                    p.string(k).to_owned()
                };
                d.editor = Some((kind, value, f.hint()));
                if kind == Kind::Lines {
                    d.message = self
                        .tr(
                            "One network per line in CIDR notation.",
                            "По одной сети в формате CIDR на строку.",
                        )
                        .into();
                }
                if k == "DNS_CUSTOM_ADDRESS" {
                    d.message = self
                        .tr(
                            "DNS requests to this address go through the VPN.",
                            "Запросы к этому DNS-серверу пойдут через VPN.",
                        )
                        .into();
                }
            }
        }
        Effect::Prompt(d)
    }

    fn apply(&self, f: &Field, value: &str) -> Effect {
        if !f.enabled(&self.profile) {
            return Effect::None;
        }
        match f.kind {
            Kind::Single | Kind::Multi => {
                let ids: Vec<usize> = serde_json::from_str(value).unwrap_or_default();
                let options = f.options();
                let selected: Vec<_> = ids.iter().filter_map(|i| options.get(*i)).collect();
                if selected.is_empty() {
                    return Effect::Message(
                        self.tr(
                            "Select at least one option",
                            "Выберите хотя бы один вариант",
                        )
                        .into(),
                    );
                }
                if f.kind == Kind::Single {
                    stored(f.key, selected[0])
                } else {
                    stored(f.key, selected)
                }
            }
            Kind::Number => {
                let Ok(n) = value.trim().parse::<i32>() else {
                    return Effect::Message(self.tr("Enter a number", "Введите число").into());
                };
                let (min, max) = match f.key {
                    "SSL_PORT" | "PROXY_PORT" => (1, 65535),
                    "PPP_MRU" | "PPP_MTU" => (68, 2000),
                    _ => (1, i32::MAX),
                };
                if !(min..=max).contains(&n) {
                    return Effect::Message(format!(
                        "{} {min}–{max}",
                        self.tr("Allowed range", "Допустимо")
                    ));
                }
                stored(f.key, n.to_string())
            }
            Kind::Text | Kind::Lines | Kind::Secret => stored(f.key, value),
            _ => Effect::None,
        }
    }

    pub fn event(&self, action: &str, value: &str, saved: Option<&Profile>) -> Effect {
        let tr = |en, ru| self.tr(en, ru);
        let p = &self.profile;
        if let Some(f) = fields::all().find(|f| f.key == action) {
            return self.edit(f);
        }
        let (op, key) = action.split_once(':').unwrap_or((action, ""));
        match op {
            "render" => Effect::Draw(self.route.clone()),
            "home" | "profiles" | "settings" | "apps" => Effect::Draw(action.into()),
            "back" if self.route.starts_with("apps:") => Effect::Draw("settings".into()),
            "back" if self.route != "home" => Effect::Draw("home".into()),
            "back" => Effect::Command("finish", String::new()),
            "menu" => Effect::Menu,
            "item" => key
                .parse::<usize>()
                .ok()
                .and_then(|i| self.menu().get(i).copied())
                .map(|(a, _)| self.event(a, "", None))
                .unwrap_or(Effect::None),
            "power" if self.active => Effect::Command("disconnect", String::new()),
            "power" => match p.validate() {
                Ok(()) => Effect::Command("connect", String::new()),
                Err(e) => stored("HOME_STATUS", e),
            },
            "denied" => stored(
                "HOME_STATUS",
                tr("VPN permission denied", "Доступ к VPN не предоставлен"),
            ),
            ADVANCED => stored(ADVANCED, !self.advanced),
            "apply" => fields::all()
                .find(|f| f.key == key)
                .map(|f| self.apply(f, value))
                .unwrap_or(Effect::None),
            "tile" => Effect::Command("tile", String::new()),
            "project" => Effect::Command(
                "url",
                "https://github.com/yavasilek/Open-SSTP-Client/tree/rust-android".into(),
            ),
            "import" => Effect::Command("import", String::new()),
            "export" => {
                let mut d = self.dialog(tr("Export profile", "Экспорт профиля"), "export_file");
                d.message=tr("The JSON file includes the password in plain text. Keep it private.","Пароль будет записан в JSON открытым текстом. Храните файл в безопасном месте.").into();
                d.ok = tr("Export", "Экспортировать");
                Effect::Prompt(d)
            }
            "export_file" => Effect::Command(
                "export",
                format!(
                    "{}.json",
                    if p.host().is_empty() {
                        "sstp"
                    } else {
                        p.host()
                    }
                ),
            ),
            "save" => {
                let mut d = self.dialog(tr("Save profile", "Сохранить профиль"), "name");
                d.editor = Some((
                    Kind::Text,
                    p.host().into(),
                    tr("Profile name", "Имя профиля"),
                ));
                Effect::Prompt(d)
            }
            "name" | "overwrite" => {
                let name = if op == "overwrite" {
                    key
                } else if value.trim().is_empty() {
                    p.host()
                } else {
                    value.trim()
                };
                if name.is_empty() {
                    return Effect::Message(tr("Enter a name", "Укажите имя профиля").into());
                }
                if op == "name" && self.profiles.iter().any(|v| v == name) {
                    let mut d = self.dialog(
                        tr("Replace profile?", "Заменить профиль?"),
                        &format!("overwrite:{name}"),
                    );
                    d.message = name.into();
                    d.ok = tr("Replace", "Заменить");
                    return Effect::Prompt(d);
                }
                match serde_json::to_string(p) {
                    Ok(data) => stored(&format!("{SAVED}{name}"), data),
                    Err(_) => {
                        Effect::Message(tr("Save failed", "Не удалось сохранить профиль").into())
                    }
                }
            }
            "profile" | "load" => {
                let Some(profile) = saved else {
                    return Effect::Message(tr("Invalid profile", "Некорректный профиль").into());
                };
                if op == "load" {
                    return Effect::Store(profile.preferences());
                }
                let mut d = self.dialog(key, &format!("load:{key}"));
                d.ok = tr("Load", "Загрузить");
                d.alternate = Some((tr("Delete", "Удалить"), format!("delete:{key}")));
                d.message = format!(
                    "{}  {}\n{}  {}\n{}  {}",
                    tr("Server", "Сервер"),
                    profile.host(),
                    tr("Username", "Логин"),
                    profile.string("HOME_USERNAME"),
                    tr("Port", "Порт"),
                    profile.int("SSL_PORT")
                );
                Effect::Prompt(d)
            }
            "delete" | "reset" => {
                let mut d = if op == "reset" {
                    self.dialog(tr("Restore defaults?", "Сбросить настройки?"), "defaults")
                } else {
                    self.dialog(
                        tr("Delete profile?", "Удалить профиль?"),
                        &format!("remove:{key}"),
                    )
                };
                d.message = if op == "reset" {
                    tr(
                        "Saved profiles will be kept.",
                        "Сохранённые профили останутся на устройстве.",
                    )
                    .into()
                } else {
                    key.into()
                };
                d.ok = if op == "reset" {
                    tr("Reset", "Сбросить")
                } else {
                    tr("Delete", "Удалить")
                };
                Effect::Prompt(d)
            }
            "remove" => stored(&format!("{SAVED}{key}"), Value::Null),
            "defaults" => Effect::Store(Profile::default().preferences()),
            "search" => {
                let mut d = self.dialog(tr("Search apps", "Поиск приложений"), "filter");
                d.editor = Some((
                    Kind::Text,
                    self.app_page(&self.route).1.to_owned(),
                    tr("Name or package", "Имя или пакет"),
                ));
                d.ok = tr("Find", "Найти");
                Effect::Prompt(d)
            }
            "filter" => Effect::Draw(format!("apps:0:{}", value.trim())),
            "app" | "choose_all" | "clear_all" => {
                let mut set: BTreeSet<_> = p.set_setting[SELECTED].iter().cloned().collect();
                for (id, _) in self.matches(self.app_page(&self.route).1) {
                    if op == "app" && id != key {
                        continue;
                    }
                    if op == "clear_all" || (op == "app" && set.contains(id)) {
                        set.remove(id);
                    } else {
                        set.insert(id.clone());
                    }
                }
                stored(SELECTED, set)
            }
            _ => Effect::None,
        }
    }
}
