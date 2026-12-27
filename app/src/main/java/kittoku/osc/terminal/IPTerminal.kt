package kittoku.osc.terminal

import android.content.pm.PackageManager
import android.net.VpnService
import android.os.ParcelFileDescriptor
import org.json.JSONObject
import java.net.InetAddress

// Rust supplies numeric addresses, DNS servers, app rules and route prefixes.
// This adapter applies that plan to Android's per-session VpnService.Builder.
internal class IPTerminal(private val service: VpnService) {
    private var tunnel: ParcelFileDescriptor? = null
    val apps = mutableListOf<String>()
    var allow: Boolean? = null
        private set

    fun open(plan: ByteArray): Int {
        val config = JSONObject(String(plan, Charsets.UTF_8))
        val builder = service.Builder()
        val addresses = config.getJSONArray("addresses")
        repeat(addresses.length()) { i ->
            val item = addresses.getJSONArray(i)
            val address = InetAddress.getByName(item.getString(0))
            builder.addAddress(address, item.getInt(1))
        }
        val dns = config.getJSONArray("dns")
        repeat(dns.length()) { builder.addDnsServer(InetAddress.getByName(dns.getString(it))) }
        val routes = config.getJSONArray("routes")
        repeat(routes.length()) { i ->
            val route = routes.getJSONArray(i)
            builder.addRoute(route.getString(0), route.getInt(1))
        }
        config.optJSONObject("apps")?.also { rules ->
            allow = rules.getBoolean("allow")
            val packages = rules.getJSONArray("packages")
            val manager = service.packageManager
            repeat(packages.length()) { i ->
                val name = packages.getString(i)
                try {
                    val info = manager.getApplicationInfo(name, 0)
                    if (allow == true) builder.addAllowedApplication(name)
                    else builder.addDisallowedApplication(name)
                    apps.add(manager.getApplicationLabel(info).toString())
                } catch (_: PackageManager.NameNotFoundException) {
                    // A profile can reference packages missing on this phone.
                }
            }
        }
        builder.setMtu(config.getInt("mtu"))
        builder.setBlocking(false)
        val fd = builder.establish() ?: throw PlatformFailure("VPN: Grant VPN permission again")
        tunnel = fd
        return fd.fd
    }

    fun close() {
        tunnel?.close()
    }
}
