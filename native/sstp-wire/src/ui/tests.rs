use super::{
    fields,
    model::{Control, Effect, State},
    Profile,
};
use serde_json::{json, Value};
use std::collections::BTreeSet;

fn state(prefs: Value) -> State {
    let mut state = State {
        prefs,
        route: "home".into(),
        sdk: 34,
        ..State::default()
    };
    state.init().unwrap();
    state
}

fn store(effect: Effect) -> Value {
    let Effect::Store(v) = effect else {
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
        .cards("settings")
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
        .cards("settings")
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
fn profiles_roundtrip_and_confirm_before_overwriting() {
    let mut s = state(json!({"HOME_HOSTNAME":"example.net","HOME_PASSWORD":"private"}));
    let data = store(s.event("name", " Дом:1 ", None));
    let saved = Profile::parse(data["PROFILE.Дом:1"].as_str().unwrap().as_bytes()).unwrap();
    s.profiles.push("Дом:1".into());
    assert!(
        matches!(s.event("name","Дом:1",None),Effect::Prompt(d) if d.action=="overwrite:Дом:1")
    );
    assert!(
        matches!(s.event("profile:Дом:1","",Some(&saved)),Effect::Prompt(d) if d.action=="load:Дом:1"&&!d.message.contains("private"))
    );
    assert!(matches!(
        s.event("profile:broken", "", None),
        Effect::Message(_)
    ));
    assert_eq!(
        store(s.event("load:Дом:1", "", Some(&saved)))["HOME_PASSWORD"],
        "private"
    );
    assert_eq!(
        store(s.event("remove:Дом:1", "", None)),
        json!({"PROFILE.Дом:1":null})
    );
}

#[test]
fn app_search_and_page_navigation_keep_hidden_selections() {
    let mut s = state(json!({"ROUTE_SELECTED_APPS":["hidden"]}));
    s.route = "apps:0:фото".into();
    s.apps = Some(vec![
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
    assert!(matches!(s.event("back","",None),Effect::Draw(k) if k=="settings"));
    s.apps = Some((0..35).map(|i| (format!("p{i}"), "app".into())).collect());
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
    let mut s = state(json!({}));
    assert!(store(s.event("power", "", None))["HOME_STATUS"].is_string());
    s.profile
        .string_setting
        .insert("HOME_HOSTNAME".into(), "vpn.example".into());
    assert!(matches!(
        s.event("power", "", None),
        Effect::Command("connect", _)
    ));
    s.ru = true;
    assert_eq!(
        store(s.event("denied", "", None))["HOME_STATUS"],
        "Доступ к VPN не предоставлен"
    );
    s.active = true;
    assert!(matches!(
        s.event("power", "", None),
        Effect::Command("disconnect", _)
    ));
    assert!(matches!(
        s.event("item:0", "", None),
        Effect::Command("tile", _)
    ));
    s.sdk = 23;
    assert!(!s.menu().iter().any(|item| item.0 == "tile"));
}
