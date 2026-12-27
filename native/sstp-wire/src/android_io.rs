//! Android opens a connection on the specified Network (DNS included). Rust
//! applies the HTTP policy and enforces limits even without a Content-Length.
use crate::prefs::{checked, text};
use jni::{
    errors::Result,
    objects::{JObject, JString, JValue as V},
    sys::{jboolean, jbyteArray},
    JNIEnv,
};
use std::{fs::File, io::Write};
use zeroize::Zeroizing;

pub const CHUNK: usize = 16384;
const MAX_PROFILE: usize = 16 * 1024 * 1024;

fn copy(
    env: &mut JNIEnv,
    input: &JObject,
    path: &str,
    limit: usize,
) -> Result<Option<Zeroizing<Vec<u8>>>> {
    let mut memory = Zeroizing::new(Vec::new());
    let mut file = if path.is_empty() {
        None
    } else {
        let Ok(file) = File::create(path) else {
            return Ok(None);
        };
        Some(file)
    };
    let chunk = CHUNK.min(limit.saturating_add(1));
    let buffer = env.new_byte_array(chunk as i32)?;
    let mut buf = Zeroizing::new(vec![0i8; chunk]);
    let mut remaining = limit;
    let thread = env
        .call_static_method(
            "java/lang/Thread",
            "currentThread",
            "()Ljava/lang/Thread;",
            &[],
        )?
        .l()?;
    loop {
        if env.call_method(&thread, "isInterrupted", "()Z", &[])?.z()? {
            return Ok(None);
        }
        let n = env
            .call_method(input, "read", "([B)I", &[V::Object(&buffer)])?
            .i()?;
        if n == -1 {
            break;
        }
        if n <= 0 || n as usize > remaining || n as usize > chunk {
            return Ok(None);
        }
        let n = n as usize;
        remaining -= n;
        env.get_byte_array_region(&buffer, 0, &mut buf[..n])?;
        // JNI jbyte is i8. This immutable view has the same alignment and
        // length, and every i8 bit pattern is a valid u8.
        let bytes = unsafe { std::slice::from_raw_parts(buf.as_ptr().cast::<u8>(), n) };
        if let Some(f) = file.as_mut() {
            if f.write_all(bytes).is_err() {
                return Ok(None);
            }
        } else {
            memory.extend_from_slice(bytes);
        }
    }
    if file.is_some() && remaining == limit {
        return Ok(None);
    }
    Ok(Some(memory))
}

pub fn profile(env: &mut JNIEnv, input: &JObject) -> Result<Option<Zeroizing<Vec<u8>>>> {
    copy(env, input, "", MAX_PROFILE)
}

fn array(env: &JNIEnv, data: Option<Zeroizing<Vec<u8>>>) -> Result<jbyteArray> {
    match data {
        Some(bytes) => Ok(env.byte_array_from_slice(&bytes)?.into_raw()),
        None => Ok(std::ptr::null_mut()),
    }
}

#[cfg(not(target_os = "android"))]
#[no_mangle]
pub extern "system" fn Java_kittoku_osc_io_TestClient_readProfile(
    mut env: JNIEnv,
    _: JObject,
    input: JObject,
) -> jbyteArray {
    let result = profile(&mut env, &input).and_then(|data| array(&env, data));
    checked(&mut env, result)
}

#[no_mangle]
pub extern "system" fn Java_kittoku_osc_io_NativeClient_receive(
    mut env: JNIEnv,
    _: JObject,
    conn: JObject,
    version: JString,
    vpn: jboolean,
    path: JString,
    limit: i32,
) -> jbyteArray {
    let result = (|| -> Result<jbyteArray> {
        let path = text(&mut env, path.into())?;
        if limit <= 0 || (vpn != 0 && !path.is_empty()) {
            return Ok(std::ptr::null_mut());
        }
        let (connect, read) = if vpn != 0 {
            (5000, 5000)
        } else {
            (12000, 20000)
        };
        env.call_method(&conn, "setConnectTimeout", "(I)V", &[V::Int(connect)])?;
        env.call_method(&conn, "setReadTimeout", "(I)V", &[V::Int(read)])?;
        for setter in ["setInstanceFollowRedirects", "setUseCaches"] {
            env.call_method(&conn, setter, "(Z)V", &[V::Bool(0)])?;
        }
        if vpn == 0 {
            let header = env.new_string("User-Agent")?;
            let version = text(&mut env, version.into())?;
            let agent = env.new_string(format!("Open-SSTP-Client-Rust/{version}"))?;
            env.call_method(
                &conn,
                "setRequestProperty",
                "(Ljava/lang/String;Ljava/lang/String;)V",
                &[V::Object(&header), V::Object(&agent)],
            )?;
        }
        if env.call_method(&conn, "getResponseCode", "()I", &[])?.i()? != 200
            || env
                .call_method(&conn, "getContentLength", "()I", &[])?
                .i()?
                > limit
        {
            return Ok(std::ptr::null_mut());
        }
        let input = env
            .call_method(&conn, "getInputStream", "()Ljava/io/InputStream;", &[])?
            .l()?;
        let result = copy(&mut env, &input, &path, limit as usize);
        // The surrounding Android finally block disconnects on any exception.
        if !env.exception_check()? {
            env.call_method(input, "close", "()V", &[])?;
        }
        array(&env, result?)
    })();
    checked(&mut env, result)
}
