//! Read one consistent Android preference snapshot. Only the active profile's
//! allowlisted fields cross into the VPN. Saved passwords stay out of UI state.
use crate::{
    config::Profile,
    storage::{self, SAVED},
};
use jni::{
    errors::Result,
    objects::{JObject, JObjectArray, JString, JValue as V},
    JNIEnv,
};
use serde_json::Value;
use std::collections::BTreeMap;

const VAULT: &str = "kittoku/osc/preference/Vault";
fn protect(key: &str) -> bool {
    matches!(key, "HOME_PASSWORD" | "PROXY_PASSWORD") || key.starts_with(SAVED)
}
fn marker(key: &str) -> String {
    format!("sealed.v1/{key}")
}

pub fn text(env: &mut JNIEnv, value: JObject) -> Result<String> {
    Ok(env.get_string(&JString::from(value))?.into())
}

pub fn strings(env: &mut JNIEnv, collection: &JObject) -> Result<Vec<String>> {
    let items = JObjectArray::from(
        env.call_method(collection, "toArray", "()[Ljava/lang/Object;", &[])?
            .l()?,
    );
    let mut result = Vec::new();
    for i in 0..env.get_array_length(&items)? {
        let item = env.get_object_array_element(&items, i)?;
        let s = env.auto_local(JString::from(item));
        result.push(env.get_string(&s)?.into());
    }
    env.delete_local_ref(items)?;
    Ok(result)
}

pub fn checked<T: Default>(env: &mut JNIEnv, result: Result<T>) -> T {
    result.unwrap_or_else(|_| {
        if matches!(env.exception_check(), Ok(false)) {
            let _ = env.throw_new("java/lang/IllegalStateException", "Android bridge failed");
        }
        T::default()
    })
}

pub fn boolean(env: &mut JNIEnv, prefs: &JObject, key: &str, default: bool) -> Result<bool> {
    let name = env.new_string(key)?;
    env.call_method(
        prefs,
        "getBoolean",
        "(Ljava/lang/String;Z)Z",
        &[V::Object(&name), V::Bool(default.into())],
    )?
    .z()
}
pub struct Prefs<'a, 'j> {
    env: &'a mut JNIEnv<'j>,
    map: JObject<'j>,
}

impl<'a, 'j> Prefs<'a, 'j> {
    pub fn read(env: &'a mut JNIEnv<'j>, prefs: &JObject) -> Result<Self> {
        let map = env
            .call_method(prefs, "getAll", "()Ljava/util/Map;", &[])?
            .l()?;
        Ok(Self { env, map })
    }
    pub fn into_map(self) -> JObject<'j> {
        self.map
    }
    pub fn from_map(env: &'a mut JNIEnv<'j>, map: JObject<'j>) -> Self {
        Self { env, map }
    }
    fn get(&mut self, key: &str) -> Result<JObject<'j>> {
        let name = self.env.auto_local(self.env.new_string(key)?);
        self.env
            .call_method(
                &self.map,
                "get",
                "(Ljava/lang/Object;)Ljava/lang/Object;",
                &[V::Object(&name)],
            )?
            .l()
    }
    pub fn string(&mut self, key: &str) -> Result<Option<String>> {
        let obj = self.get(key)?;
        if obj.is_null() || !self.env.is_instance_of(&obj, "java/lang/String")? {
            return Ok(None);
        }
        if protect(key) && self.flag(&marker(key), false)? {
            return self
                .env
                .with_local_frame(8, |env| -> Result<Option<String>> {
                    let field = env.new_string(key)?;
                    let bytes = env
                        .call_static_method(
                            VAULT,
                            "open",
                            "(Ljava/lang/String;Ljava/lang/String;)[B",
                            &[V::Object(&field), V::Object(&obj)],
                        )?
                        .l()?;
                    let bytes = jni::objects::JByteArray::from(bytes);
                    let raw = env.convert_byte_array(&bytes)?;
                    env.call_static_method(
                        "java/util/Arrays",
                        "fill",
                        "([BB)V",
                        &[V::Object(&bytes), V::Byte(0)],
                    )?;
                    String::from_utf8(raw)
                        .map(Some)
                        .map_err(|_| jni::errors::Error::NullPtr("Invalid credential encoding"))
                });
        }
        let str = self.env.auto_local(JString::from(obj));
        let value = self.env.get_string(&str)?.into();
        Ok(Some(value))
    }
    pub fn flag(&mut self, key: &str, default: bool) -> Result<bool> {
        let obj = self.get(key)?;
        if obj.is_null() {
            return Ok(default);
        }
        let obj = self.env.auto_local(obj);
        if !self.env.is_instance_of(&obj, "java/lang/Boolean")? {
            return Ok(default);
        }
        self.env.call_method(&obj, "booleanValue", "()Z", &[])?.z()
    }
    pub fn number(&mut self, key: &str, default: i64) -> Result<i64> {
        let obj = self.get(key)?;
        if obj.is_null() {
            return Ok(default);
        }
        if !self.env.is_instance_of(&obj, "java/lang/Number")? {
            return Ok(default);
        }
        self.env.call_method(obj, "longValue", "()J", &[])?.j()
    }
    pub fn names(&mut self) -> Result<Vec<String>> {
        let keys = self
            .env
            .call_method(&self.map, "keySet", "()Ljava/util/Set;", &[])?
            .l()?;
        Ok(strings(self.env, &keys)?
            .into_iter()
            .filter_map(|k| k.strip_prefix(SAVED).map(str::to_owned))
            .collect())
    }
    // Read directly into the only profile used by the VPN and retries.
    // Never serialize credentials to an intermediate Java byte array.
    pub fn profile(&mut self) -> Result<Profile> {
        let mut cfg = Profile::default();
        for (key, b) in &mut cfg.boolean_setting {
            *b = self.flag(key, *b)?;
        }
        for (key, n) in &mut cfg.int_setting {
            if let Some(v) = self.string(key)?.and_then(|s| s.parse().ok()) {
                *n = v
            }
        }
        for (key, s) in cfg.string_setting.iter_mut().chain(&mut cfg.uri_setting) {
            if let Some(v) = self.string(key)? {
                *s = v
            }
        }
        for (key, items) in &mut cfg.set_setting {
            let obj = self.get(key)?;
            if !obj.is_null() && self.env.is_instance_of(&obj, "java/util/Set")? {
                *items = strings(self.env, &obj)?;
            }
            items.sort();
            items.dedup();
        }
        cfg.uri_setting.retain(|_, s| !s.is_empty());
        Ok(cfg)
    }
}

// SharedPreferences.Editor.apply() commits one atomic map update in memory.
// Release local JNI references per key and per app, including very large lists.
pub fn apply(env: &mut JNIEnv, prefs: &JObject, patch: &Value) -> Result<()> {
    let editor = env
        .call_method(
            prefs,
            "edit",
            "()Landroid/content/SharedPreferences$Editor;",
            &[],
        )?
        .l()?;
    let Some(fields) = patch.as_object() else {
        return Err(jni::errors::Error::NullPtr("patch"));
    };
    for (key, value) in fields {
        env.with_local_frame(12, |env| -> Result<()> {
            let k = env.new_string(key)?;
            let k = V::Object(&k);
            if protect(key) {
                let flag = env.new_string(marker(key))?;
                if value.is_null() {
                    env.call_method(
                        &editor,
                        "remove",
                        "(Ljava/lang/String;)Landroid/content/SharedPreferences$Editor;",
                        &[V::Object(&flag)],
                    )?;
                } else {
                    env.call_method(
                        &editor,
                        "putBoolean",
                        "(Ljava/lang/String;Z)Landroid/content/SharedPreferences$Editor;",
                        &[V::Object(&flag), V::Bool(1)],
                    )?;
                }
            }
            let (method, ty, arg);
            let object;
            match value {
                Value::Null => {
                    env.call_method(
                        &editor,
                        "remove",
                        "(Ljava/lang/String;)Landroid/content/SharedPreferences$Editor;",
                        &[k],
                    )?;
                    return Ok(());
                }
                Value::Bool(b) => {
                    method = "putBoolean";
                    ty = "Z";
                    arg = V::Bool((*b).into())
                }
                Value::String(s) => {
                    method = "putString";
                    ty = "Ljava/lang/String;";
                    object = if protect(key) {
                        let raw = env.byte_array_from_slice(s.as_bytes())?;
                        env.call_static_method(
                            VAULT,
                            "seal",
                            "(Ljava/lang/String;[B)Ljava/lang/String;",
                            &[k, V::Object(&raw)],
                        )?
                        .l()?
                    } else {
                        JObject::from(env.new_string(s)?)
                    };
                    arg = V::Object(&object)
                }
                Value::Array(list) => {
                    method = "putStringSet";
                    ty = "Ljava/util/Set;";
                    object = env.new_object("java/util/HashSet", "()V", &[])?;
                    for entry in list.iter().filter_map(Value::as_str) {
                        let s = env.auto_local(env.new_string(entry)?);
                        env.call_method(&object, "add", "(Ljava/lang/Object;)Z", &[V::Object(&s)])?;
                    }
                    arg = V::Object(&object);
                }
                Value::Number(n) if key == "UPDATE_LAST" => {
                    method = "putLong";
                    ty = "J";
                    arg = V::Long(n.as_i64().unwrap_or_default())
                }
                Value::Number(n) => {
                    method = "putInt";
                    ty = "I";
                    arg = V::Int(n.as_i64().unwrap_or_default() as i32)
                }
                _ => return Err(jni::errors::Error::NullPtr("field")),
            }
            env.call_method(
                &editor,
                method,
                format!("(Ljava/lang/String;{ty})Landroid/content/SharedPreferences$Editor;"),
                &[k, arg],
            )?;
            Ok(())
        })?;
    }
    env.call_method(editor, "apply", "()V", &[])?;
    Ok(())
}

pub fn commit(env: &mut JNIEnv, prefs: &JObject, patch: Value) -> Result<bool> {
    let Some(name) = patch["CURRENT_PROFILE"].as_str() else {
        apply(env, prefs, &patch)?;
        return Ok(false);
    };
    let key = format!("{SAVED}{name}");
    let mut store = Prefs::read(env, prefs)?;
    let previous = if patch.get(&key).is_none() {
        store.string(&key)?
    } else {
        None
    };
    let patch = storage::select(patch, previous.as_deref(), store.flag("ROOT_STATE", false)?)
        .map_err(|_| jni::errors::Error::NullPtr("profile"))?;
    apply(env, prefs, &patch)?;
    Ok(true)
}

#[no_mangle]
pub extern "system" fn Java_kittoku_osc_io_NativeClient_migrate(
    mut env: JNIEnv,
    _: JObject,
    prefs: JObject,
    label: JString,
) {
    let result = (|| -> Result<()> {
        let label = text(&mut env, label.into())?;
        let mut store = Prefs::read(&mut env, &prefs)?;
        let mut patch = serde_json::json!({});
        let legacy = store.string("CURRENT_PROFILE")?.is_none();
        let mut records = BTreeMap::new();
        for name in store.names()? {
            let key = format!("{SAVED}{name}");
            let plain = !store.flag(&marker(&key), false)?;
            if legacy || plain {
                if let Some(raw) = store.string(&key)? {
                    if legacy {
                        records.insert(name, raw.clone());
                    }
                    if plain {
                        patch[key] = Value::String(raw);
                    }
                }
            }
        }
        for key in ["HOME_PASSWORD", "PROXY_PASSWORD"] {
            if !store.flag(&marker(key), false)? {
                if let Some(value) = store.string(key)? {
                    patch[key] = Value::String(value);
                }
            }
        }
        if legacy {
            let migrated = storage::migrate(label, store.profile()?.preferences(), records)
                .map_err(|_| jni::errors::Error::NullPtr("migration"))?;
            if let (Some(fields), Value::Object(changes)) = (patch.as_object_mut(), migrated) {
                fields.extend(changes);
            }
        }
        if patch.as_object().is_none_or(|p| p.is_empty()) {
            return Ok(());
        }
        // A single editor is applied only after every seal has succeeded.
        apply(&mut env, &prefs, &patch)
    })();
    checked(&mut env, result)
}
