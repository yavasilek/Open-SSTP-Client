//! One Android service dispatches one blocking run. Rust owns the attempts,
//! uplink thread and both duplicated TUN descriptors. No native pointers are
//! exposed to Android, and each attached thread has its own JNIEnv and buffer.
use crate::{
    config::{Network, Profile},
    driver::{self, Failure, Platform},
    session::Output,
    tls,
    transport::{self, Transport, Uplink},
    tunnel::Tunnel,
    Result,
};
use jni::{
    objects::{GlobalRef, JByteArray, JObject, JString, JValue},
    sys::{jbyteArray, jint, jstring},
    JNIEnv,
};
use serde::Serialize;
use std::{
    sync::{
        atomic::{AtomicBool, Ordering},
        Arc,
    },
    thread::{self, JoinHandle},
};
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
                Ok(Android::new(env, self.platform.clone()).and_then(|mut io| io.run(cfg)))
            })
            .map_err(|_| JNI_ERROR)?
    }
}

struct Android<'a, 'j> {
    host: Host<'a, 'j>,
    scratch: JByteArray<'j>,
    tunnel: Option<Tunnel>,
    stage: &'static str,
    stop: Arc<AtomicBool>,
    worker: Option<JoinHandle<Option<String>>>,
}

impl<'a, 'j> Android<'a, 'j> {
    fn new(env: &'a mut JNIEnv<'j>, platform: GlobalRef) -> Result<Self> {
        let scratch = env
            .new_byte_array(transport::IO_SIZE as jint)
            .map_err(|_| JNI_ERROR)?;
        Ok(Self {
            host: Host { env, platform },
            scratch,
            tunnel: None,
            stage: "SSL",
            stop: Arc::default(),
            worker: None,
        })
    }

    fn run(&mut self, cfg: &Profile) -> Result<Option<Failure>> {
        let result = transport::run(cfg, self);
        self.stop.store(true, Ordering::Release);
        let error = result.err().map(|e| self.host.failure(self.stage, e));
        // Wake a blocked SSL writer before joining. Keep the platform fd alive
        // until the worker has released its duplicate, even on exceptions.
        let closed = self.host.call("closeSocket");
        let established = self.worker.is_some();
        let uplink = self.worker.take().and_then(|t| {
            t.join()
                .unwrap_or_else(|_| Some("OUTGOING: Worker failed".into()))
        });
        closed?;
        self.tunnel.take();
        self.host.call("endAttempt")?;
        Ok(uplink.or(error).map(|message| Failure {
            message,
            established,
        }))
    }

    fn launch_uplink(&mut self, fd: i32, plan: Network) -> Result<()> {
        let tunnel = Tunnel::duplicate(fd)?;
        let vm = self.host.env.get_java_vm().map_err(|_| JNI_ERROR)?;
        let platform = self.host.platform.clone();
        let stop = self.stop.clone();
        let mtu = i32::from(plan.mtu);
        let ipv4 = plan.addresses.iter().any(|(ip, _)| ip.is_ipv4());
        let ipv6 = plan.addresses.iter().any(|(ip, _)| ip.is_ipv6());
        let worker = thread::Builder::new()
            .name("SSTP-uplink".into())
            .spawn(move || {
                let Ok(mut env) = vm.attach_current_thread() else {
                    return Some(JNI_ERROR.into());
                };
                let result = Android::new(&mut env, platform.clone()).and_then(|mut io| {
                    io.tunnel = Some(tunnel);
                    io.stop = stop.clone();
                    transport::pump(&mut io, mtu, ipv4, ipv6)
                });
                let mut host = Host {
                    env: &mut env,
                    platform,
                };
                let failure = result.err().map(|e| host.failure("OUTGOING", e));
                if stop.load(Ordering::Acquire) {
                    return None;
                }
                // Interrupt the reader and preserve the original uplink error.
                let _ = host.call("closeSocket");
                failure
            })
            .map_err(|_| "OUTGOING: Cannot start worker")?;
        self.worker = Some(worker);
        Ok(())
    }

    fn write(&mut self, data: &[u8]) -> Result<()> {
        if data.len() > transport::IO_SIZE {
            return Err("OUTGOING: ERR_INVALID_PACKET_SIZE");
        }
        self.host
            .env
            .set_byte_array_region(&self.scratch, 0, bytemuck::cast_slice(data))
            .map_err(|_| JNI_ERROR)?;
        self.host
            .env
            .call_method(
                &self.host.platform,
                "writeNetwork",
                "([BI)V",
                &[Value::Object(&self.scratch), Value::Int(data.len() as i32)],
            )
            .map_err(|_| JNI_ERROR)?;
        Ok(())
    }

    fn bytes(&mut self, method: &str, signature: &str, args: &[Value]) -> Result<Vec<u8>> {
        let bytes = self
            .host
            .env
            .call_method(&self.host.platform, method, signature, args)
            .and_then(|v| v.l())
            .map_err(|_| JNI_ERROR)?;
        self.host
            .env
            .convert_byte_array(JByteArray::from(bytes))
            .map_err(|_| JNI_ERROR)
    }
}

impl Output for Android<'_, '_> {
    fn send(&mut self, data: &[u8]) -> Result<()> {
        self.write(data)
    }
    fn deliver(&mut self, data: &[u8]) -> Result<()> {
        self.tunnel.as_mut().ok_or(JNI_ERROR)?.write(data)
    }
    fn activate(&mut self, plan: Network) -> Result<()> {
        self.stage = "IP";
        let json = serde_json::to_vec(&plan).map_err(|_| "IP: Invalid tunnel settings")?;
        let bytes = self
            .host
            .env
            .byte_array_from_slice(&json)
            .map_err(|_| JNI_ERROR)?;
        let fd = self
            .host
            .env
            .call_method(
                &self.host.platform,
                "openTunnel",
                "([B)I",
                &[Value::Object(&bytes)],
            )
            .and_then(|v| v.i())
            .map_err(|_| JNI_ERROR)?;
        self.tunnel = Some(Tunnel::duplicate(fd)?);
        self.launch_uplink(fd, plan)?;
        self.stage = "SSTP_CONTROL";
        Ok(())
    }
}

impl Transport for Android<'_, '_> {
    fn connect(&mut self, host: &str, port: i32) -> Result<()> {
        let name = self.host.env.new_string(host).map_err(|_| JNI_ERROR)?;
        self.host
            .env
            .call_method(
                &self.host.platform,
                "connectSocket",
                "(Ljava/lang/String;III)V",
                &[
                    Value::Object(&name),
                    Value::Int(port),
                    Value::Int(tls::CONNECT_MS),
                    Value::Int(tls::READ_MS),
                ],
            )
            .map_err(|_| JNI_ERROR)?;
        Ok(())
    }

    fn start_tls(&mut self, cfg: &Profile) -> Result<Vec<u8>> {
        let name = self
            .host
            .env
            .new_string(cfg.host())
            .map_err(|_| JNI_ERROR)?;
        let dir = self
            .host
            .env
            .new_string(cfg.cert_directory()?)
            .map_err(|_| JNI_ERROR)?;
        let supported = self.bytes(
            "prepareTls",
            "(Ljava/lang/String;ILjava/lang/String;)[B",
            &[
                Value::Object(&name),
                Value::Int(cfg.int("SSL_PORT")),
                Value::Object(&dir),
            ],
        )?;
        let json = serde_json::to_vec(&cfg.tls_plan(&supported)?).map_err(|_| JNI_ERROR)?;
        let plan = self
            .host
            .env
            .byte_array_from_slice(&json)
            .map_err(|_| JNI_ERROR)?;
        let cert = self.bytes("startTls", "([B)[B", &[Value::Object(&plan)])?;
        self.stage = "SSTP_REQUEST";
        Ok(cert)
    }

    fn read_network(&mut self, buffer: &mut [u8]) -> Result<i32> {
        if self.host.stopping()? {
            self.stop.store(true, Ordering::Release);
            return Ok(-2);
        }
        if self.worker.as_ref().is_some_and(JoinHandle::is_finished) {
            return Err("OUTGOING: Worker stopped");
        }
        let n = self
            .host
            .env
            .call_method(
                &self.host.platform,
                "readNetwork",
                "([BI)I",
                &[
                    Value::Object(&self.scratch),
                    Value::Int(buffer.len() as i32),
                ],
            )
            .and_then(|v| v.i())
            .map_err(|_| JNI_ERROR)?;
        if n > 0 {
            let data = buffer.get_mut(..n as usize).ok_or(JNI_ERROR)?;
            self.host
                .env
                .get_byte_array_region(&self.scratch, 0, bytemuck::cast_slice_mut(data))
                .map_err(|_| JNI_ERROR)?;
        }
        Ok(n)
    }
}

impl Uplink for Android<'_, '_> {
    fn read_tun(&mut self, buffer: &mut [u8]) -> Result<i32> {
        while !self.stop.load(Ordering::Acquire) {
            if let Some(n) = self.tunnel.as_mut().ok_or(JNI_ERROR)?.read(buffer)? {
                return Ok(n);
            }
        }
        Ok(-2)
    }
    fn send_ip(&mut self, packet: &[u8]) -> Result<()> {
        if self.stop.load(Ordering::Acquire) {
            return Ok(());
        }
        self.write(packet)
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
    sdk: jint,
) -> jstring {
    let result = input(&env, data)
        .and_then(|raw| Profile::from_preferences(&raw))
        .and_then(|cfg| {
            cfg.validate_android(sdk)?;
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
    sdk: jint,
) -> jstring {
    let result = input(&env, data)
        .and_then(|raw| Profile::from_preferences(&raw))
        .and_then(|cfg| cfg.validate_android(sdk));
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
