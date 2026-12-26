package kittoku.osc.io

import kittoku.osc.unit.ppp.PPP_HDLC_HEADER
import kittoku.osc.unit.ppp.PPP_PROTOCOL_IP
import kittoku.osc.unit.ppp.PPP_PROTOCOL_IPv6
import kittoku.osc.unit.sstp.SSTP_PACKET_TYPE_CONTROL
import kittoku.osc.unit.sstp.SSTP_PACKET_TYPE_DATA

internal object SstpWire {
    // Resolve both JNI symbols before the first packet. A device that cannot
    // load the library can still use the original Kotlin packet format.
    private val nativeAvailable = try {
        System.loadLibrary("sstp_wire")
        incomingLength(0x10010008) == 8 && ipPrefix(4, 20) == 0x1000001cff030021L
    } catch (_: LinkageError) {
        false
    }

    private external fun incomingLength(header: Int): Int
    private external fun ipPrefix(ipVersion: Int, payloadLength: Int): Long

    fun packetLength(header: Int): Int {
        if (nativeAvailable) return incomingLength(header)
        val type = (header ushr 16).toShort()
        if (type != SSTP_PACKET_TYPE_DATA && type != SSTP_PACKET_TYPE_CONTROL) return -2
        val length = header and 0xffff
        return if (length >= 8) length else -1
    }

    fun packetPrefix(ipVersion: Int, payloadLength: Int): Long {
        if (nativeAvailable) return ipPrefix(ipVersion, payloadLength)
        if (payloadLength !in 0..65527) return 0L
        val protocol = when (ipVersion) {
            4 -> PPP_PROTOCOL_IP
            6 -> PPP_PROTOCOL_IPv6
            else -> return 0L
        }
        return (SSTP_PACKET_TYPE_DATA.toLong() shl 48) or
            ((payloadLength + 8).toLong() shl 32) or
            ((PPP_HDLC_HEADER.toLong() and 0xffff) shl 16) or protocol.toLong()
    }
}
