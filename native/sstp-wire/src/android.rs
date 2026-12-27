//! JNI bridge for Android VPN permissions, certificate access and lifecycle.
//! TCP, TLS, SSTP and TUN packet I/O all run on one native event loop.
use crate::{
    channel::{Channel, SocketControl},
    config::{Network, Profile},
    driver::{self, Failure, Platform},
    session::Output,
    tls::Tls,
    transport::{self, Transport},
    Result,
};
use jni::{
    objects::{GlobalRef, JByteArray, JObject, JObjectArray, JString, JValue},
    sys::{jbyteArray, jstring},
    JNIEnv,
};
use serde::Serialize;
use std::time::{Duration, Instant};
use zeroize::Zeroizing;

const JNI_ERROR: &str = "VPN: Android I/O failed";
type Value<'a, 'b> = JValue<'a, 'b>;

struct Host<'a, 'j> {
    env: &'a mut JNIEnv<'j>,
    platform: GlobalRef,
}

impl Host<'_, '_> {
    fn call(&mut self, name: &str) -> Result<()> {
        self.env
            .call_method(&self.platform, name, "()V", &[])
            .map(|_| ())
            .map_err(|_| JNI_ERROR)
    }

    // A callback exception must be consumed before any cleanup JNI calls.
    // The adapter only discloses fixed platform errors or exception types.
    fn failure(&mut self, stage: &str, fallback: &str) -> String {
        if !self.env.exception_check().unwrap_or(false) {
            return fallback.to_owned();
        }
        let exception = self.env.exception_occurred();
        let _ = self.env.exception_clear();
        let detail = exception.and_then(|e| {
            let s = self
                .env
                .call_method(
                    &self.platform,
                    "errorDetail",
                    "(Ljava/lang/Throwable;)Ljava/lang/String;",
                    &[Value::Object(&e)],
                )?
                .l()?;
            let s = JString::from(s);
            let text: String = self.env.get_string(&s)?.into();
            Ok(text)
        });
        match detail {
            Ok(s) if s.contains(": ") => s,
            Ok(s) => format!("{stage}: {s}"),
            Err(_) => {
                let _ = self.env.exception_clear();
                fallback.to_owned()
            }
        }
    }
}

impl Platform for Host<'_, '_> {
    fn stopping(&mut self) -> Result<bool> {
        self.env
            .call_method(&self.platform, "isStopping", "()Z", &[])
            .and_then(|v| v.z())
            .map_err(|_| JNI_ERROR)
    }

    fn notify(&mut self, message: &str, retry: bool) -> Result<()> {
        let text = self
            .env
            .auto_local(self.env.new_string(message).map_err(|_| JNI_ERROR)?);
        self.env
            .call_method(
                &self.platform,
                "onNotice",
                "(Ljava/lang/String;Z)V",
                &[Value::Object(&text), Value::Bool(retry.into())],
            )
            .map_err(|_| JNI_ERROR)?;
        Ok(())
    }

    fn attempt(&mut self, cfg: &Profile) -> Result<Option<Failure>> {
        // Release even infrequently created JNI objects on every reconnect.
        self.env
            .with_local_frame(32, |env| -> jni::errors::Result<_> {
                Ok(Android::new(env, self.platform.clone()).run(cfg))
            })
            .map_err(|_| JNI_ERROR)?
    }
}

impl SocketControl for Host<'_, '_> {
    fn protect(&mut self, fd: i32) -> Result<()> {
        let protected = self
            .env
            .call_method(&self.platform, "protectSocket", "(I)Z", &[Value::Int(fd)])
            .and_then(|v| v.z())
            .map_err(|_| JNI_ERROR)?;
        if !protected {
            return Err("VPN: Grant VPN permission again");
        }
        Ok(())
    }
    fn check_cancelled(&mut self) -> Result<()> {
        if self.stopping()? {
            return Err("VPN: Stopped");
        }
        Ok(())
    }
}

impl Host<'_, '_> {
    fn anchors(&mut self, dir: &str) -> Result<Vec<Vec<u8>>> {
        let dir = self.env.new_string(dir).map_err(|_| JNI_ERROR)?;
        let certs = self
            .env
            .call_method(
                &self.platform,
                "trustedCertificates",
                "(Ljava/lang/String;)[[B",
                &[Value::Object(&dir)],
            )
            .and_then(|v| v.l())
            .map_err(|_| JNI_ERROR)?;
        let certs = JObjectArray::from(certs);
        let len = self.env.get_array_length(&certs).map_err(|_| JNI_ERROR)?;
        let mut roots = Vec::with_capacity(len as usize);
        for i in 0..len {
            let obj = self
                .env
                .get_object_array_element(&certs, i)
                .map_err(|_| JNI_ERROR)?;
            let bytes = self.env.auto_local(JByteArray::from(obj));
            roots.push(self.env.convert_byte_array(&bytes).map_err(|_| JNI_ERROR)?);
        }
        Ok(roots)
    }
}

struct Android<'a, 'j> {
    host: Host<'a, 'j>,
    channel: Option<Channel>,
    stage: &'static str,
    next_stop_check: Instant,
}

impl<'a, 'j> Android<'a, 'j> {
    fn new(env: &'a mut JNIEnv<'j>, platform: GlobalRef) -> Self {
        Self {
            host: Host { env, platform },
            channel: None,
            stage: "SSL",
            next_stop_check: Instant::now(),
        }
    }

    fn run(mut self, cfg: &Profile) -> Result<Option<Failure>> {
        let result = transport::run(cfg, &mut self);
        let error = result.err().map(|e| self.host.failure(self.stage, e));
        let established = self.channel.as_ref().is_some_and(Channel::established);
        if let Some(mut channel) = self.channel.take() {
            channel.close();
        }
        self.host.call("endAttempt")?;
        Ok(error.map(|message| Failure {
            message,
            established,
        }))
    }
}

impl Output for Android<'_, '_> {
    fn send(&mut self, data: &[u8]) -> Result<()> {
        self.channel
            .as_mut()
            .ok_or(JNI_ERROR)?
            .send(data, &mut self.host)
    }
    fn deliver(&mut self, data: &[u8]) -> Result<()> {
        self.channel.as_mut().ok_or(JNI_ERROR)?.deliver(data)
    }
    fn activate(&mut self, plan: Network) -> Result<()> {
        self.stage = "IP";
        let channel = self.channel.as_mut().ok_or(JNI_ERROR)?;
        let (protocol, suite) = channel.tls.as_ref().ok_or(JNI_ERROR)?.parameters()?;
        let json = serde_json::to_vec(&plan).map_err(|_| "IP: Invalid tunnel settings")?;
        let env = &mut self.host.env;
        let bytes = env.byte_array_from_slice(&json).map_err(|_| JNI_ERROR)?;
        let protocol = env.new_string(protocol).map_err(|_| JNI_ERROR)?;
        let suite = env.new_string(suite).map_err(|_| JNI_ERROR)?;
        let fd = env
            .call_method(
                &self.host.platform,
                "openTunnel",
                "([BLjava/lang/String;Ljava/lang/String;)I",
                &[
                    Value::Object(&bytes),
                    Value::Object(&protocol),
                    Value::Object(&suite),
                ],
            )
            .and_then(|v| v.i())
            .map_err(|_| JNI_ERROR)?;
        channel.activate(fd, &plan)?;
        self.stage = "SSTP_CONTROL";
        Ok(())
    }
}

impl Transport for Android<'_, '_> {
    fn connect(&mut self, host: &str, port: i32) -> Result<()> {
        self.channel = Some(Channel::connect(host, port, &mut self.host)?);
        Ok(())
    }
    fn start_tls(&mut self, cfg: &Profile) -> Result<Vec<u8>> {
        self.stage = "CERT";
        let anchors = self.host.anchors(cfg.cert_directory()?)?;
        self.stage = "SSL";
        let tls = Tls::new(cfg, anchors)?;
        let rejected = tls.rejected.clone();
        let result = self
            .channel
            .as_mut()
            .ok_or(JNI_ERROR)?
            .handshake(tls, &mut self.host);
        if let Some(cert) = rejected.get() {
            let bytes = self
                .host
                .env
                .byte_array_from_slice(cert)
                .map_err(|_| JNI_ERROR)?;
            self.host
                .env
                .call_method(
                    &self.host.platform,
                    "onUntrustedCertificate",
                    "([B)V",
                    &[Value::Object(&bytes)],
                )
                .map_err(|_| JNI_ERROR)?;
        }
        let cert = result?;
        self.stage = "SSTP_REQUEST";
        Ok(cert)
    }
    fn read_network(&mut self, buffer: &mut [u8]) -> Result<i32> {
        let now = Instant::now();
        if now >= self.next_stop_check {
            if self.host.stopping()? {
                return Ok(-2);
            }
            self.next_stop_check = now + Duration::from_millis(50);
        }
        self.channel
            .as_mut()
            .ok_or(JNI_ERROR)?
            .read(buffer, &mut self.host)
    }
}

fn input(env: &JNIEnv, raw: JByteArray) -> Result<Zeroizing<Vec<u8>>> {
    env.convert_byte_array(raw)
        .map(Zeroizing::new)
        .map_err(|_| JNI_ERROR)
}

fn report(env: &JNIEnv, result: Result<()>) -> jstring {
    match result {
        Err(message) if matches!(env.exception_check(), Ok(false)) => env
            .new_string(message)
            .map_or(std::ptr::null_mut(), |s| s.into_raw()),
        _ => std::ptr::null_mut(),
    }
}

fn json(env: &JNIEnv, value: impl Serialize) -> jbyteArray {
    let Ok(bytes) = serde_json::to_vec(&value) else {
        return std::ptr::null_mut();
    };
    env.byte_array_from_slice(&Zeroizing::new(bytes))
        .map_or(std::ptr::null_mut(), |s| s.into_raw())
}

#[no_mangle]
pub extern "system" fn Java_kittoku_osc_io_NativeClient_run(
    mut env: JNIEnv,
    _class: JObject,
    platform: JObject,
    data: JByteArray,
) -> jstring {
    let result = input(&env, data)
        .and_then(|raw| Profile::from_preferences(&raw))
        .and_then(|cfg| {
            cfg.validate()?;
            let platform = env.new_global_ref(platform).map_err(|_| JNI_ERROR)?;
            driver::supervise(
                &cfg,
                &mut Host {
                    env: &mut env,
                    platform,
                },
            )
        });
    report(&env, result)
}

#[no_mangle]
pub extern "system" fn Java_kittoku_osc_io_NativeClient_validate(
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
pub extern "system" fn Java_kittoku_osc_io_NativeClient_settings(
    env: JNIEnv,
    _class: JObject,
) -> jbyteArray {
    json(&env, crate::profile::settings())
}

#[no_mangle]
pub extern "system" fn Java_kittoku_osc_io_NativeClient_exportProfile(
    env: JNIEnv,
    _class: JObject,
    data: JByteArray,
) -> jbyteArray {
    input(&env, data)
        .and_then(|raw| Profile::from_preferences(&raw))
        .map_or(std::ptr::null_mut(), |cfg| json(&env, cfg))
}

#[no_mangle]
pub extern "system" fn Java_kittoku_osc_io_NativeClient_importProfile(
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
pub extern "system" fn Java_kittoku_osc_io_NativeClient_status(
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
pub extern "system" fn Java_kittoku_osc_io_NativeClient_traffic(
    mut env: JNIEnv,
    _class: JObject,
    elapsed_ms: jni::sys::jlong,
    ru: jni::sys::jboolean,
) -> jni::sys::jobjectArray {
    let fields = crate::traffic::display(elapsed_ms.max(0) as u64, ru != 0);
    let Ok(values) = env.new_object_array(fields.len() as i32, "java/lang/String", JObject::null())
    else {
        return std::ptr::null_mut();
    };
    for (i, field) in fields.iter().enumerate() {
        if env
            .new_string(field)
            .and_then(|s| env.set_object_array_element(&values, i as i32, s))
            .is_err()
        {
            return std::ptr::null_mut();
        }
    }
    values.into_raw()
}

#[no_mangle]
pub extern "system" fn Java_kittoku_osc_io_NativeClient_publicIp(
    env: JNIEnv,
    _class: JObject,
    data: JByteArray,
) -> jstring {
    input(&env, data)
        .ok()
        .and_then(|raw| crate::status::public_ip(&raw))
        .and_then(|ip| env.new_string(ip).ok())
        .map_or(std::ptr::null_mut(), |s| s.into_raw())
}

#[no_mangle]
pub extern "system" fn Java_kittoku_osc_io_NativeClient_updatePlan(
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
