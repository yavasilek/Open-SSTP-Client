use super::fields::{self, Field, Kind};
use crate::{config::Profile, profile::DISALLOWED};
use serde_json::{json, Value};
use std::{collections::BTreeSet, rc::Rc};

pub struct App {
    id: String,
    label: String,
    search: String,
}
pub type Apps = Rc<Vec<App>>;
const PAGE_SIZE: usize = 28;
pub use crate::storage::SAVED;
pub const ADVANCED: &str = "show_advanced_settings";
const SHOW_DETAILS: &str = "show_connection_details";
const LOOKUP_IP: &str = "lookup_public_ip";
const SELECTED: &str = "ROUTE_SELECTED_APPS";

#[derive(Clone, Default)]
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
    pub show_connection_details: bool,
    pub lookup_public_ip: bool,
    pub advanced: bool,
    pub profiles: Vec<String>,
    pub selected: String,
    pub original: String,
    pub name: String,
    pub dirty: bool,
    pub switching: bool,
    pub pending: String,
    pub editor: i64,
    pub automatic: bool,
    pub unattended: bool,
    pub update: String,
    pub ready: String,
    pub apps: Option<Apps>,
    pub icons: [i32; 6],
    pub profile: Rc<Profile>,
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
    Finish(Value),
    Message(String),
    None,
}

fn stored(key: &str, value: impl serde::Serialize) -> Effect {
    Effect::Store(json!({(key):value}))
}

#[derive(Clone)]
pub struct Draft {
    pub original: String,
    pub name: String,
    pub dirty: bool,
    pub profile: Rc<Profile>,
    pub apps: Option<Apps>,
}

impl State {
    pub fn open(&self, original: &str, mut profile: Profile) -> Draft {
        let name = if original.is_empty() {
            crate::storage::free_name(
                self.tr("Profile", "Профиль"),
                &self.profiles.iter().cloned().collect(),
            )
        } else {
            original.to_owned()
        };
        profile.normalize();
        Draft {
            original: original.into(),
            name,
            dirty: original.is_empty(),
            profile: Rc::new(profile),
            apps: None,
        }
    }

    pub fn change(&mut self, patch: &mut Value) -> Option<Draft> {
        if self.route != "editor" && !self.route.starts_with("apps:") {
            return None;
        }
        let values = patch.as_object_mut()?;
        if !values.keys().all(|key| fields::all().any(|f| f.key == key)) {
            return None;
        }
        // Release the editor's second Rc only after validating every field.
        // No JNI callbacks occur before the draft is reinstalled.
        super::EDITORS.with_borrow_mut(|editors| editors.remove(&self.editor));
        let profile = Rc::make_mut(&mut self.profile);
        let background = profile.flag("ROUTE_DO_SHOW_BACKGROUND_APPS");
        profile.patch(values);
        let apps = if background == profile.flag("ROUTE_DO_SHOW_BACKGROUND_APPS") {
            self.apps.clone()
        } else {
            None
        };
        Some(Draft {
            original: self.original.clone(),
            name: self.name.clone(),
            dirty: true,
            profile: self.profile.clone(),
            apps,
        })
    }

    pub fn restore(&mut self, draft: Draft) {
        self.original = draft.original;
        self.name = draft.name;
        self.dirty = draft.dirty;
        self.profile = draft.profile;
        self.apps = draft.apps;
    }

    pub fn init(&mut self) {
        self.profiles.sort_by_cached_key(|name| name.to_lowercase());
        self.switching = !self.pending.is_empty();
    }

    pub fn load_apps(&mut self, apps: Vec<(String, String)>) {
        let mut seen = BTreeSet::new();
        let mut apps: Vec<App> = apps
            .into_iter()
            .filter(|(id, _)| seen.insert(id.clone()))
            .map(|(id, label)| App {
                search: format!("{}\n{}", label.to_lowercase(), id.to_lowercase()),
                id,
                label,
            })
            .collect();
        apps.sort_unstable_by(|a, b| a.search.cmp(&b.search));
        self.apps = Some(Rc::new(apps));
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
    pub fn connected(&self) -> bool {
        self.active && self.established
    }
    pub fn headline(&self) -> &'static str {
        if self.switching {
            self.tr("Switching…", "Переключение…")
        } else if self.connected() {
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
            "editor" => {
                let mut identity = vec![Row::new(
                    "rename",
                    tr("Profile name", "Имя профиля"),
                    &self.name,
                    Control::Open,
                )];
                identity.extend(self.rows(fields::HOME));
                let mut cards = vec![Card(tr("VPN profile", "Профиль VPN"), identity)];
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
                let mut actions = vec![];
                if !self.original.is_empty() && !self.active && self.original != self.selected {
                    actions.push(Row::link(
                        "use",
                        tr(
                            "Save and use for VPN tile",
                            "Сохранить и назначить для плитки",
                        ),
                    ));
                }
                if !self.original.is_empty() {
                    actions.push(Row::link("copy", tr("Save a copy", "Сохранить копию")));
                }
                actions.push(Row::link("export", tr("Export to file", "Экспорт в файл")));
                actions.push(Row::link(
                    "reset",
                    tr(
                        "Reset connection settings",
                        "Сбросить параметры подключения",
                    ),
                ));
                if !self.original.is_empty() {
                    actions.push(Row::new(
                        "delete",
                        tr("Delete profile", "Удалить профиль"),
                        "",
                        Control::Warning,
                    ));
                }
                cards.push(Card(tr("Manage profile", "Управление профилем"), actions));
                cards
            }
            "settings" => {
                let mut cards = vec![];
                if self.sdk >= 24 {
                    let note = if self.selected.is_empty() {
                        tr(
                            "Uses the last selected profile",
                            "Для последнего выбранного профиля",
                        )
                    } else {
                        &self.selected
                    };
                    cards.push(Card(
                        tr("Quick Settings", "Шторка Android"),
                        vec![Row::new(
                            "tile",
                            tr("Add VPN tile", "Добавить плитку VPN"),
                            note,
                            Control::Open,
                        )],
                    ));
                }
                cards.push(Card(
                    tr("Home", "Главная"),
                    vec![Row::new(
                        LOOKUP_IP,
                        tr("Show public IP", "Показывать внешний IP"),
                        tr(
                            "Check via ipify over the VPN when details are visible",
                            "Запрос к ipify через VPN, когда параметры видны",
                        ),
                        Control::Switch(self.lookup_public_ip),
                    )],
                ));
                let mut updates = vec![Row::new(
                    "automatic",
                    tr("Automatic updates", "Автообновление"),
                    tr(
                        "Check GitHub daily and download verified updates",
                        "Ежедневно проверять GitHub и скачивать проверенные обновления",
                    ),
                    Control::Switch(self.automatic),
                )];
                if self.sdk >= 31 && self.automatic {
                    updates.push(Row::new(
                        "unattended",
                        tr("Install automatically", "Устанавливать автоматически"),
                        tr(
                            "When VPN is off and Android permits",
                            "Когда VPN отключён и Android разрешает установку",
                        ),
                        Control::Switch(self.unattended),
                    ));
                }
                if !self.ready.is_empty() {
                    updates.push(Row::new(
                        "install_update",
                        tr("Install update", "Установить обновление"),
                        &self.ready,
                        Control::Open,
                    ));
                }
                let status = match self.update.as_str() {
                    "checking" => tr("Checking GitHub…", "Проверяем GitHub…"),
                    "downloading" => tr("Downloading and verifying…", "Скачиваем и проверяем…"),
                    "current" => tr("Up to date", "Установлена последняя версия"),
                    "failed" => tr(
                        "Check failed. Try again later.",
                        "Не удалось проверить обновление. Повторите позже.",
                    ),
                    "invalid" => tr(
                        "Verification failed. Installation blocked.",
                        "Проверка APK не пройдена. Установка заблокирована.",
                    ),
                    "ready" => tr("Update downloaded", "Обновление загружено"),
                    _ => tr("Stable releases only", "Только стабильные версии"),
                };
                updates.push(Row::new(
                    "check_update",
                    tr("Check for updates", "Проверить обновления"),
                    status,
                    Control::Open,
                ));
                cards.push(Card(tr("Updates", "Обновления"), updates));
                cards.push(Card(
                    tr("About", "О приложении"),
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
                    "",
                    vec![
                        Row::link("new", tr("New profile", "Создать профиль")),
                        Row::link("import", tr("Import from file", "Импорт из файла")),
                    ],
                )];
                if !self.profiles.is_empty() {
                    let rows = self
                        .profiles
                        .iter()
                        .map(|n| {
                            let hint = if self.active && *n == self.selected {
                                self.headline()
                            } else if *n == self.selected && self.sdk >= 24 {
                                tr("VPN tile", "Для плитки VPN")
                            } else {
                                ""
                            };
                            Row::new(&format!("profile:{n}"), n, hint, Control::Open)
                        })
                        .collect();
                    cards.push(Card(tr("Edit profiles", "Редактирование профилей"), rows));
                }
                cards
            }
            _ => {
                let mut cards = vec![];
                if !self.profiles.is_empty() {
                    let rows = self
                        .profiles
                        .iter()
                        .map(|name| {
                            let on = self.active && *name == self.selected;
                            let mut row =
                                Row::new(&format!("power:{name}"), name, "", Control::Switch(on));
                            row.enabled = !self.switching;
                            row
                        })
                        .collect();
                    cards.push(Card(tr("VPN profiles", "Профили VPN"), rows));
                } else {
                    cards.push(Card(
                        "",
                        vec![Row::link(
                            "profiles",
                            tr("Go to profiles", "Перейти к профилям"),
                        )],
                    ));
                }
                if self.switching {
                    return cards;
                }
                if self.connected() {
                    let mut rows = vec![Row::new(
                        SHOW_DETAILS,
                        tr("Connection details", "Параметры подключения"),
                        "",
                        Control::Switch(self.show_connection_details),
                    )];
                    if self.show_connection_details && !self.status.is_empty() {
                        rows.push(Row::new("", &self.status, "", Control::Note));
                    }
                    cards.push(Card("", rows));
                } else if !self.status.is_empty() {
                    cards.push(Card(
                        tr("Connection status", "Состояние подключения"),
                        vec![Row::new("", &self.status, "", Control::Warning)],
                    ));
                }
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

    fn matches(&self, query: &str) -> impl Iterator<Item = (&String, &String)> {
        let q = query.to_lowercase();
        self.apps
            .as_deref()
            .into_iter()
            .flatten()
            .filter(move |app| q.is_empty() || app.search.contains(&q))
            .map(|app| (&app.id, &app.label))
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
        let apps: Vec<_> = self
            .matches(query)
            .skip(offset)
            .take(PAGE_SIZE + 1)
            .collect();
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
        for (id, label) in apps.iter().take(PAGE_SIZE).copied() {
            rows.push(Row::new(
                &format!("app:{id}"),
                label,
                id,
                Control::Check(selected.contains(id)),
            ));
        }
        if apps.len() > PAGE_SIZE {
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

    fn save_profile(&self, name: &str, copy: bool, select: bool) -> Effect {
        let name = name.trim();
        let tr = |en, ru| self.tr(en, ru);
        if name.is_empty() || name.chars().any(char::is_control) {
            return Effect::Message(tr("Enter a profile name", "Укажите имя профиля").into());
        }
        if (copy || name != self.original) && self.profiles.iter().any(|n| n == name) {
            return Effect::Message(tr("Name already in use", "Это имя уже занято").into());
        }
        if let Err(e) = self.profile.validate() {
            return Effect::Message(e.into());
        }
        let Ok(data) = serde_json::to_string(&*self.profile) else {
            return Effect::Message(tr("Save failed", "Ошибка сохранения").into());
        };
        let mut patch = json!({(format!("{SAVED}{name}")):data});
        if !copy && !self.original.is_empty() && self.original != name {
            patch[format!("{SAVED}{}", self.original)] = Value::Null;
        }
        if self.selected.is_empty()
            || (!copy && self.original == self.selected)
            || (select && !self.active)
        {
            patch["CURRENT_PROFILE"] = json!(name);
        }
        Effect::Finish(patch)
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
            "back" if self.route.starts_with("apps:") => Effect::Draw("editor".into()),
            "back" if self.route == "editor" && self.dirty => {
                let mut d = self.dialog(tr("Discard changes?", "Отменить изменения?"), "discard");
                d.ok = tr("Discard", "Не сохранять");
                Effect::Prompt(d)
            }
            "discard" | "back" if self.route == "editor" => {
                Effect::Command("close_editor", String::new())
            }
            "back" if self.route != "home" => Effect::Draw("home".into()),
            "back" => Effect::Command("finish", String::new()),
            "power" if self.switching => Effect::None,
            "granted" if self.active => Effect::Command("disconnect", String::new()),
            // A successful permission result can race an Android service
            // teardown. Wait until the old TUN is gone, then validate again.
            "resume" if self.active || !self.switching => Effect::None,
            "resume" => match saved {
                Some(profile) if profile.validate().is_ok() => Effect::Command("start", key.into()),
                _ => Effect::Command("cancel_switch", String::new()),
            },
            "power" if self.active && key == self.selected => {
                Effect::Command("disconnect", String::new())
            }
            "power" => match saved {
                Some(profile) => match profile.validate() {
                    Ok(()) => Effect::Command("connect", key.into()),
                    Err(e) => Effect::Message(e.into()),
                },
                None => Effect::Message(tr("Invalid profile", "Некорректный профиль").into()),
            },
            "denied" => stored(
                "HOME_STATUS",
                tr("VPN permission denied", "Доступ к VPN не предоставлен"),
            ),
            ADVANCED => stored(ADVANCED, !self.advanced),
            LOOKUP_IP => stored(LOOKUP_IP, !self.lookup_public_ip),
            SHOW_DETAILS if self.connected() && !self.switching => {
                stored(SHOW_DETAILS, !self.show_connection_details)
            }
            "folder_result"
                if self.route == "editor" && matches!(key, "SSL_CERT_DIR" | "LOG_DIR") =>
            {
                stored(key, value)
            }
            "apply" => fields::all()
                .find(|f| f.key == key)
                .map(|f| self.apply(f, value))
                .unwrap_or(Effect::None),
            "tile" => Effect::Command("tile", String::new()),
            "project" => Effect::Command(
                "url",
                "https://github.com/yavasilek/Open-SSTP-Client-Rust".into(),
            ),
            "automatic" => Effect::Command("automatic", (!self.automatic).to_string()),
            "unattended" => Effect::Command("unattended", (!self.unattended).to_string()),
            "check_update" => Effect::Command("check_update", String::new()),
            "install_update" if self.active => Effect::Message(
                tr("Disconnect VPN to install", "Для установки отключите VPN").into(),
            ),
            "install_update" => Effect::Command("install_update", String::new()),
            "new" => Effect::Command("new", String::new()),
            "import" => Effect::Command("import", String::new()),
            "profile" => Effect::Command("edit", key.into()),
            "rename" | "copy" => {
                let copy = op == "copy";
                let mut d = self.dialog(
                    if copy {
                        tr("Save a copy", "Сохранить копию")
                    } else {
                        tr("Profile name", "Имя профиля")
                    },
                    if copy { "save_copy" } else { "name" },
                );
                let name = if copy {
                    format!("{} ({})", self.name, tr("copy", "копия"))
                } else {
                    self.name.clone()
                };
                d.editor = Some((Kind::Text, name, tr("Profile name", "Имя профиля")));
                Effect::Prompt(d)
            }
            "name" => Effect::Command("name", value.trim().into()),
            "save_copy" => self.save_profile(value, true, false),
            "save" | "use" => self.save_profile(&self.name, false, op == "use"),
            "export" => {
                let mut d = self.dialog(tr("Export profile", "Экспорт профиля"), "export_file");
                d.message=tr("The JSON file includes the password in plain text. Keep it private.","Пароль будет записан в JSON открытым текстом. Храните файл в безопасном месте.").into();
                d.ok = tr("Export", "Экспортировать");
                Effect::Prompt(d)
            }
            "export_file" => Effect::Command(
                "export",
                format!("{}.json", self.name.replace(['/', '\\'], "_")),
            ),
            "delete" | "remove" if self.active && self.original == self.selected => {
                Effect::Message(
                    tr(
                        "Disconnect this profile first",
                        "Сначала отключите этот профиль",
                    )
                    .into(),
                )
            }
            "delete" | "reset" => {
                let mut d = if op == "reset" {
                    let mut d = self.dialog(
                        tr(
                            "Reset connection settings?",
                            "Сбросить параметры подключения?",
                        ),
                        "defaults",
                    );
                    d.message = tr(
                        "Server, username and password will be kept.",
                        "Сервер, логин и пароль сохранятся.",
                    )
                    .into();
                    d
                } else {
                    let mut d = self.dialog(tr("Delete profile?", "Удалить профиль?"), "remove");
                    d.message = self.original.clone();
                    d
                };
                d.ok = if op == "reset" {
                    tr("Reset", "Сбросить")
                } else {
                    tr("Delete", "Удалить")
                };
                Effect::Prompt(d)
            }
            "remove" if !self.original.is_empty() => {
                let mut patch = json!({(format!("{SAVED}{}",self.original)):null});
                if self.original == self.selected {
                    patch["CURRENT_PROFILE"] = json!(self
                        .profiles
                        .iter()
                        .find(|n| **n != self.original)
                        .cloned()
                        .unwrap_or_default());
                }
                Effect::Finish(patch)
            }
            "defaults" => {
                let mut patch = Profile::default().preferences();
                for f in fields::HOME {
                    patch[f.key] = json!(p.string(f.key));
                }
                Effect::Store(patch)
            }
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
                    if op == "app" {
                        break;
                    }
                }
                stored(SELECTED, set)
            }
            _ => Effect::None,
        }
    }
}
