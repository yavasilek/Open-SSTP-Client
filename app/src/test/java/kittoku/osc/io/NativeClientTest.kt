package kittoku.osc.io

import org.junit.Assert.*
import org.junit.Test
import java.net.ConnectException

class NativeClientTest {
    @Test fun loadsRustAndImportsLegacyProfile() {
        assertTrue(NativeClient.available)
        val json = "\uFEFF" + """{"stringSetting":{"HOME_HOSTNAME":"vpn.example","HOME_USERNAME":"тест"},"intSetting":{"SSL_PORT":443}}"""
        val imported = String(requireNotNull(NativeClient.importProfile(json.toByteArray())))
        assertTrue(imported.contains("тест"))
        assertTrue(imported.contains(""""SSL_PORT":"443""""))
        assertTrue(imported.contains(""""SSL_DO_VERIFY":true"""))
        assertTrue(imported.contains(""""ROUTE_DO_ADD_DEFAULT_ROUTE":true"""))
        assertNull(NativeClient.validate("""{"HOME_HOSTNAME":"vpn.example"}""".toByteArray(), 23))
    }

    @Test fun rejectsInvalidProfilesWithoutExposingCredentials() {
        assertNull(NativeClient.importProfile("""{"intSetting":{"SSL_PORT":"text"}}""".toByteArray()))
        val prefs = """{"HOME_HOSTNAME":"vpn.example","HOME_PASSWORD":"fixture","SSL_PORT":"65536"}"""
        assertEquals("SSL: Invalid port", NativeClient.validate(prefs.toByteArray(), 34))
    }

    @Test fun rejectsMalformedRouteBeforeStartingAndroidService() {
        val prefs = """{"HOME_HOSTNAME":"vpn.example","ROUTE_CUSTOM_ROUTES":"192.168.1.1/24","ROUTE_DO_ADD_CUSTOM_ROUTES":true}"""
        assertEquals("ROUTE: Invalid network or prefix length", NativeClient.validate(prefs.toByteArray(), 34))
    }

    @Test fun exportsOnlyProfileKeysAndConvertsNumbers() {
        val prefs = """{"HOME_HOSTNAME":"vpn.example","SSL_PORT":"8443","ROOT_STATE":true,"PROFILE.test":"secret","PPP_AUTH_PROTOCOLS":["PAP"]}"""
        val data = NativeClient.exportProfile(prefs.toByteArray())
        assertTrue(String(data).contains(""""SSL_PORT":8443"""))
        assertFalse(String(data).contains("ROOT_STATE"))
        assertFalse(String(data).contains("secret"))
        assertNotNull(NativeClient.importProfile(data))
        assertTrue(String(NativeClient.settings()).contains("advanced"))
    }

    private class FailedConnection : NativePlatform {
        var cancelOnRetry = false
        var cancelled = false
        var closed = 0
        var ended = 0
        val messages = mutableListOf<String>()
        override fun connectSocket(host: String, port: Int, timeout: Int, readTimeout: Int) {
            assertEquals("vpn.example", host)
            assertEquals(443, port)
            throw ConnectException("private server information")
        }
        override fun prepareTls(host: String, port: Int, directory: String) = error("no socket")
        override fun startTls(plan: ByteArray) = error("no socket")
        override fun readNetwork(buffer: ByteArray, size: Int) = error("no socket")
        override fun writeNetwork(buffer: ByteArray, size: Int) = error("no socket")
        override fun openTunnel(plan: ByteArray) = error("no socket")
        override fun isStopping() = cancelled
        override fun closeSocket() { closed++ }
        override fun endAttempt() { ended++ }
        override fun errorDetail(error: Throwable) = error.javaClass.simpleName
        override fun onNotice(message: String, retry: Boolean) {
            messages.add(message)
            if (retry && cancelOnRetry) cancelled = true
        }
    }

    private val retry = """{"HOME_HOSTNAME":"vpn.example","RECONNECTION_ENABLED":true,"RECONNECTION_INTERVAL":"1","RECONNECTION_COUNT":"1"}""".toByteArray()

    @Test fun retriesAfterPlatformExceptionAndClosesEachSocket() {
        val platform = FailedConnection()
        assertNull(NativeClient.run(platform, retry, 34))
        assertEquals(2, platform.ended)
        assertEquals(2, platform.closed)
        assertEquals(listOf("SSL: ConnectException", "Reconnecting in 1 s (attempt 1 of 1)", "SSL: ConnectException"), platform.messages)
    }

    @Test fun cancellationDuringRetryDoesNotReopenSocket() {
        val platform = FailedConnection().apply { cancelOnRetry = true }
        assertNull(NativeClient.run(platform, retry, 34))
        assertEquals(1, platform.closed)
        assertEquals(1, platform.ended)
    }
}
