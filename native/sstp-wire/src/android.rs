//! JNI bridge for Android VPN permissions, certificate access and lifecycle.
//! TCP, TLS, SSTP and TUN packet I/O all run on one native event loop.
use crate::wake::Signal;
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
    objects::{GlobalRef, JByteArray, JObject, JString, JValue},
    sys::jstring,
    JNIEnv,
};
use std::{sync::Arc, time::Duration};
use zeroize::Zeroizing;

const JNI_ERROR: &str = "VPN: Android I/O failed";
type Value<'a, 'b> = JValue<'a, 'b>;

struct Host<'a, 'j> {
    env: &'a mut JNIEnv<'j>,
    platform: GlobalRef,
    signal: Arc<Signal>,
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
        Ok(self.signal.stopped())
    }
    fn wait(&mut self, interval: Duration) -> Result<()> {
        self.signal.wait(interval)
    }
    fn handover(&mut self) -> Result<bool> {
        self.signal.handover()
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
                Ok(Android::new(env, self.platform.clone(), self.signal.clone()).run(cfg))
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
    fn wake_fd(&self) -> i32 {
        self.signal.fd()
    }
    fn check_cancelled(&mut self) -> Result<()> {
        if self.stopping()? {
            return Err("VPN: Stopped");
        }
        Ok(())
    }
}

impl Host<'_, '_> {
    fn anchors(&mut self, directory: &str) -> Result<rustls::RootCertStore> {
        // Release the iterator, Android certificate objects and DER arrays
        // before entering the long-lived packet loop.
        self.env
            .with_local_frame(8, |env| -> jni::errors::Result<Result<_>> {
                let dir = env.new_string(directory)?;
                let mut anchors = rustls::RootCertStore::empty();
                let custom = !directory.is_empty();
                fn iterator<'j>(
                    env: &mut JNIEnv<'j>,
                    platform: &GlobalRef,
                    method: &str,
                    arg: &JObject,
                ) -> jni::errors::Result<JObject<'j>> {
                    env.call_method(
                        platform,
                        method,
                        "(Ljava/lang/String;)Ljava/util/Iterator;",
                        &[Value::Object(arg)],
                    )?
                    .l()
                }
                let files = if custom {
                    iterator(env, &self.platform, "certificateFiles", &dir)?
                } else {
                    JObject::null()
                };
                loop {
                    if self.signal.stopped() {
                        return Ok(Err("VPN: Stopped"));
                    }
                    let uri = if custom {
                        if !env.call_method(&files, "hasNext", "()Z", &[])?.z()? {
                            break;
                        }
                        env.call_method(&files, "next", "()Ljava/lang/Object;", &[])?
                            .l()?
                    } else {
                        env.new_local_ref(&dir)?
                    };
                    let uri = env.auto_local(uri);
                    if custom && env.call_method(&uri, "isEmpty", "()Z", &[])?.z()? {
                        return Ok(Err("CERT: Invalid certificate URI"));
                    }
                    let certs = iterator(env, &self.platform, "trustedCertificates", &uri)?;
                    let certs = env.auto_local(certs);
                    while env.call_method(&certs, "hasNext", "()Z", &[])?.z()? {
                        let next = env
                            .call_method(&certs, "next", "()Ljava/lang/Object;", &[])?
                            .l()?;
                        let cert = env.auto_local(next);
                        let raw = env.call_method(&cert, "getEncoded", "()[B", &[])?.l()?;
                        let bytes = env.auto_local(JByteArray::from(raw));
                        if let Err(e) =
                            Tls::add_root(&mut anchors, env.convert_byte_array(&bytes)?, custom)
                        {
                            return Ok(Err(e));
                        }
                    }
                    if !custom {
                        break;
                    }
                }
                Ok(Ok(anchors))
            })
            .map_err(|_| JNI_ERROR)?
    }
}

struct Android<'a, 'j> {
    host: Host<'a, 'j>,
    channel: Option<Channel>,
    stage: &'static str,
}

impl<'a, 'j> Android<'a, 'j> {
    fn new(env: &'a mut JNIEnv<'j>, platform: GlobalRef, signal: Arc<Signal>) -> Self {
        Self {
            host: Host {
                env,
                platform,
                signal,
            },
            channel: None,
            stage: "SSL",
        }
    }

    fn run(mut self, cfg: &Profile) -> Result<Option<Failure>> {
        let result = transport::run(cfg, &mut self);
        let error = result.err().map(|e| self.host.failure(self.stage, e));
        let summary = self.channel.as_ref().and_then(Channel::diagnostic);
        if let Some(mut channel) = self.channel.take() {
            channel.close();
        }
        self.host.call("endAttempt")?;
        Ok(error.map(|message| Failure {
            established: summary.is_some(),
            message: match summary {
                Some(stats) => format!("{message} · {stats}"),
                None => message,
            },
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
        let fd = crate::android_link::open(
            self.host.env,
            self.host.platform.as_obj(),
            &plan,
            protocol,
            suite,
        )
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
        let tls = Tls::with_anchors(cfg, anchors)?;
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
    fn read_network(&mut self, buffer: &mut [u8], timeout: Duration) -> Result<i32> {
        if self.host.stopping()? {
            return Ok(-2);
        }
        self.channel
            .as_mut()
            .ok_or(JNI_ERROR)?
            .read(buffer, &mut self.host, timeout)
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

#[cfg(not(target_os = "android"))]
#[path = "host.rs"]
mod host;

fn supervise(env: &mut JNIEnv, platform: JObject, cfg: Profile) -> Result<()> {
    cfg.validate()?;
    let platform = env.new_global_ref(platform).map_err(|_| JNI_ERROR)?;
    let signal = Signal::register()?;
    env.call_method(&platform, "onControl", "(J)V", &[Value::Long(signal.id)])
        .map_err(|_| JNI_ERROR)?;
    driver::supervise(
        &cfg,
        &mut Host {
            env,
            platform,
            signal,
        },
    )
}

#[no_mangle]
pub extern "system" fn Java_kittoku_osc_io_NativeClient_run(
    mut env: JNIEnv,
    _: JObject,
    platform: JObject,
    prefs: JObject,
) -> jstring {
    // Drop all temporary Map and String references before entering the long-lived loop.
    let result = env
        .with_local_frame(32, |env| crate::prefs::Prefs::read(env, &prefs)?.profile())
        .map_err(|_| JNI_ERROR)
        .and_then(|cfg| supervise(&mut env, platform, cfg));
    report(&env, result)
}

#[no_mangle]
pub extern "system" fn Java_kittoku_osc_io_NativeClient_bindExit(
    _env: JNIEnv,
    _class: JObject,
    previous: i64,
    addresses: i32,
    defaults: i32,
) -> i64 {
    crate::exit::EXIT.lock().map_or(0, |mut lookup| {
        lookup.bind(previous, addresses as u8, defaults as u8)
    })
}

#[no_mangle]
pub extern "system" fn Java_kittoku_osc_io_NativeClient_exitValue(
    mut env: JNIEnv,
    _class: JObject,
    platform: JObject,
    id: i64,
    now: i64,
) -> jstring {
    use crate::exit::{Step, EXIT, LIMIT};
    let step = EXIT.lock().map(|mut lookup| lookup.poll(id, now));
    let text = match step {
        Ok(Step::Show(text)) => text,
        Ok(Step::Fetch(url)) => {
            // Release the mutex before Android starts the network worker.
            let started = env.new_string(url).and_then(|url| {
                env.call_method(
                    platform,
                    "fetch",
                    "(Ljava/lang/String;I)V",
                    &[Value::Object(&url), Value::Int(LIMIT)],
                )
            });
            if started.is_err() {
                return std::ptr::null_mut();
            }
            "…".into()
        }
        Err(_) => "—".into(),
    };
    env.new_string(text)
        .map_or(std::ptr::null_mut(), |s| s.into_raw())
}

#[no_mangle]
pub extern "system" fn Java_kittoku_osc_io_NativeClient_finishExit(
    env: JNIEnv,
    _class: JObject,
    id: i64,
    now: i64,
    data: JByteArray,
) {
    let body = if data.is_null() {
        None
    } else {
        input(&env, data).ok()
    };
    if let Ok(mut lookup) = crate::exit::EXIT.lock() {
        lookup.complete(id, now, body.as_ref().map_or(&[], |s| s.as_slice()));
    }
}

// Android Tile.STATE_UNAVAILABLE, INACTIVE, ACTIVE. A running VPN must
// remain stoppable even if the user has edited the stored profile.
#[no_mangle]
pub extern "system" fn Java_kittoku_osc_io_NativeClient_tileState(
    mut env: JNIEnv,
    _: JObject,
    prefs: JObject,
    prepared: jni::sys::jboolean,
) -> i32 {
    let result = (|| -> jni::errors::Result<i32> {
        let mut store = crate::prefs::Prefs::read(&mut env, &prefs)?;
        if store.flag("ROOT_STATE", false)? {
            return Ok(2);
        }
        if prepared == 0 {
            return Ok(0);
        }
        Ok(i32::from(store.profile()?.validate().is_ok()))
    })();
    crate::prefs::checked(&mut env, result)
}
