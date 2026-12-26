package kittoku.osc.unit.ppp.auth

import kittoku.osc.debug.ParsingDataUnitException
import org.junit.Assert.assertEquals
import org.junit.Test
import java.nio.ByteBuffer

class PAPFrameTest {
    private fun frames(code: Byte, vararg body: Byte): ByteBuffer =
        ByteBuffer.allocate(12 + body.size + 4).apply {
            putShort(0x1000)
            putShort((12 + body.size).toShort())
            putShort(0xff03.toShort())
            putShort(0xc023.toShort())
            put(code)
            put(1)
            putShort((4 + body.size).toShort())
            put(body)
            putInt(0x10010008) // Next SSTP header in the same TLS record.
            flip()
        }

    @Test fun ackConsumesMessageAndPreservesNextHeader() {
        val buffer = frames(PAP_CODE_AUTHENTICATE_ACK, 2, 0x4f, 0x4b)
        PAPAuthenticateAck().read(buffer)
        assertEquals(0x10010008, buffer.int)
    }

    @Test fun nakAcceptsEmptyAndOmittedMessages() {
        for (buffer in listOf(frames(PAP_CODE_AUTHENTICATE_NAK, 0), frames(PAP_CODE_AUTHENTICATE_NAK))) {
            PAPAuthenticateNak().read(buffer)
            assertEquals(0x10010008, buffer.int)
        }
    }

    @Test(expected = ParsingDataUnitException::class)
    fun rejectsMessageThatOverrunsFrame() {
        PAPAuthenticateAck().read(frames(PAP_CODE_AUTHENTICATE_ACK, 3, 0x4f, 0x4b))
    }
}
