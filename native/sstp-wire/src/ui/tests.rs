use super::{
    fields,
    model::{Control, Effect, State},
    Profile,
};
use serde_json::{json, Value};
use std::collections::BTreeSet;

fn state(prefs: Value) -> State {
    let mut state = State {
        profile: crate::storage::normalized(&prefs).unwrap().into(),
        route: "home".into(),
        sdk: 34,
        show_connection_details: true,
        ..State::default()
    };
    state.init();
    state
}

fn store(effect: Effect) -> Value {
    let (Effect::Store(v) | Effect::Finish(v)) = effect else {
        panic!("expected preference edit")
    };
    v
}

#[test]
fn every_preference_has_one_editor() {
    let prefs = Profile::default().preferences();
    let keys = prefs
        .as_object()
        .unwrap()
        .keys()
        .map(String::as_str)
        .collect::<BTreeSet<_>>();
    assert_eq!(fields::all().count(), keys.len());
    assert_eq!(fields::all().map(|f| f.key).collect::<BTreeSet<_>>(), keys);
    for f in fields::all() {
        assert!(f.requires.is_empty() || prefs[f.requires].is_boolean());
        assert!(!f.en.is_empty() && !f.ru.is_empty());
    }
}

#[test]
fn advanced_visibility_dependencies_and_defaults() {
    let mut s = state(json!({}));
    assert!(s.profile.flag("SSL_DO_VERIFY") && s.profile.flag("ROUTE_DO_ADD_DEFAULT_ROUTE"));
    assert!(!s.profile.flag("ROUTE_DO_ENABLE_APP_BASED_RULE"));
    assert!(!s
        .cards("editor")
        .into_iter()
        .flat_map(|c| c.1)
        .any(|r| r.action == "SSL_DO_VERIFY"));
    assert!(matches!(s.event("SSL_CERT_DIR", "", None), Effect::None));
    assert!(matches!(
        s.event("ROUTE_SELECTED_APPS", "", None),
        Effect::None
    ));
    s.advanced = true;
    assert!(s
        .cards("editor")
        .into_iter()
        .flat_map(|c| c.1)
        .any(|r| r.action == "SSL_DO_VERIFY" && r.control == Control::Switch(true)));
    let s = state(json!({"SSL_DO_SPECIFY_CERT":true}));
    assert!(
        matches!(s.event("SSL_CERT_DIR","",None),Effect::Command("folder",k) if k=="SSL_CERT_DIR")
    );
}

#[test]
fn editors_preserve_values_and_reject_incorrect_input() {
    let s = state(json!({"HOME_PASSWORD":"a secret"}));
    let rows = s.cards("home").into_iter().flat_map(|c| c.1);
    for r in rows {
        assert!(!r.detail.contains("a secret"));
    }
    let edit = |key: &str, v: &str| s.event(&format!("apply:{key}"), v, None);
    assert_eq!(
        store(edit("HOME_PASSWORD", " пароль ")),
        json!({"HOME_PASSWORD":" пароль "})
    );
    assert_eq!(
        store(edit("SSL_PORT", " 4443 ")),
        json!({"SSL_PORT":"4443"})
    );
    for value in ["-1", "0", "65536", "invalid"] {
        assert!(matches!(edit("SSL_PORT", value), Effect::Message(_)));
    }
    assert!(matches!(
        edit("PPP_AUTH_PROTOCOLS", "[99]"),
        Effect::Message(_)
    ));
    assert_eq!(
        store(edit("PPP_AUTH_PROTOCOLS", "[0,1]")),
        json!({"PPP_AUTH_PROTOCOLS":["PAP","MSCHAPv2"]})
    );
    assert_eq!(
        store(edit("ROUTE_APP_LIST_TYPE", "[1]")),
        json!({"ROUTE_APP_LIST_TYPE":"Disallowed Apps"})
    );
}

#[test]
fn draft_is_saved_as_one_record_and_rename_never_overwrites() {
    let mut s = state(json!({"HOME_HOSTNAME":"example.net","HOME_PASSWORD":"private"}));
    s.name = " Дом:1 ".into();
    let data = store(s.event("save", "", None));
    let saved = Profile::parse(data["PROFILE.Дом:1"].as_str().unwrap().as_bytes()).unwrap();
    assert_eq!(saved.string("HOME_PASSWORD"), "private");
    assert_eq!(data["CURRENT_PROFILE"], "Дом:1");
    s.route = "editor".into();
    s.selected = "Дом:1".into();
    s.original = s.selected.clone();
    s.profiles = vec![s.selected.clone(), "Работа".into()];
    s.dirty = true;
    assert!(matches!(s.event("back","",None), Effect::Prompt(d) if d.action == "discard"));
    s.name = "Работа".into();
    assert!(matches!(s.event("save", "", None), Effect::Message(_)));
    assert!(matches!(
        s.event("save_copy", "Дом:1", None),
        Effect::Message(_)
    ));
    s.name = "Дом".into();
    let renamed = store(s.event("save", "", None));
    assert_eq!(renamed["CURRENT_PROFILE"], "Дом");
    assert_eq!(renamed["PROFILE.Дом"], data["PROFILE.Дом:1"]);
    assert_eq!(renamed.get("PROFILE.Дом:1"), Some(&Value::Null));
    let copied = store(s.event("save_copy", "Копия", None));
    assert_eq!(copied, json!({"PROFILE.Копия":data["PROFILE.Дом:1"]}));
    assert_eq!(
        store(s.event("remove", "", None)),
        json!({"PROFILE.Дом:1":null,"CURRENT_PROFILE":"Работа"})
    );
    s.active = true;
    assert!(matches!(s.event("remove", "", None), Effect::Message(_)));
}

#[test]
fn only_editor_shows_profile_fields() {
    let mut s = state(json!({"HOME_HOSTNAME":"secret.example","HOME_USERNAME":"private"}));
    s.profiles = vec!["Дом".into(), "Офис".into()];
    s.selected = "Дом".into();
    s.active = true;
    for route in ["home", "settings", "profiles"] {
        for r in s.cards(route).into_iter().flat_map(|c| c.1) {
            assert!(!r.detail.contains("secret.example") && !r.detail.contains("private"));
            assert!(!r.action.starts_with("HOME_"));
        }
    }
    let rows = &s.cards("home")[0].1;
    assert_eq!(rows.len(), 2);
    assert_eq!(rows[0].control, Control::Switch(true));
    assert_eq!(rows[1].control, Control::Switch(false));
    s.automatic = true;
    s.ready = "2.0.0".into();
    assert!(s
        .cards("settings")
        .iter()
        .flat_map(|c| &c.1)
        .any(|r| r.action == "unattended"));
    assert!(matches!(
        s.event("install_update", "", None),
        Effect::Message(_)
    ));
    s.sdk = 23;
    assert!(!s
        .cards("settings")
        .iter()
        .flat_map(|c| &c.1)
        .any(|r| matches!(r.action.as_str(), "tile" | "unattended")));
}

#[test]
fn home_details_require_a_live_tunnel_and_never_hide_errors() {
    let mut s = state(json!({}));
    s.profiles.push("Home".into());
    s.selected = "Home".into();
    s.active = true;
    let key = "show_connection_details";
    assert_eq!(s.cards("home").len(), 1);
    assert!(matches!(s.event(key, "", None), Effect::None));
    s.established = true;
    s.status = "TLSv1.3".into();
    let card = &s.cards("home")[1].1;
    assert_eq!(card[0].action, key);
    assert_eq!(card[0].control, Control::Switch(true));
    assert_eq!(card[1].title, "TLSv1.3");
    assert_eq!(card[1].control, Control::Note);
    assert!(!s
        .cards("settings")
        .iter()
        .flat_map(|c| &c.1)
        .any(|r| r.title == s.status));
    assert_eq!(store(s.event(key, "", None)), json!({(key):false}));
    s.show_connection_details = false;
    let hidden = &s.cards("home")[1].1;
    assert_eq!(hidden.len(), 1);
    assert_eq!(hidden[0].control, Control::Switch(false));
    assert_eq!(store(s.event(key, "", None)), json!({(key):true}));
    s.switching = true;
    assert_eq!(s.cards("home").len(), 1);
    s.switching = false;
    s.established = false;
    s.status = "VPN permission denied".into();
    assert_eq!(s.cards("home")[1].1[0].control, Control::Warning);
}

#[test]
fn app_search_and_page_navigation_keep_hidden_selections() {
    let mut s = state(json!({"ROUTE_SELECTED_APPS":["hidden"]}));
    s.route = "apps:0:фото".into();
    s.load_apps(vec![
        ("cam".into(), "Фото".into()),
        ("hidden".into(), "Other".into()),
    ]);
    assert_eq!(
        store(s.event("choose_all", "", None))["ROUTE_SELECTED_APPS"],
        json!(["cam", "hidden"])
    );
    assert_eq!(
        store(s.event("clear_all", "", None))["ROUTE_SELECTED_APPS"],
        json!(["hidden"])
    );
    assert!(matches!(s.event("back","",None),Effect::Draw(k) if k=="editor"));
    s.load_apps((0..35).map(|i| (format!("p{i}"), "app".into())).collect());
    let rows = s.cards("apps:0:").into_iter().flat_map(|c| c.1);
    assert_eq!(
        rows.filter(|r| matches!(r.control, Control::Check(_)))
            .count(),
        28
    );
    assert!(s
        .cards("apps:28:")
        .into_iter()
        .flat_map(|c| c.1)
        .any(|r| r.action == "app:p34"));
}

#[test]
fn connection_and_permission_flow() {
    let mut s = state(json!({"HOME_HOSTNAME":"vpn.example"}));
    assert!(matches!(
        s.event("power:broken", "", None),
        Effect::Message(_)
    ));
    assert!(matches!(
        s.event("power:Дом", "", Some(&s.profile)),
        Effect::Command("connect", key) if key=="Дом"
    ));
    s.ru = true;
    assert_eq!(
        store(s.event("denied", "", None))["HOME_STATUS"],
        "Доступ к VPN не предоставлен"
    );
    s.active = true;
    s.selected = "Дом".into();
    assert!(matches!(
        s.event("power:Дом", "", None),
        Effect::Command("disconnect", _)
    ));
    assert!(
        matches!(s.event("power:Офис", "", Some(&s.profile)), Effect::Command("connect", key) if key=="Офис")
    );
    s.switching = true;
    assert!(matches!(
        s.event("power:Офис", "", Some(&s.profile)),
        Effect::None
    ));
}

#[test]
fn grant_waits_for_old_tunnel_and_revalidates_selected_profile() {
    let mut s = state(json!({"HOME_HOSTNAME":"vpn.example"}));
    s.active = true;
    s.switching = true;
    assert!(matches!(
        s.event("granted", "", None),
        Effect::Command("disconnect", _)
    ));
    assert!(matches!(
        s.event("resume:Home:1", "", Some(&s.profile)),
        Effect::None
    ));
    s.active = false;
    assert!(matches!(
        s.event("resume:Home:1", "", None),
        Effect::Command("cancel_switch", _)
    ));
    assert!(
        matches!(s.event("resume:Home:1","",Some(&s.profile)),Effect::Command("start",name) if name == "Home:1")
    );
    s.switching = false;
    assert!(matches!(
        s.event("resume:Home:1", "", Some(&s.profile)),
        Effect::None
    ));
}

#[test]
fn editor_retains_only_profile_fields_and_separates_preferences() {
    let mut s = state(json!({}));
    s.profiles = vec!["Profile 1".into(), "Profile 3".into()];
    let draft = s.open("", Profile::default());
    assert_eq!(draft.name, "Profile 2");
    assert!(draft.dirty);
    s.restore(draft);
    s.route = "editor".into();
    assert!(s
        .change(&mut json!({"show_advanced_settings": true}))
        .is_none());
    s.editor = super::store_editor(0, s.open("Home", Profile::default()));
    s.restore(super::editor(s.editor).unwrap());
    let ptr = std::rc::Rc::as_ptr(&s.profile);
    let next = s
        .change(&mut json!({"SSL_CERT_DIR":"content://certs","HOME_PASSWORD":"x"}))
        .unwrap();
    assert_eq!(ptr, std::rc::Rc::as_ptr(&next.profile));
    s.restore(next);
    s.init();
    assert_eq!(s.profile.uri_setting["SSL_CERT_DIR"], "content://certs");
    assert_eq!(s.profile.string("HOME_PASSWORD"), "x");
}
