//! Read one consistent Android preference snapshot. Only the active profile's
//! allowlisted fields cross into the VPN. Saved passwords stay out of UI state.
use crate::{
    config::Profile,
    storage::{self, SAVED},
};
use jni::{
    errors::Result,
    objects::{JObject, JObjectArray, JString, JValue as V},
    sys::jbyteArray,
    JNIEnv,
};
use serde_json::{json, Value};
use std::collections::BTreeMap;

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
    pub fn snapshot(&mut self) -> Result<Value> {
        let mut values = Profile::default().preferences();
        if let Value::Object(fields) = &mut values {
            for (key, value) in fields {
                match value {
                    Value::Bool(b) => *b = self.flag(key, *b)?,
                    Value::String(s) => {
                        if let Some(v) = self.string(key)? {
                            *s = v
                        }
                    }
                    Value::Array(_) => {
                        let obj = self.get(key)?;
                        if !obj.is_null() && self.env.is_instance_of(&obj, "java/util/Set")? {
                            *value = json!(strings(self.env, &obj)?);
                        }
                    }
                    _ => {}
                }
            }
        }
        Ok(values)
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
                    object = JObject::from(env.new_string(s)?);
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
pub extern "system" fn Java_kittoku_osc_io_NativeClient_snapshot(
    mut env: JNIEnv,
    _: JObject,
    prefs: JObject,
) -> jbyteArray {
    let result = Prefs::read(&mut env, &prefs).and_then(|mut p| p.snapshot());
    match result {
        Ok(values) => crate::android::json(&env, values),
        Err(e) => checked(&mut env, Err(e)),
    }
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
        if store.string("CURRENT_PROFILE")?.is_some() {
            return Ok(());
        }
        let mut records = BTreeMap::new();
        for name in store.names()? {
            if let Some(raw) = store.string(&format!("{SAVED}{name}"))? {
                records.insert(name, raw);
            }
        }
        let patch = storage::migrate(label, store.snapshot()?, records)
            .map_err(|_| jni::errors::Error::NullPtr("migration"))?;
        apply(&mut env, &prefs, &patch)
    })();
    checked(&mut env, result)
}
