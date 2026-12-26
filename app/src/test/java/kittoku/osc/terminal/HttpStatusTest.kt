package kittoku.osc.terminal

import org.junit.Assert.assertEquals
import org.junit.Assert.assertThrows
import org.junit.Test
import java.io.EOFException
import java.net.ProtocolException

class HttpStatusTest {
    @Test
    fun preservesTheFirstPacketAfterTheHttpResponse() {
        val input = "HTTP/1.1 200 OK\r\nX-Test: value\r\n\r\n\u0010\u0001".byteInputStream()
        assertEquals(200, readHttpStatus(input))
        assertEquals(0x10, input.read())
        assertEquals(0x01, input.read())
    }

    @Test
    fun ignoresSuccessCodeInReasonPhrase() {
        assertEquals(403, readHttpStatus("HTTP/1.1 403 Error 200\r\n\r\n".byteInputStream()))
    }

    @Test
    fun handlesTruncatedAndOversizedResponses() {
        assertThrows(EOFException::class.java) {
            readHttpStatus("HTTP/1.1 200 OK\r\n".byteInputStream())
        }
        assertThrows(ProtocolException::class.java) {
            readHttpStatus("X".repeat(32768).byteInputStream())
        }
    }
}
