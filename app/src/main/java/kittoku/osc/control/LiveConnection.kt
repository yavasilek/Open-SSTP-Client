package kittoku.osc.control

import android.net.LinkProperties
import android.net.Network
import android.os.SystemClock
import kittoku.osc.io.NativeClient
import kittoku.osc.io.ExitPlatform
import kittoku.osc.io.https
import java.net.Inet4Address
import java.net.Inet6Address
import java.net.InetAddress
import java.util.concurrent.atomic.AtomicReference
import kotlin.concurrent.thread

/** Only the Android Network can bind both DNS and HTTPS to this VPN. */
internal class LiveConnection {
    companion object {
        val current = AtomicReference<LiveConnection?>()
    }

    private val started = SystemClock.elapsedRealtime()
    val elapsedMs get() = SystemClock.elapsedRealtime() - started
    @Volatile private var exit: Binding? = null

    private fun families(items: List<InetAddress>) =
        (if (items.any { it is Inet4Address }) 1 else 0) or (if (items.any { it is Inet6Address }) 2 else 0)

    fun bind(network: Network, properties: LinkProperties) {
        val previous = exit?.takeIf { it.network == network }?.id ?: 0L
        val id = NativeClient.bindExit(previous, families(properties.linkAddresses.map { it.address }),
            families(properties.routes.filter { it.isDefaultRoute }.map { it.destination.address }))
        exit = if (id == 0L) null else Binding(network, id)
    }

    fun lost(network: Network) {
        if (exit?.network == network) close()
    }

    fun close() {
        exit?.let { NativeClient.bindExit(it.id, 0, 0) }
        exit = null
    }

    fun publicIp(): String = exit?.let { NativeClient.exitValue(it, it.id, SystemClock.elapsedRealtime()) } ?: "—"

    private class Binding(val network: Network, val id: Long) : ExitPlatform {
        override fun fetch(url: String, limit: Int) {
            thread(name = "VPN-exit", isDaemon = true) {
                val bytes = try { https(url, network, "", limit) } catch (_: Exception) { null }
                NativeClient.finishExit(id, SystemClock.elapsedRealtime(), bytes)
            }
        }
    }
}
