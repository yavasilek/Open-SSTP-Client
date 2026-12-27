package kittoku.osc

import android.net.IpPrefix
import android.net.LinkAddress
import android.net.LinkProperties
import android.net.Network
import android.net.RouteInfo
import kittoku.osc.control.LiveConnection
import org.junit.Assert.*
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.annotation.Config
import org.robolectric.annotation.Implementation
import org.robolectric.annotation.Implements
import org.robolectric.annotation.RealObject
import org.robolectric.shadows.ShadowNetwork
import java.net.Proxy
import java.net.URL
import java.net.URLConnection
import java.security.cert.Certificate
import javax.net.ssl.HttpsURLConnection

@RunWith(RobolectricTestRunner::class)
@Config(sdk = [34], shadows = [ExitLookupTest.VpnNetwork::class])
class ExitLookupTest {
    @Implements(Network::class)
    class VpnNetwork : ShadowNetwork() {
        @field:RealObject lateinit var network: Network
        companion object {
            @Volatile var request: Triple<Network, URL, Proxy>? = null
            @Volatile var body = "8.8.8.8\n"
            @Volatile var calls = 0
        }

        @Implementation
        fun openConnection(url: URL, proxy: Proxy): URLConnection {
            calls++
            request = Triple(network, url, proxy)
            return object : HttpsURLConnection(url) {
                override fun connect() {}
                override fun disconnect() {}
                override fun usingProxy() = false
                override fun getCipherSuite() = "test"
                override fun getLocalCertificates(): Array<Certificate>? = null
                override fun getServerCertificates() = emptyArray<Certificate>()
                override fun getResponseCode() = if (instanceFollowRedirects || useCaches) 500 else 200
                override fun getInputStream() = body.byteInputStream()
            }
        }
    }

    private fun link(address: String, route: String) = LinkProperties().apply {
        // The framework normally constructs these objects for the VPN callback.
        setLinkAddresses(listOf(LinkAddress::class.java.getConstructor(String::class.java).newInstance(address)))
        val prefix = IpPrefix::class.java.getConstructor(String::class.java).newInstance(route)
        addRoute(RouteInfo::class.java.getConstructor(IpPrefix::class.java).newInstance(prefix))
    }

    private fun read(session: LiveConnection): String {
        repeat(200) {
            val value = session.publicIp()
            if (value != "…") return value
            Thread.sleep(5)
        }
        error("Lookup did not finish")
    }

    @Test fun bindsToVpnAndNeverFallsBackOrReusesAnOldAddress() {
        val session = LiveConnection()
        val vpn = ShadowNetwork.newInstance(42)
        val next = ShadowNetwork.newInstance(43)
        val v4 = link("10.0.0.2/32", "0.0.0.0/0")
        session.bind(vpn, link("10.0.0.2/32", "10.0.0.0/8"))
        assertEquals("—", read(session))
        assertEquals(0, VpnNetwork.calls)
        session.bind(vpn, v4)
        assertEquals(0, VpnNetwork.calls)
        assertEquals("8.8.8.8", read(session))
        assertEquals(vpn, VpnNetwork.request?.first)
        assertEquals("https://api.ipify.org/", VpnNetwork.request?.second.toString())
        assertSame(Proxy.NO_PROXY, VpnNetwork.request?.third)
        session.bind(vpn, v4)
        assertEquals("8.8.8.8", read(session))
        assertEquals(1, VpnNetwork.calls)
        session.lost(vpn)
        assertEquals("—", read(session))
        VpnNetwork.body = "2606:4700:4700::1111"
        session.bind(next, link("2001:db8::2/128", "::/0"))
        session.lost(vpn)
        assertEquals(VpnNetwork.body, read(session))
        assertEquals(next, VpnNetwork.request?.first)
        assertEquals("https://api6.ipify.org/", VpnNetwork.request?.second.toString())
        VpnNetwork.body = "x".repeat(100)
        session.bind(vpn, v4)
        assertEquals("—", read(session))
        assertEquals("—", read(session))
        assertEquals(3, VpnNetwork.calls)
    }
}
