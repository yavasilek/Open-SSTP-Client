//! Apply the negotiated plan once. No intermediate Kotlin tunnel config,
//! duplicated route parser or DNS lookup for peer-supplied addresses.
use crate::{
    config::Network,
    exit::{EXIT, V4, V6},
    prefs::{apply, checked, text},
    status::Link,
};
use jni::{
    errors::Result,
    objects::{JByteArray, JObject, JObjectArray, JValue as V},
    JNIEnv,
};
use serde_json::json;
use std::net::IpAddr;

pub fn open(
    env: &mut JNIEnv,
    platform: &JObject,
    plan: &Network,
    protocol: &str,
    suite: String,
) -> Result<i32> {
    let builder = env
        .call_method(
            platform,
            "newTunnel",
            "()Landroid/net/VpnService$Builder;",
            &[],
        )?
        .l()?;
    let mut link = Link {
        ru: false,
        protocol: protocol.into(),
        suite,
        addresses: plan
            .addresses
            .iter()
            .map(|(ip, _)| ip.to_string())
            .collect(),
        routes: plan
            .routes
            .iter()
            .map(|(ip, bits)| format!("{ip}/{bits}"))
            .collect(),
        dns: plan.dns.clone(),
        allow: plan.apps.as_ref().map(|a| a.allow),
        apps: vec![],
    };
    for (ip, bits) in &plan.addresses {
        prefix(env, &builder, "addAddress", *ip, *bits)?;
    }
    for ip in &plan.dns {
        let ip = inet_address(env, numeric(ip)?)?;
        let ip = env.auto_local(ip);
        let result = env
            .call_method(
                &builder,
                "addDnsServer",
                "(Ljava/net/InetAddress;)Landroid/net/VpnService$Builder;",
                &[V::Object(&ip)],
            )?
            .l()?;
        env.delete_local_ref(result)?;
    }
    for (ip, bits) in &plan.routes {
        prefix(env, &builder, "addRoute", numeric(ip)?, *bits)?;
    }
    if let Some(rules) = &plan.apps {
        for package in &rules.packages {
            let package = env.auto_local(env.new_string(package)?);
            let label = env
                .call_method(
                    platform,
                    "addApplication",
                    "(Landroid/net/VpnService$Builder;Ljava/lang/String;Z)Ljava/lang/String;",
                    &[
                        V::Object(&builder),
                        V::Object(&package),
                        V::Bool(rules.allow.into()),
                    ],
                )?
                .l()?;
            if !label.is_null() {
                let s = env.auto_local(jni::objects::JString::from(label));
                link.apps.push(env.get_string(&s)?.into());
            }
        }
    }
    env.call_method(
        &builder,
        "setMtu",
        "(I)Landroid/net/VpnService$Builder;",
        &[V::Int(plan.mtu.into())],
    )?;
    env.call_method(
        &builder,
        "setBlocking",
        "(Z)Landroid/net/VpnService$Builder;",
        &[V::Bool(0)],
    )?;
    let data = serde_json::to_vec(&link).map_err(|_| jni::errors::Error::NullPtr("link"))?;
    let bytes = env.byte_array_from_slice(&data)?;
    env.call_method(
        platform,
        "openTunnel",
        "(Landroid/net/VpnService$Builder;[B)I",
        &[V::Object(&builder), V::Object(&bytes)],
    )?
    .i()
}

fn numeric(ip: &str) -> Result<IpAddr> {
    ip.parse()
        .map_err(|_| jni::errors::Error::NullPtr("non-numeric address"))
}

// Pass octets to the InetAddress overloads. This avoids DNS resolution and
// requires no Android-specific string parser in the host JVM.
fn inet_address<'j>(env: &mut JNIEnv<'j>, ip: IpAddr) -> Result<JObject<'j>> {
    let raw = match ip {
        IpAddr::V4(v4) => env.byte_array_from_slice(&v4.octets())?,
        IpAddr::V6(v6) => env.byte_array_from_slice(&v6.octets())?,
    };
    let raw = env.auto_local(raw);
    env.call_static_method(
        "java/net/InetAddress",
        "getByAddress",
        "([B)Ljava/net/InetAddress;",
        &[V::Object(&raw)],
    )?
    .l()
}

fn prefix(env: &mut JNIEnv, builder: &JObject, method: &str, ip: IpAddr, bits: u8) -> Result<()> {
    let ip = inet_address(env, ip)?;
    let ip = env.auto_local(ip);
    let result = env
        .call_method(
            builder,
            method,
            "(Ljava/net/InetAddress;I)Landroid/net/VpnService$Builder;",
            &[V::Object(&ip), V::Int(bits.into())],
        )?
        .l()?;
    env.delete_local_ref(result)
}

fn list(
    env: &mut JNIEnv,
    props: &JObject,
    method: &str,
    mut visit: impl FnMut(&mut JNIEnv, &JObject) -> Result<()>,
) -> Result<()> {
    let list = env
        .call_method(props, method, "()Ljava/util/List;", &[])?
        .l()?;
    let items = JObjectArray::from(
        env.call_method(list, "toArray", "()[Ljava/lang/Object;", &[])?
            .l()?,
    );
    for i in 0..env.get_array_length(&items)? {
        env.with_local_frame(12, |env| {
            let item = env.get_object_array_element(&items, i)?;
            visit(env, &item)
        })?;
    }
    Ok(())
}

fn string_method(env: &mut JNIEnv, obj: &JObject, method: &str) -> Result<String> {
    let s = env
        .call_method(obj, method, "()Ljava/lang/String;", &[])?
        .l()?;
    text(env, s)
}

fn ip(env: &mut JNIEnv, obj: &JObject) -> Result<String> {
    let addr = env
        .call_method(obj, "getAddress", "()Ljava/net/InetAddress;", &[])?
        .l()?;
    string_method(env, &addr, "getHostAddress")
}
fn address(s: &str) -> Option<IpAddr> {
    s.split('%').next()?.parse().ok()
}
fn family(s: &str) -> u8 {
    match address(s) {
        Some(IpAddr::V4(_)) => V4,
        Some(IpAddr::V6(_)) => V6,
        None => 0,
    }
}
fn matches_tunnel(assigned: &[String], live: &[String]) -> bool {
    assigned
        .iter()
        .filter_map(|s| address(s))
        .any(|a| live.iter().any(|s| address(s) == Some(a)))
}

fn update(
    env: &mut JNIEnv,
    prefs: &JObject,
    data: JByteArray,
    props: &JObject,
    prev: i64,
    ru: bool,
) -> Result<i64> {
    let mut link: Link = serde_json::from_slice(&env.convert_byte_array(data)?)
        .map_err(|_| jni::errors::Error::NullPtr("link"))?;
    link.ru = ru;
    let mut id = 0;
    if !props.is_null() {
        let mut live = Vec::new();
        list(env, props, "getLinkAddresses", |env, item| {
            live.push(ip(env, item)?);
            Ok(())
        })?;
        if !matches_tunnel(&link.addresses, &live) {
            return Ok(-1);
        }
        let families = live.iter().fold(0, |mask, ip| mask | family(ip));
        link.addresses = live;
        link.dns.clear();
        list(env, props, "getDnsServers", |env, item| {
            link.dns.push(string_method(env, item, "getHostAddress")?);
            Ok(())
        })?;
        let mut defaults = 0;
        link.routes.clear();
        list(env, props, "getRoutes", |env, item| {
            link.routes.push(string_method(env, item, "toString")?);
            if env.call_method(item, "isDefaultRoute", "()Z", &[])?.z()? {
                let dest = env
                    .call_method(item, "getDestination", "()Landroid/net/IpPrefix;", &[])?
                    .l()?;
                defaults |= family(&ip(env, &dest)?);
            }
            Ok(())
        })?;
        if let Ok(mut probe) = EXIT.lock() {
            id = probe.bind(prev, families, defaults);
        }
    }
    apply(
        env,
        prefs,
        &json!({"TUNNEL_ESTABLISHED":true,"HOME_STATUS":crate::status::format(link)}),
    )?;
    Ok(id)
}

#[no_mangle]
pub extern "system" fn Java_kittoku_osc_io_NativeClient_link(
    mut env: JNIEnv,
    _: JObject,
    prefs: JObject,
    data: JByteArray,
    props: JObject,
    prev: i64,
    ru: jni::sys::jboolean,
) -> i64 {
    let result = update(&mut env, &prefs, data, &props, prev, ru != 0);
    checked(&mut env, result)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn match_only_tunnel_addresses_including_android_zone_ids() {
        let assigned = vec!["fe80::1".to_owned(), "10.0.0.2".into()];
        assert!(matches_tunnel(
            &assigned,
            &["fe80:0:0:0:0:0:0:1%tun0".into()]
        ));
        assert!(matches_tunnel(&assigned, &["10.0.0.2".into()]));
        assert!(!matches_tunnel(&assigned, &["10.0.0.3".into()]));
        assert!(!matches_tunnel(&["oops".into()], &["oops".into()]));
    }
}
