#![cfg_attr(target_os = "android", no_std)]

use core::ffi::c_void;

// The two JNI functions use only checked integer operations. Avoid linking
// the entire Rust runtime into each Android ABI for the panic path.
#[cfg(target_os = "android")]
#[panic_handler]
fn panic(_: &core::panic::PanicInfo<'_>) -> ! {
    extern "C" {
        fn abort() -> !;
    }
    // SAFETY: Android's libc provides abort(), which takes no arguments.
    unsafe { abort() }
}

const SSTP_DATA: u16 = 0x1000;
const SSTP_CONTROL: u16 = 0x1001;
const PPP_HDLC: u16 = 0xff03;
const PPP_IPV4: u16 = 0x0021;
const PPP_IPV6: u16 = 0x0057;
const PREFIX_LENGTH: u16 = 8;

fn incoming_length(header: u32) -> i32 {
    let packet_type = (header >> 16) as u16;
    let length = header as u16;
    if !matches!(packet_type, SSTP_DATA | SSTP_CONTROL) {
        return -2;
    }
    if length < PREFIX_LENGTH {
        return -1;
    }
    i32::from(length)
}

fn ip_prefix(ip_version: i32, payload_length: i32) -> Option<u64> {
    let protocol = match ip_version {
        4 => PPP_IPV4,
        6 => PPP_IPV6,
        _ => return None,
    };
    let length = u16::try_from(payload_length).ok()?.checked_add(PREFIX_LENGTH)?;
    Some(
        (u64::from(SSTP_DATA) << 48)
            | (u64::from(length) << 32)
            | (u64::from(PPP_HDLC) << 16)
            | u64::from(protocol),
    )
}

// These JNI entry points exchange primitives only and never dereference JVM handles.
#[no_mangle]
pub extern "system" fn Java_kittoku_osc_io_SstpWire_incomingLength(
    _env: *mut c_void,
    _receiver: *mut c_void,
    header: i32,
) -> i32 {
    incoming_length(header as u32)
}

#[no_mangle]
pub extern "system" fn Java_kittoku_osc_io_SstpWire_ipPrefix(
    _env: *mut c_void,
    _receiver: *mut c_void,
    ip_version: i32,
    payload_length: i32,
) -> i64 {
    ip_prefix(ip_version, payload_length).map_or(0, |prefix| prefix as i64)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rejects_short_and_unknown_sstp_headers() {
        assert_eq!(incoming_length(0x1000_0007), -1);
        assert_eq!(incoming_length(0x1001_0004), -1);
        assert_eq!(incoming_length(0x2000_0008), -2);
    }

    #[test]
    fn builds_network_order_prefixes_for_both_ip_versions() {
        assert_eq!(ip_prefix(4, 20), Some(0x1000_001c_ff03_0021));
        assert_eq!(ip_prefix(6, 40), Some(0x1000_0030_ff03_0057));
        assert_eq!(incoming_length(0x1001_0008), 8);
        assert_eq!(incoming_length(0x1000_ffff), 65_535);
    }

    #[test]
    fn rejects_invalid_versions_and_lengths() {
        assert_eq!(ip_prefix(5, 20), None);
        assert_eq!(ip_prefix(4, -1), None);
        assert_eq!(ip_prefix(6, 65_528), None);
    }
}
