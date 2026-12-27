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
    objects::{AutoLocal, JByteArray, JObject, JString, JValue as V},
    JNIEnv,
};
use model::{Effect, State};
use zeroize::Zeroizing;

type Local<'j> = AutoLocal<'j, JObject<'j>>;
struct Ui<'a, 'j> {
    env: &'a mut JNIEnv<'j>,
    activity: JObject<'j>,
    state: State,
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
    fn saved(&mut self, action: &str) -> Result<Option<Profile>> {
        let Some(("power", name)) = action.split_once(':') else {
            return Ok(None);
        };
        let key = self.string(&format!("{}{name}", model::SAVED))?;
        let bytes = self
            .env
            .call_method(
                &self.activity,
                "saved",
                "(Ljava/lang/String;)[B",
                &[V::Object(&key)],
            )?
            .l()?;
        if bytes.is_null() {
            return Ok(None);
        }
        let data = Zeroizing::new(self.env.convert_byte_array(JByteArray::from(bytes))?);
        Ok(Profile::parse(&data).ok())
    }
    fn dispatch(&mut self, action: &str, value: &str) -> Result<()> {
        let saved = self.saved(action)?;
        let effect = self.state.event(action, value, saved.as_ref());
        let finished = matches!(effect, Effect::Finish(_));
        match effect {
            Effect::Draw(route) => self.draw(&route),
            Effect::Store(values) | Effect::Finish(values) => {
                let data = Zeroizing::new(values.to_string());
                let bytes = self.env.byte_array_from_slice(data.as_bytes())?;
                self.env
                    .call_method(&self.activity, "commit", "([B)V", &[V::Object(&bytes)])?;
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
    action: JString<'j>,
    value: JString<'j>,
    snapshot: JByteArray<'j>,
) {
    let dispatch = || -> Result<()> {
        let bytes = Zeroizing::new(env.convert_byte_array(snapshot)?);
        let action: String = env.get_string(&action)?.into();
        let value = Zeroizing::new(String::from(env.get_string(&value)?));
        let Ok(mut state) = serde_json::from_slice::<State>(&bytes) else {
            return env.throw_new(
                "java/lang/IllegalArgumentException",
                "Invalid Android UI snapshot",
            );
        };
        if state.init().is_err() {
            return env.throw_new(
                "java/lang/IllegalArgumentException",
                "Invalid Android preferences",
            );
        }
        Ui {
            env: &mut env,
            activity,
            state,
        }
        .dispatch(&action, &value)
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

pub(crate) fn advanced_keys() -> Vec<&'static str> {
    fields::ADVANCED
        .iter()
        .flat_map(|s| s.2)
        .map(|f| f.key)
        .collect()
}
