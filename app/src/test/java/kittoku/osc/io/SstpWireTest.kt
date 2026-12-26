package kittoku.osc.io

import org.junit.Assert.assertEquals
import org.junit.Test

class SstpWireTest {
    // The host JVM has no Android native library. Verify the compatibility path.
    @Test
    fun handlesIncomingControlAndDataHeaders() {
        assertEquals(8, SstpWire.packetLength(0x10010008))
        assertEquals(1508, SstpWire.packetLength(0x100005e4))
        assertEquals(-1, SstpWire.packetLength(0x10000007))
        assertEquals(-2, SstpWire.packetLength(0x20010008))
    }

    @Test
    fun producesNetworkOrderHeadersForBothFamilies() {
        assertEquals(0x1000001cff030021L, SstpWire.packetPrefix(4, 20))
        assertEquals(0x10000030ff030057L, SstpWire.packetPrefix(6, 40))
        assertEquals(0L, SstpWire.packetPrefix(0, 40))
        assertEquals(0L, SstpWire.packetPrefix(6, 65528))
    }
}
