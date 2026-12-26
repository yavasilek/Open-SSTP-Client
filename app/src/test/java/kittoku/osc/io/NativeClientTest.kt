package kittoku.osc.io

import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test

class NativeClientTest {
    @Test fun loadsRustAndImportsLegacyProfile() {
        assertTrue(NativeClient.available)
        val json = "\uFEFF" + """{"stringSetting":{"HOME_HOSTNAME":"vpn.example","HOME_USERNAME":"тест"},"intSetting":{"SSL_PORT":443}}"""
        val imported = requireNotNull(NativeClient.normalize(json.toByteArray()))
        assertTrue(String(imported).contains("тест"))
        assertNull(NativeClient.validate(imported))
    }

    @Test fun rejectsInvalidProfilesWithoutExposingCredentials() {
        assertNull(NativeClient.normalize("""{"intSetting":{"SSL_PORT":"text"}}""".toByteArray()))
        val profile = """{"stringSetting":{"HOME_HOSTNAME":"vpn.example","HOME_PASSWORD":"fixture"},"intSetting":{"SSL_PORT":65536}}"""
        assertEquals("SSL: Invalid port", NativeClient.validate(profile.toByteArray()))
    }

    @Test fun rejectsMalformedRouteBeforeStartingAndroidService() {
        val profile = """{"stringSetting":{"HOME_HOSTNAME":"vpn.example","ROUTE_CUSTOM_ROUTES":"192.168.1.1/24"},"booleanSetting":{"ROUTE_DO_ADD_CUSTOM_ROUTES":true}}"""
        assertEquals("ROUTE: Invalid network or prefix length", NativeClient.validate(profile.toByteArray()))
    }
}
