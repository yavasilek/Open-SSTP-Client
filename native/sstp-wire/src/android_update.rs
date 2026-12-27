//! Update state transitions. Android runs checks on a single executor and
//! owns JobScheduler, network transport, PackageManager and install permissions.
use crate::{
    prefs::{self, apply, Prefs},
    updater::{self, Policy, Request},
};
use jni::{
    errors::Result,
    objects::{JByteArray, JObject, JString, JValue as Value},
    sys::{jboolean, jstring},
    JNIEnv,
};
use serde_json::json;

struct Updates<'a, 'j> {
    env: &'a mut JNIEnv<'j>,
    platform: JObject<'j>,
    prefs: &'a JObject<'j>,
    automatic: bool,
}

impl crate::updater::Platform for Updates<'_, '_> {
    fn download(
        &mut self,
        url: &str,
        path: Option<&std::path::Path>,
        limit: usize,
    ) -> Option<Vec<u8>> {
        let address = self.env.new_string(url).ok()?;
        let path = self
            .env
            .new_string(path.map_or(Some(""), |p| p.to_str())?)
            .ok()?;
        let data = self
            .env
            .call_method(
                &self.platform,
                "download",
                "(Ljava/lang/String;Ljava/lang/String;I)[B",
                &[
                    Value::Object(&address),
                    Value::Object(&path),
                    Value::Int(limit as i32),
                ],
            )
            .ok()?
            .l()
            .ok()?;
        if data.is_null() {
            return None;
        }
        let data = JByteArray::from(data);
        if self.env.get_array_length(&data).ok()? as usize > limit {
            return None;
        }
        self.env.convert_byte_array(data).ok()
    }

    fn metadata(&mut self, path: &std::path::Path) -> Option<Vec<u8>> {
        let path = self.env.new_string(path.to_str()?).ok()?;
        let data = self
            .env
            .call_method(
                &self.platform,
                "metadata",
                "(Ljava/lang/String;)[B",
                &[Value::Object(&path)],
            )
            .ok()?
            .l()
            .ok()?;
        if data.is_null() {
            return None;
        }
        self.env.convert_byte_array(JByteArray::from(data)).ok()
    }

    fn progress(&mut self, state: &str) -> bool {
        if self.automatic && !enabled(self.env, self.prefs).unwrap_or(false) {
            return false;
        }
        state != "downloading"
            || apply(self.env, self.prefs, &json!({"UPDATE_STATUS":state})).is_ok()
    }
}

fn enabled(env: &mut JNIEnv, prefs: &JObject) -> Result<bool> {
    Prefs::read(env, prefs)?.flag("AUTO_UPDATE", true)
}
fn clear(env: &mut JNIEnv, prefs: &JObject, state: &str) -> Result<()> {
    apply(
        env,
        prefs,
        &json!({"UPDATE_STATUS":state,"UPDATE_VERSION":null,"UPDATE_FROM_BUILD":null,"UPDATE_SHA256":null}),
    )
}

fn action<'j>(
    env: &mut JNIEnv<'j>,
    prefs: &JObject<'j>,
    platform: JObject<'j>,
    name: &str,
    mut policy: Policy,
    arm64: bool,
) -> Result<String> {
    let mut p = Prefs::read(env, prefs)?;
    policy.version = p.string("UPDATE_VERSION")?.unwrap_or_default();
    policy.from = p.number("UPDATE_FROM_BUILD", -1)? as i32;
    policy.last = p.number("UPDATE_LAST", 0)?;
    policy.enabled = p.flag("AUTO_UPDATE", true)?;
    policy.unattended = p.flag("AUTO_INSTALL", false)?;
    policy.vpn = p.flag("ROOT_STATE", false)?;
    let decision = policy.evaluate();
    let ready = decision["ready"].as_str().unwrap_or_default();
    let value = match name {
        "ready" => ready,
        "manual" if !policy.vpn => ready,
        "manual" => "",
        "submit" if decision["submit"] == true => ready,
        "submit" => "",
        "schedule" => {
            let stale = !policy.version.is_empty() && ready.is_empty();
            if stale {
                clear(env, prefs, "")?;
            }
            return Ok(
                json!({"cancel":stale,"period":decision["period"],"due":decision["due"]})
                    .to_string(),
            );
        }
        "enable" | "disable" => {
            let patch = if name == "disable" {
                json!({"AUTO_UPDATE":false,"AUTO_INSTALL":false})
            } else {
                json!({"AUTO_UPDATE":true})
            };
            apply(env, prefs, &patch)?;
            ""
        }
        "unattended" | "confirm" => {
            let on = name == "unattended" && policy.enabled && policy.sdk >= 31;
            apply(env, prefs, &json!({"AUTO_INSTALL":on}))?;
            if on && !ready.is_empty() {
                "check"
            } else {
                ""
            }
        }
        "begin" | "begin_auto" => {
            if name == "begin_auto" && !policy.enabled {
                return Ok(String::new());
            }
            apply(
                env,
                prefs,
                &json!({"UPDATE_STATUS":"checking","UPDATE_LAST":policy.now}),
            )?;
            "check"
        }
        "failed" => {
            apply(env, prefs, &json!({"UPDATE_STATUS":"failed"}))?;
            "failed"
        }
        "check" | "background" | "verify" => {
            let automatic = name == "background";
            if automatic && !policy.enabled {
                apply(env, prefs, &json!({"UPDATE_STATUS":""}))?;
                return Ok(String::new());
            }
            let request = Request {
                directory: policy.directory,
                installed: policy.installed,
                arm64,
                cached: ready.into(),
                hash: p.string("UPDATE_SHA256")?.unwrap_or_default(),
                verify_only: name == "verify",
            };
            let result = updater::run(
                &mut Updates {
                    env,
                    platform,
                    prefs,
                    automatic,
                },
                request,
            );
            // Java transport failures are handled by the worker. Never make
            // further JNI calls with a pending exception.
            if env.exception_check()? {
                return Err(jni::errors::Error::JavaException);
            }
            let state = result["status"].as_str().unwrap_or("failed");
            match state {
                "current" | "invalid" => clear(env, prefs, state)?,
                "ready" => {
                    apply(
                        env,
                        prefs,
                        &json!({"UPDATE_STATUS":state,"UPDATE_VERSION":result["version"],
                        "UPDATE_FROM_BUILD":policy.build,"UPDATE_SHA256":result["hash"]}),
                    )?;
                    if automatic && !enabled(env, prefs)? {
                        return Ok(String::new());
                    }
                }
                "verified" => (),
                _ => apply(env, prefs, &json!({"UPDATE_STATUS":state}))?,
            }
            return Ok(state.to_owned());
        }
        _ => return Err(jni::errors::Error::NullPtr("update action")),
    };
    Ok(value.to_owned())
}

#[no_mangle]
pub extern "system" fn Java_kittoku_osc_io_NativeClient_update<'j>(
    mut env: JNIEnv<'j>,
    _: JObject,
    prefs: JObject<'j>,
    platform: JObject<'j>,
    command: JString,
    installed: JString,
    build: i32,
    sdk: i32,
    arm64: jboolean,
    directory: JString,
) -> jstring {
    let result = (|| -> Result<jstring> {
        let name = prefs::text(&mut env, command.into())?;
        let policy = Policy {
            installed: prefs::text(&mut env, installed.into())?,
            directory: prefs::text(&mut env, directory.into())?.into(),
            build,
            sdk,
            now: env
                .call_static_method("java/lang/System", "currentTimeMillis", "()J", &[])?
                .j()?,
            ..Default::default()
        };
        let response = action(&mut env, &prefs, platform, &name, policy, arm64 != 0)?;
        Ok(env.new_string(response)?.into_raw())
    })();
    prefs::checked(&mut env, result)
}

#[no_mangle]
pub extern "system" fn Java_kittoku_osc_io_NativeClient_stage(
    mut env: JNIEnv,
    _: JObject,
    prefs: JObject,
    file: JString,
    out: JObject,
) -> jboolean {
    let result = (|| -> Result<bool> {
        let path = prefs::text(&mut env, file.into())?;
        let Some(hash) = Prefs::read(&mut env, &prefs)?.string("UPDATE_SHA256")? else {
            return Ok(false);
        };
        Ok(updater::stream_verified(
            std::path::Path::new(&path),
            &hash,
            |data| {
                let Ok(bytes) = env.byte_array_from_slice(data) else {
                    return false;
                };
                let bytes = env.auto_local(bytes);
                env.call_method(&out, "write", "([B)V", &[Value::Object(&bytes)])
                    .is_ok()
            },
        ))
    })();
    prefs::checked(&mut env, result).into()
}
