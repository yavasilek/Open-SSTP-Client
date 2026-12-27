//! JNI probes for the desktop JVM test suite. No Android exports.
use super::*;
use jni::{objects::JString, sys::jbyteArray};
use serde::Serialize;

#[no_mangle]
pub extern "system" fn Java_kittoku_osc_io_TestClient_snapshot(
    mut env: JNIEnv,
    _: JObject,
    prefs: JObject,
) -> jbyteArray {
    let result = crate::prefs::Prefs::read(&mut env, &prefs).and_then(|mut p| p.profile());
    match result {
        Ok(cfg) => json(&env, cfg.preferences()),
        Err(e) => crate::prefs::checked(&mut env, Err(e)),
    }
}

pub(crate) fn json(env: &JNIEnv, value: impl Serialize) -> jbyteArray {
    let Ok(bytes) = serde_json::to_vec(&value) else {
        return std::ptr::null_mut();
    };
    env.byte_array_from_slice(&Zeroizing::new(bytes))
        .map_or(std::ptr::null_mut(), |s| s.into_raw())
}

#[no_mangle]
pub extern "system" fn Java_kittoku_osc_io_TestClient_run(
    mut env: JNIEnv,
    _class: JObject,
    platform: JObject,
    data: JByteArray,
) -> jstring {
    let result = input(&env, data)
        .and_then(|raw| Profile::from_preferences(&raw))
        .and_then(|cfg| supervise(&mut env, platform, cfg));
    report(&env, result)
}

#[no_mangle]
pub extern "system" fn Java_kittoku_osc_io_TestClient_validate(
    env: JNIEnv,
    _class: JObject,
    data: JByteArray,
) -> jstring {
    let result = input(&env, data)
        .and_then(|raw| Profile::from_preferences(&raw))
        .and_then(|cfg| cfg.validate());
    report(&env, result)
}

#[no_mangle]
pub extern "system" fn Java_kittoku_osc_io_TestClient_settings(
    env: JNIEnv,
    _class: JObject,
) -> jbyteArray {
    json(&env, crate::profile::settings())
}

#[no_mangle]
pub extern "system" fn Java_kittoku_osc_io_TestClient_exportProfile(
    env: JNIEnv,
    _class: JObject,
    data: JByteArray,
) -> jbyteArray {
    input(&env, data)
        .and_then(|raw| Profile::from_preferences(&raw))
        .map_or(std::ptr::null_mut(), |cfg| json(&env, cfg))
}

#[no_mangle]
pub extern "system" fn Java_kittoku_osc_io_TestClient_importProfile(
    env: JNIEnv,
    _class: JObject,
    data: JByteArray,
) -> jbyteArray {
    input(&env, data)
        .and_then(|raw| Profile::parse(&raw))
        .map_or(std::ptr::null_mut(), |cfg| {
            json(
                &env,
                serde_json::json!({"values":cfg.preferences(),"summary":cfg.summary()}),
            )
        })
}

#[no_mangle]
pub extern "system" fn Java_kittoku_osc_io_TestClient_status(
    env: JNIEnv,
    _class: JObject,
    data: JByteArray,
) -> jstring {
    input(&env, data)
        .and_then(|raw| crate::status::summary(&raw))
        .and_then(|s| env.new_string(s).map_err(|_| JNI_ERROR))
        .map_or(std::ptr::null_mut(), |s| s.into_raw())
}

#[no_mangle]
pub extern "system" fn Java_kittoku_osc_io_TestClient_updatePlan(
    mut env: JNIEnv,
    _class: JObject,
    data: JByteArray,
    installed: JString,
    arm64: jni::sys::jboolean,
) -> jbyteArray {
    let Ok(version) = env.get_string(&installed) else {
        return std::ptr::null_mut();
    };
    let Ok(raw) = input(&env, data) else {
        return std::ptr::null_mut();
    };
    crate::update::plan(&raw, &String::from(version), arm64 != 0)
        .map_or(std::ptr::null_mut(), |v| json(&env, v))
}
