package kittoku.osc.control

import android.net.LinkProperties
import android.net.Network
import android.os.SystemClock
import kittoku.osc.io.NativeClient
import java.net.Inet4Address
import java.net.Inet6Address
import java.net.Proxy
import java.net.URL
import java.util.concurrent.atomic.AtomicReference
import javax.net.ssl.HttpsURLConnection
import kotlin.concurrent.thread

/** One instance per established TUN. The public IP and counters stay in memory. */
internal class LiveConnection {
    companion object {
        val current = AtomicReference<LiveConnection?>()
    }

    private val started = SystemClock.elapsedRealtime()
    val elapsedMs get() = SystemClock.elapsedRealtime() - started
    @Volatile private var exit: ExitLookup? = null

    // Called serially by NetworkObserver only for the VPN with our assigned addresses.
    fun bind(network: Network, properties: LinkProperties) {
        val defaults = properties.routes.filter { it.isDefaultRoute }.map { it.destination.address }
        val addresses = properties.linkAddresses.map { it.address }
        val ipv6 = when {
            defaults.any { it is Inet4Address } && addresses.any { it is Inet4Address } -> false
            defaults.any { it is Inet6Address } && addresses.any { it is Inet6Address } -> true
            else -> {
                exit = null
                return
            }
        }
        val previous = exit
        if (previous?.network != network || previous.ipv6 != ipv6) exit = ExitLookup(network, ipv6)
    }

    fun lost(network: Network) {
        if (exit?.network == network) exit = null
    }

    fun publicIp(): String = exit?.value() ?: "—"
}

private class ExitLookup(val network: Network, val ipv6: Boolean) {
    @Volatile private var address: String? = null
    @Volatile private var retryAt = 0L
    private var attempts = 0

    // Only the visible Home screen calls this on the main thread. A late
    // response belongs only to this Network and can't overwrite a new session.
    fun value(): String {
        val next = retryAt
        address?.let { return it }
        if (next == Long.MAX_VALUE) return "…"
        if (attempts < 2 && SystemClock.elapsedRealtime() >= next) {
            attempts++
            retryAt = Long.MAX_VALUE
            thread(name = "VPN-exit", isDaemon = true) {
                address = try { fetch() } catch (_: Exception) { null }
                retryAt = SystemClock.elapsedRealtime() + 30_000
            }
            return "…"
        }
        return "—"
    }

    private fun fetch(): String? {
        val url = URL(if (ipv6) "https://api6.ipify.org/" else "https://api.ipify.org/")
        // Both DNS and HTTPS must use the observed VPN, including on teardown.
        // Never retry on the phone's default network or follow a redirect.
        val conn = network.openConnection(url, Proxy.NO_PROXY) as HttpsURLConnection
        try {
            conn.instanceFollowRedirects = false
            conn.useCaches = false
            conn.connectTimeout = 5000
            conn.readTimeout = 5000
            if (conn.responseCode != 200) return null
            val buf = ByteArray(65)
            var used = 0
            conn.inputStream.use { input ->
                while (used < buf.size) {
                    val n = input.read(buf, used, buf.size - used)
                    if (n < 0) return NativeClient.publicIp(buf.copyOf(used))
                    if (n == 0) return null
                    used += n
                }
            }
            return null
        } finally {
            conn.disconnect()
        }
    }
}
