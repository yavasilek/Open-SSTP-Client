//! One JNI call owns one session. There are no native handles stored in Java.
//! Each direction has a separate scratch array, reused for every packet.
use crate::{
    config::{Network, Profile},
    session::Output,
    transport::{self, Transport, Uplink},
    tunnel::Tunnel,
    Result,
};
use jni::{
    objects::{JByteArray, JObject, JValue},
    sys::{jboolean, jbyteArray, jint, jstring},
    JNIEnv,
};
use zeroize::Zeroizing;

const JNI_ERROR: &str = "VPN: Android I/O failed";
type Value<'a, 'b> = JValue<'a, 'b>;

struct Android<'a, 'local> {
    env: &'a mut JNIEnv<'local>,
    platform: JObject<'local>,
    scratch: JByteArray<'local>,
    tunnel: Option<Tunnel>,
}

impl<'a, 'local> Android<'a, 'local> {
    fn new(env: &'a mut JNIEnv<'local>, platform: JObject<'local>) -> Result<Self> {
        let scratch = env
            .new_byte_array(transport::IO_SIZE as jint)
            .map_err(|_| JNI_ERROR)?;
        Ok(Self {
            env,
            platform,
            scratch,
            tunnel: None,
        })
    }

    fn read(&mut self, method: &str, buffer: &mut [u8]) -> Result<i32> {
        let args = [
            Value::Object(&self.scratch),
            Value::Int(buffer.len() as i32),
        ];
        let n = self
            .env
            .call_method(&self.platform, method, "([BI)I", &args)
            .and_then(|v| v.i())
            .map_err(|_| JNI_ERROR)?;
        if n > 0 {
            let data = buffer.get_mut(..n as usize).ok_or(JNI_ERROR)?;
            self.env
                .get_byte_array_region(&self.scratch, 0, bytemuck::cast_slice_mut(data))
                .map_err(|_| JNI_ERROR)?;
        }
        Ok(n)
    }

    fn write(&mut self, method: &str, data: &[u8]) -> Result<()> {
        if data.len() > transport::IO_SIZE {
            return Err("OUTGOING: ERR_INVALID_PACKET_SIZE");
        }
        self.env
            .set_byte_array_region(&self.scratch, 0, bytemuck::cast_slice(data))
            .map_err(|_| JNI_ERROR)?;
        let args = [Value::Object(&self.scratch), Value::Int(data.len() as i32)];
        self.env
            .call_method(&self.platform, method, "([BI)V", &args)
            .map_err(|_| JNI_ERROR)?;
        Ok(())
    }
}

impl Output for Android<'_, '_> {
    fn send(&mut self, data: &[u8]) -> Result<()> {
        self.write("writeNetwork", data)
    }
    fn deliver(&mut self, data: &[u8]) -> Result<()> {
        self.tunnel.as_mut().ok_or(JNI_ERROR)?.write(data)
    }
    fn activate(&mut self, plan: Network) -> Result<()> {
        let json = serde_json::to_vec(&plan).map_err(|_| "IP: Invalid tunnel settings")?;
        let bytes = self
            .env
            .byte_array_from_slice(&json)
            .map_err(|_| JNI_ERROR)?;
        let fd = self
            .env
            .call_method(
                &self.platform,
                "openTunnel",
                "([B)I",
                &[Value::Object(&bytes)],
            )
            .and_then(|v| v.i())
            .map_err(|_| JNI_ERROR)?;
        self.tunnel = Some(Tunnel::duplicate(fd)?);
        Ok(())
    }
}

impl Transport for Android<'_, '_> {
    fn connect(&mut self, host: &str, port: i32) -> Result<()> {
        let name = self.env.new_string(host).map_err(|_| JNI_ERROR)?;
        self.env
            .call_method(
                &self.platform,
                "connectSocket",
                "(Ljava/lang/String;I)V",
                &[Value::Object(&name), Value::Int(port)],
            )
            .map_err(|_| JNI_ERROR)?;
        Ok(())
    }
    fn start_tls(&mut self, host: &str, port: i32) -> Result<Vec<u8>> {
        let name = self.env.new_string(host).map_err(|_| JNI_ERROR)?;
        let cert = self
            .env
            .call_method(
                &self.platform,
                "startTls",
                "(Ljava/lang/String;I)[B",
                &[Value::Object(&name), Value::Int(port)],
            )
            .and_then(|v| v.l())
            .map_err(|_| JNI_ERROR)?;
        self.env
            .convert_byte_array(JByteArray::from(cert))
            .map_err(|_| JNI_ERROR)
    }
    fn read_network(&mut self, buffer: &mut [u8]) -> Result<i32> {
        self.read("readNetwork", buffer)
    }
}

impl Uplink for Android<'_, '_> {
    fn read_tun(&mut self, buffer: &mut [u8]) -> Result<i32> {
        loop {
            if self
                .env
                .call_method(&self.platform, "isStopping", "()Z", &[])
                .and_then(|v| v.z())
                .map_err(|_| JNI_ERROR)?
            {
                return Ok(-2);
            }
            if let Some(n) = self.tunnel.as_mut().ok_or(JNI_ERROR)?.read(buffer)? {
                return Ok(n);
            }
        }
    }
    fn send_ip(&mut self, packet: &[u8]) -> Result<()> {
        self.write("writeNetwork", packet)
    }
}

fn profile(env: &JNIEnv, raw: JByteArray) -> Result<Profile> {
    let bytes = Zeroizing::new(env.convert_byte_array(raw).map_err(|_| JNI_ERROR)?);
    Profile::parse(&bytes)
}

// Keep any Java exception pending so the service can identify the platform
// operation and exception type. Protocol errors only contain fixed messages.
fn report(env: &mut JNIEnv, result: Result<()>) -> jstring {
    match result {
        Err(message) if matches!(env.exception_check(), Ok(false)) => env
            .new_string(message)
            .map_or(std::ptr::null_mut(), |s| s.into_raw()),
        _ => std::ptr::null_mut(),
    }
}

#[no_mangle]
pub extern "system" fn Java_kittoku_osc_io_NativeClient_run<'local>(
    mut env: JNIEnv<'local>,
    _class: JObject,
    platform: JObject<'local>,
    data: JByteArray,
) -> jstring {
    let result = profile(&env, data).and_then(|cfg| {
        let mut io = Android::new(&mut env, platform)?;
        transport::run(&cfg, &mut io)
    });
    report(&mut env, result)
}

#[no_mangle]
pub extern "system" fn Java_kittoku_osc_io_NativeClient_pump<'local>(
    mut env: JNIEnv<'local>,
    _class: JObject,
    platform: JObject<'local>,
    fd: jint,
    mtu: jint,
    v4: jboolean,
    v6: jboolean,
) -> jstring {
    let result = Android::new(&mut env, platform).and_then(|mut io| {
        io.tunnel = Some(Tunnel::duplicate(fd)?);
        transport::pump(&mut io, mtu, v4 != 0, v6 != 0)
    });
    report(&mut env, result)
}

#[no_mangle]
pub extern "system" fn Java_kittoku_osc_io_NativeClient_validate(
    mut env: JNIEnv,
    _class: JObject,
    data: JByteArray,
) -> jstring {
    let result = profile(&env, data).and_then(|cfg| cfg.validate());
    report(&mut env, result)
}

#[no_mangle]
pub extern "system" fn Java_kittoku_osc_io_NativeClient_normalize(
    env: JNIEnv,
    _class: JObject,
    data: JByteArray,
) -> jbyteArray {
    let Ok(cfg) = profile(&env, data) else {
        return std::ptr::null_mut();
    };
    let Ok(json) = serde_json::to_vec(&cfg) else {
        return std::ptr::null_mut();
    };
    env.byte_array_from_slice(&Zeroizing::new(json))
        .map_or(std::ptr::null_mut(), |s| s.into_raw())
}
