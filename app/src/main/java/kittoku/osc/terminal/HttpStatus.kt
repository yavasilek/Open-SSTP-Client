package kittoku.osc.terminal

import java.io.EOFException
import java.io.InputStream
import java.net.ProtocolException

// Read exactly one header block. A proxy hands the same socket back to TLS,
// and the SSTP response may already be followed by a binary packet.
internal fun readHttpStatus(input: InputStream): Int {
    val header = StringBuilder()
    repeat(32 * 1024) {
        val next = input.read()
        if (next == -1) throw EOFException("Incomplete HTTP response")
        header.append(next.toChar())
        if (header.endsWith("\r\n\r\n")) {
            val line = header.toString().substringBefore("\r\n")
            val fields = line.split(' ', limit = 3)
            val code = fields.getOrNull(1)?.toIntOrNull()
            if (fields.first().startsWith("HTTP/") && code != null && code in 100..599) return code
            throw ProtocolException("Invalid HTTP status")
        }
    }
    throw ProtocolException("HTTP response header too large")
}
