//! VPN state belongs to one Android process. An abrupt process death can
//! bypass onDestroy, so reconcile stale flags before drawing a tile or screen.
use crate::prefs::{apply, checked, text, Prefs};
use jni::{
    errors::Result,
    objects::{JObject, JString, JValue as V},
    sys::jstring,
    JNIEnv,
};
use serde_json::{json, Value};

use std::sync::atomic::{AtomicBool, Ordering};

// Single-process guard. The service is briefly absent between two profiles.
// Never persist this flag across process death.
static SWITCHING: AtomicBool = AtomicBool::new(false);
// Process death clears this guard even when preferences retain stale flags.
static RUNNING: AtomicBool = AtomicBool::new(false);

pub fn switching() -> bool {
    SWITCHING.load(Ordering::Acquire)
}

pub fn set_switching(on: bool) {
    SWITCHING.store(on, Ordering::Release);
}

fn transition(event: &str, active: bool, established: bool, detail: &str) -> Option<Value> {
    match event {
        "reconcile" if active || established => {
            Some(json!({"ROOT_STATE":false,"TUNNEL_ESTABLISHED":false,"HOME_STATUS":null}))
        }
        "start" => Some(json!({"ROOT_STATE":true,"TUNNEL_ESTABLISHED":false,"HOME_STATUS":null})),
        "lost" => Some(json!({"TUNNEL_ESTABLISHED":false,"HOME_STATUS":null})),
        "stop" => Some(json!({"ROOT_STATE":false,"TUNNEL_ESTABLISHED":false})),
        "error" => Some(json!({"HOME_STATUS":detail})),
        _ => None,
    }
}

#[no_mangle]
pub extern "system" fn Java_kittoku_osc_io_NativeClient_service(
    mut env: JNIEnv,
    _: JObject,
    prefs: JObject,
    event: JString,
    detail: JString,
) -> jstring {
    let result = (|| -> Result<jstring> {
        let event = text(&mut env, event.into())?;
        let detail = text(&mut env, detail.into())?;
        match event.as_str() {
            "created" => {
                RUNNING.store(true, Ordering::Release);
                return Ok(std::ptr::null_mut());
            }
            "reconcile" if RUNNING.load(Ordering::Acquire) => return Ok(std::ptr::null_mut()),
            "stop" => RUNNING.store(false, Ordering::Release),
            _ => (),
        }
        let (active, established) = if event == "reconcile" {
            let mut p = Prefs::read(&mut env, &prefs)?;
            (
                p.flag("ROOT_STATE", false)?,
                p.flag("TUNNEL_ESTABLISHED", false)?,
            )
        } else {
            (false, false)
        };
        let patch = transition(&event, active, established, &detail);
        let dir = if event == "start"
            && crate::prefs::boolean(&mut env, &prefs, "LOG_DO_SAVE_LOG", false)?
        {
            Some(
                Prefs::read(&mut env, &prefs)?
                    .string("LOG_DIR")?
                    .unwrap_or_default(),
            )
        } else {
            None
        };
        if let Some(patch) = patch {
            apply(&mut env, &prefs, &patch)?;
        }
        // Publish the active flag before ending the handover.
        if event == "start" || event == "cancel_switch" {
            set_switching(false);
        }
        match dir {
            Some(s) => Ok(env.new_string(s)?.into_raw()),
            None => Ok(std::ptr::null_mut()),
        }
    })();
    checked(&mut env, result)
}

// Calendar supplies local wall-clock fields using Android's timezone rules.
// Keep filenames locale independent and prevent multiline log injection.
fn log_line([y, month, d, h, m, s, ms]: [i32; 7], message: Option<&str>) -> String {
    let month = month + 1;
    match message {
        None => format!("log_osc_{y:04}{month:02}{d:02}{h:02}{m:02}{s:02}.txt"),
        Some(msg) => format!(
            "[{y:04}-{month:02}-{d:02} {h:02}:{m:02}:{s:02}.{ms:03}] {}\n",
            msg.replace(['\r', '\n'], " ")
        ),
    }
}

#[no_mangle]
pub extern "system" fn Java_kittoku_osc_io_NativeClient_log(
    mut env: JNIEnv,
    _: JObject,
    message: JString,
) -> jstring {
    let result = (|| -> Result<jstring> {
        let msg = if message.is_null() {
            None
        } else {
            Some(text(&mut env, message.into())?)
        };
        let cal = env
            .call_static_method(
                "java/util/Calendar",
                "getInstance",
                "()Ljava/util/Calendar;",
                &[],
            )?
            .l()?;
        let mut parts = [0; 7];
        // YEAR, MONTH, DAY_OF_MONTH, HOUR_OF_DAY, MINUTE, SECOND, MILLISECOND.
        for (part, key) in parts.iter_mut().zip([1, 2, 5, 11, 12, 13, 14]) {
            *part = env.call_method(&cal, "get", "(I)I", &[V::Int(key)])?.i()?;
        }
        Ok(env.new_string(log_line(parts, msg.as_deref()))?.into_raw())
    })();
    checked(&mut env, result)
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn stale_state_is_removed_but_disconnect_keeps_an_error() {
        assert!(transition("reconcile", false, false, "").is_none());
        let clear = transition("reconcile", false, true, "").unwrap();
        assert_eq!(clear["ROOT_STATE"], false);
        assert_eq!(clear["TUNNEL_ESTABLISHED"], false);
        assert!(clear["HOME_STATUS"].is_null());
        assert!(transition("stop", true, false, "")
            .unwrap()
            .get("HOME_STATUS")
            .is_none());
    }
    #[test]
    fn local_log_uses_one_line_for_each_event() {
        let now = [2026, 0, 9, 8, 3, 7, 9];
        assert_eq!(log_line(now, None), "log_osc_20260109080307.txt");
        assert_eq!(
            log_line(now, Some("start\r\nstop")),
            "[2026-01-09 08:03:07.009] start  stop\n"
        );
    }
}
