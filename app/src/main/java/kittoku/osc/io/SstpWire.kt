package kittoku.osc.io

internal object SstpWire {
    init {
        System.loadLibrary("sstp_wire")
    }

    external fun incomingLength(header: Int): Int

    external fun ipPrefix(ipVersion: Int, payloadLength: Int): Long
}
