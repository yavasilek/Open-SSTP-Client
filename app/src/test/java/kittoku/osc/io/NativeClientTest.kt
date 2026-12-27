package kittoku.osc.io

import org.junit.Assert.*
import org.junit.Test
import java.net.ConnectException

class NativeClientTest {
    @Test fun loadsRustAndImportsLegacyProfile() {
        assertTrue(NativeClient.available)
        val json = "\uFEFF" + """{"stringSetting":{"HOME_HOSTNAME":"vpn.example","HOME_USERNAME":"тест"},"intSetting":{"SSL_PORT":443}}"""
        val imported = String(requireNotNull(TestClient.importProfile(json.toByteArray())))
        assertTrue(imported.contains("тест"))
        assertTrue(imported.contains(""""SSL_PORT":"443""""))
        assertTrue(imported.contains(""""SSL_DO_VERIFY":true"""))
        assertTrue(imported.contains(""""ROUTE_DO_ADD_DEFAULT_ROUTE":true"""))
        assertNull(TestClient.validate("""{"HOME_HOSTNAME":"vpn.example"}""".toByteArray()))
    }

    @Test fun rejectsInvalidProfilesWithoutExposingCredentials() {
        assertNull(TestClient.importProfile("""{"intSetting":{"SSL_PORT":"text"}}""".toByteArray()))
        val prefs = """{"HOME_HOSTNAME":"vpn.example","HOME_PASSWORD":"fixture","SSL_PORT":"65536"}"""
        assertEquals("SSL: Invalid port", TestClient.validate(prefs.toByteArray()))
    }

    @Test fun rejectsMalformedRouteBeforeStartingAndroidService() {
        val prefs = """{"HOME_HOSTNAME":"vpn.example","ROUTE_CUSTOM_ROUTES":"192.168.1.1/24","ROUTE_DO_ADD_CUSTOM_ROUTES":true}"""
        assertEquals("ROUTE: Invalid network or prefix length", TestClient.validate(prefs.toByteArray()))
    }

    @Test fun exportsOnlyProfileKeysAndConvertsNumbers() {
        val prefs = """{"HOME_HOSTNAME":"vpn.example","SSL_PORT":"8443","ROOT_STATE":true,"PROFILE.test":"secret","PPP_AUTH_PROTOCOLS":["PAP"]}"""
        val data = TestClient.exportProfile(prefs.toByteArray())
        assertTrue(String(data).contains(""""SSL_PORT":8443"""))
        assertFalse(String(data).contains("ROOT_STATE"))
        assertFalse(String(data).contains("secret"))
        assertNotNull(TestClient.importProfile(data))
        assertTrue(String(TestClient.settings()).contains("advanced"))
    }

    @Test fun offersOnlyNativeTlsOptions() {
        val options = String(TestClient.settings())
        assertTrue(options.contains("TLSv1.3"))
        assertTrue(options.contains("TLSv1.2"))
        assertTrue(options.contains("TLS_AES_128_GCM_SHA256"))
        assertFalse(options.contains("SSLv3"))
        val old = """{"HOME_HOSTNAME":"vpn.example","SSL_VERSION":"TLSv1.1"}"""
        assertTrue(TestClient.validate(old.toByteArray())!!.contains("DEFAULT"))
    }

    private class FailedConnection : NativePlatform {
        var cancelOnRetry = false
        var control = 0L
        var protectedSockets = 0
        var ended = 0
        val messages = mutableListOf<String>()
        override fun protectSocket(fd: Int): Boolean {
            assertTrue(fd >= 0)
            protectedSockets++
            throw ConnectException("private server information")
        }
        override fun certificateFiles(directory: String) = error("no socket")
        override fun trustedCertificates(uri: String) = error("socket was not protected")
        override fun onUntrustedCertificate(der: ByteArray) = error("no handshake")
        override fun newTunnel(): android.net.VpnService.Builder = error("no socket")
        override fun addApplication(builder: android.net.VpnService.Builder, name: String, allow: Boolean): String? = error("no socket")
        override fun openTunnel(builder: android.net.VpnService.Builder, initial: ByteArray): Int = error("no socket")
        override fun onControl(id: Long) { control = id }
        override fun endAttempt() { ended++ }
        override fun errorDetail(error: Throwable) = error.javaClass.simpleName
        override fun onNotice(message: String, retry: Boolean) {
            messages.add(message)
            if (retry && cancelOnRetry) NativeClient.signal(control, 0, -1)
        }
    }

    private val retry = """{"HOME_HOSTNAME":"127.0.0.1","RECONNECTION_ENABLED":true,"RECONNECTION_INTERVAL":"1","RECONNECTION_COUNT":"1"}""".toByteArray()

    @Test fun retriesAfterPlatformExceptionAndEndsEachAttempt() {
        val platform = FailedConnection()
        assertNull(TestClient.run(platform, retry))
        assertEquals(2, platform.ended)
        assertEquals(2, platform.protectedSockets)
        assertEquals(listOf("SSL: ConnectException", "Reconnecting in 1 s (attempt 1 of 1)", "SSL: ConnectException"), platform.messages)
    }

    @Test fun cancellationDuringRetryDoesNotReopenSocket() {
        val platform = FailedConnection().apply { cancelOnRetry = true }
        assertNull(TestClient.run(platform, retry))
        assertEquals(1, platform.protectedSockets)
        assertEquals(1, platform.ended)
    }
}
