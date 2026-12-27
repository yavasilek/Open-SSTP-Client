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
    // Initial values for the connected screen until Android reports LinkProperties.
    val addresses = mutableListOf<String>()
    val dns = mutableListOf<String>()
    val routes = mutableListOf<String>()
    val apps = mutableListOf<String>()
    var allow: Boolean? = null
        private set

    fun open(plan: ByteArray): Int {
        val config = JSONObject(String(plan, Charsets.UTF_8))
        val builder = service.Builder()
        val assigned = config.getJSONArray("addresses")
        repeat(assigned.length()) { i ->
            val item = assigned.getJSONArray(i)
            val address = item.getString(0)
            builder.addAddress(InetAddress.getByName(address), item.getInt(1))
            addresses.add(address)
        }
        val servers = config.getJSONArray("dns")
        repeat(servers.length()) { i ->
            val server = servers.getString(i)
            builder.addDnsServer(InetAddress.getByName(server))
            dns.add(server)
        }
        val prefixes = config.getJSONArray("routes")
        repeat(prefixes.length()) { i ->
            val route = prefixes.getJSONArray(i)
            val address = route.getString(0)
            val prefix = route.getInt(1)
            builder.addRoute(address, prefix)
            routes.add("$address/$prefix")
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
