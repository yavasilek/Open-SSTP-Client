//! Android UI entry point. Native code creates the Android view tree through
//! checked JNI calls on the main looper. No View or Activity is retained.
mod fields;
mod model;
mod prompts;
#[cfg(test)]
mod tests;
mod views;

use crate::config::Profile;
use jni::{
    errors::Result,
    objects::{AutoLocal, JIntArray, JObject, JString, JValue as V},
    JNIEnv,
};
use model::{Draft, Effect, State};
use std::{
    cell::RefCell,
    collections::BTreeMap,
    sync::atomic::{AtomicI64, Ordering},
};
use zeroize::Zeroizing;

// Android dispatches editor events, rotation and destruction on its main
// looper. A handle is never a pointer or a saved-instance-state credential.
thread_local! {
    static EMPTY: State = State::default();
    static EDITORS: RefCell<BTreeMap<i64,Draft>> = const { RefCell::new(BTreeMap::new()) };
}
static NEXT_EDITOR: AtomicI64 = AtomicI64::new(1);

fn editor(id: i64) -> Option<Draft> {
    EDITORS.with_borrow(|all| all.get(&id).cloned())
}
fn store_editor(id: i64, draft: Draft) -> i64 {
    let id = if id == 0 {
        NEXT_EDITOR.fetch_add(1, Ordering::Relaxed)
    } else {
        id
    };
    EDITORS.with_borrow_mut(|all| all.insert(id, draft));
    id
}

#[no_mangle]
pub extern "system" fn Java_kittoku_osc_io_NativeClient_closeEditor(
    _: JNIEnv,
    _: JObject,
    id: i64,
) {
    EDITORS.with_borrow_mut(|all| all.remove(&id));
}

type Local<'j> = AutoLocal<'j, JObject<'j>>;
struct Ui<'a, 'j> {
    env: &'a mut JNIEnv<'j>,
    activity: JObject<'j>,
    prefs: JObject<'j>,
    state: State,
    metrics: jni::objects::JObjectArray<'j>,
}

impl<'j> Ui<'_, 'j> {
    fn call(&mut self, obj: &JObject, method: &str, signature: &str, args: &[V]) -> Result<()> {
        let result = self.env.call_method(obj, method, signature, args)?;
        // Fluent Java setters and menu methods return additional local refs.
        if let jni::objects::JValueOwned::Object(o) = result {
            self.env.delete_local_ref(o)?;
        }
        Ok(())
    }
    fn string(&self, s: &str) -> Result<Local<'j>> {
        Ok(self.env.auto_local(JObject::from(self.env.new_string(s)?)))
    }
    fn command(&mut self, operation: &str, value: &str) -> Result<()> {
        let op = self.string(operation)?;
        let arg = self.string(value)?;
        self.env.call_method(
            &self.activity,
            "command",
            "(Ljava/lang/String;Ljava/lang/String;)V",
            &[V::Object(&op), V::Object(&arg)],
        )?;
        Ok(())
    }
    fn saved(&mut self, action: &str, snapshot: JObject<'j>) -> Result<Option<Profile>> {
        let Some(("power" | "profile" | "resume", name)) = action.split_once(':') else {
            return Ok(None);
        };
        let mut store = crate::prefs::Prefs::from_map(self.env, snapshot);
        let data = Zeroizing::new(
            store
                .string(&format!("{}{name}", model::SAVED))?
                .unwrap_or_default(),
        );
        Ok(Profile::parse(data.as_bytes()).ok())
    }

    fn commit(&mut self, patch: serde_json::Value) -> Result<()> {
        if crate::prefs::commit(self.env, &self.prefs, patch)? {
            self.command("tile_refresh", "")?;
        }
        self.command("refresh", "")
    }
    fn draft(&mut self, draft: Draft, open: bool) -> Result<()> {
        let id = store_editor(self.state.editor, draft);
        self.env.call_method(
            &self.activity,
            "editor",
            "(JZ)V",
            &[V::Long(id), V::Bool(open.into())],
        )?;
        Ok(())
    }

    fn open_editor(&mut self, name: &str, profile: Option<Profile>) -> Result<()> {
        if let Some(p) = profile {
            self.draft(self.state.open(name, p), true)
        } else {
            self.command(
                "message",
                self.state.tr("Invalid profile", "Некорректный профиль"),
            )
        }
    }

    fn dispatch(&mut self, action: &str, value: &str, snapshot: JObject<'j>) -> Result<()> {
        // Persist only the phase and public profile name during Android
        // permission UI. A grant must never start two services.
        let resume;
        let action = match action {
            "granted" => {
                let Some(name) = self.state.pending.strip_prefix("grant:") else {
                    return Ok(());
                };
                let name = name.to_owned();
                if self.state.active {
                    crate::android_service::set_switching(true);
                    self.command("pending", &format!("switch:{name}"))?;
                    "granted"
                } else {
                    resume = format!("resume:{name}");
                    &resume
                }
            }
            "resume" => {
                let Some(name) = self.state.pending.strip_prefix("switch:") else {
                    return Ok(());
                };
                resume = format!("resume:{name}");
                &resume
            }
            "denied" => {
                self.command("pending", "")?;
                action
            }
            _ => action,
        };
        let saved = self.saved(action, snapshot)?;
        let effect = self.state.event(action, value, saved.as_ref());
        let finished = matches!(effect, Effect::Finish(_));
        match effect {
            Effect::Draw(route) => self.draw(&route),
            Effect::Store(mut values) | Effect::Finish(mut values) => {
                if !finished {
                    if let Some(draft) = self.state.change(&mut values) {
                        return self.draft(draft, false);
                    }
                }
                self.commit(values)?;
                if finished {
                    self.command("close_editor", "")?;
                    if action != "remove" {
                        self.command(
                            "message",
                            self.state.tr("Profile saved", "Профиль сохранён"),
                        )?;
                    }
                }
                Ok(())
            }
            Effect::Command("connect", name) => {
                self.command("pending", &format!("grant:{name}"))?;
                self.command("connect", "")
            }
            Effect::Command("cancel_switch", _) => {
                crate::android_service::set_switching(false);
                self.command("pending", "")?;
                self.command("cancel_switch", "")
            }
            Effect::Command("start", name) => {
                self.command("pending", "")?;
                let patch = serde_json::json!({"CURRENT_PROFILE":name});
                self.commit(patch)?;
                self.command("start", "")
            }
            Effect::Command("new", _) => self.open_editor("", Some(Profile::default())),
            Effect::Command("edit", name) => self.open_editor(&name, saved),
            Effect::Command("name", name) => {
                let draft = Draft {
                    original: self.state.original.clone(),
                    name,
                    dirty: true,
                    profile: self.state.profile.clone(),
                    apps: self.state.apps.clone(),
                };
                self.draft(draft, false)
            }
            Effect::Command(op, s) => self.command(op, &s),
            Effect::Message(s) => self.command("message", &s),
            Effect::Prompt(d) => self.prompt(d),
            Effect::None => Ok(()),
        }
    }
}

#[no_mangle]
pub extern "system" fn Java_kittoku_osc_activity_MainActivity_nativeUi<'j>(
    mut env: JNIEnv<'j>,
    activity: JObject<'j>,
    prefs: JObject<'j>,
    action: JString<'j>,
    value: JString<'j>,
    payload: JObject<'j>,
    id: i64,
    pending: JString,
    route: JString,
    ready: JString,
    version: JString,
    sdk: i32,
    density: f32,
    ru: jni::sys::jboolean,
    dark: jni::sys::jboolean,
    icons: JIntArray,
) {
    let dispatch = || -> Result<()> {
        let action: String = env.get_string(&action)?.into();
        let value = Zeroizing::new(String::from(env.get_string(&value)?));
        let mut state = EMPTY.with(Clone::clone);
        state.editor = id;
        state.pending = env.get_string(&pending)?.into();
        state.route = env.get_string(&route)?.into();
        if id == 0 && (state.route == "editor" || state.route.starts_with("apps:")) {
            state.route = "profiles".into();
        }
        state.ready = env.get_string(&ready)?.into();
        state.version = env.get_string(&version)?.into();
        state.sdk = sdk;
        state.density = density;
        state.ru = ru != 0;
        state.dark = dark != 0;
        env.get_int_array_region(icons, 0, &mut state.icons)?;
        let mut p = crate::prefs::Prefs::read(&mut env, &prefs)?;
        state.selected = p.string("CURRENT_PROFILE")?.unwrap_or_default();
        if matches!(
            action.as_str(),
            "home"
                | "profiles"
                | "new"
                | "import_result"
                | "save"
                | "save_copy"
                | "use"
                | "remove"
                | "back"
        ) || (action == "render" && matches!(state.route.as_str(), "home" | "profiles"))
        {
            state.profiles = p.names()?;
        }
        state.active = p.flag("ROOT_STATE", false)?;
        state.established = p.flag("TUNNEL_ESTABLISHED", false)?;
        state.status = p.string("HOME_STATUS")?.unwrap_or_default();
        state.show_connection_details = p.flag("show_connection_details", true)?;
        state.lookup_public_ip = p.flag("lookup_public_ip", true)?;
        state.advanced = p.flag(model::ADVANCED, false)?;
        state.automatic = p.flag("AUTO_UPDATE", true)?;
        state.unattended = p.flag("AUTO_INSTALL", false)?;
        state.update = p.string("UPDATE_STATUS")?.unwrap_or_default();
        let snapshot = p.into_map();
        if state.editor != 0 {
            if let Some(draft) = editor(state.editor) {
                state.restore(draft);
            } else {
                return Ui {
                    env: &mut env,
                    activity,
                    prefs,
                    metrics: JObject::null().into(),
                    state,
                }
                .command("close_editor", "");
            }
        }
        if action == "import_result" {
            let profile = crate::android_io::profile(&mut env, &payload)?
                .and_then(|bytes| Profile::parse(&bytes).ok());
            return Ui {
                env: &mut env,
                activity,
                prefs,
                metrics: JObject::null().into(),
                state,
            }
            .open_editor("", profile);
        }
        if action == "apps_loaded" && state.editor != 0 {
            if state.profile.flag("ROUTE_DO_SHOW_BACKGROUND_APPS") != (value.as_str() == "true") {
                return Ok(());
            }
            let mut entries = crate::prefs::strings(&mut env, &payload)?.into_iter();
            let apps = std::iter::from_fn(|| Some((entries.next()?, entries.next()?))).collect();
            state.load_apps(apps);
            EDITORS.with_borrow_mut(|all| {
                if let Some(entry) = all.get_mut(&state.editor) {
                    entry.apps = state.apps;
                }
            });
            return Ok(());
        }
        let value =
            if !payload.is_null() && env.is_instance_of(&payload, "android/widget/ListView")? {
                let n = env.call_method(&payload, "getCount", "()I", &[])?.i()?;
                let mut indices = Vec::new();
                for i in 0..n {
                    if env
                        .call_method(&payload, "isItemChecked", "(I)Z", &[V::Int(i)])?
                        .z()?
                    {
                        indices.push(i);
                    }
                }
                Zeroizing::new(serde_json::json!(indices).to_string())
            } else {
                value
            };
        state.init();
        Ui {
            env: &mut env,
            activity,
            prefs,
            metrics: JObject::null().into(),
            state,
        }
        .dispatch(&action, &value, snapshot)
    };
    if let Err(error) = dispatch() {
        if matches!(env.exception_check(), Ok(false)) {
            let _ = env.throw_new(
                "java/lang/IllegalStateException",
                format!("UI binding failed: {error}"),
            );
        }
    }
}

#[cfg(not(target_os = "android"))]
pub(crate) fn advanced_keys() -> Vec<&'static str> {
    fields::ADVANCED
        .iter()
        .flat_map(|s| s.2)
        .map(|f| f.key)
        .collect()
}

#[no_mangle]
pub extern "system" fn Java_kittoku_osc_io_NativeClient_exportDraft(
    env: JNIEnv,
    _class: JObject,
    id: i64,
) -> jni::sys::jbyteArray {
    let export = || {
        let draft = editor(id)?;
        let encoded = Zeroizing::new(serde_json::to_vec(&*draft.profile).ok()?);
        Some(env.byte_array_from_slice(&encoded).ok()?.into_raw())
    };
    export().unwrap_or(std::ptr::null_mut())
}
