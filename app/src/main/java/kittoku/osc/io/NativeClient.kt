package kittoku.osc.io

import kittoku.osc.control.Controller

internal object NativeClient {
    val available = try {
        System.loadLibrary("sstp_wire")
        true
    } catch (_: LinkageError) {
        false
    }

    external fun normalize(profile: ByteArray): ByteArray?
    external fun validate(profile: ByteArray): String?
    external fun run(platform: Controller, profile: ByteArray): String?
    external fun pump(platform: Controller, fd: Int, mtu: Int, ipv4: Boolean, ipv6: Boolean): String?
}
