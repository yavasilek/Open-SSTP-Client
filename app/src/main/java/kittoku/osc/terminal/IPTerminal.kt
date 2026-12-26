package kittoku.osc.terminal

import android.content.pm.PackageManager
import android.net.VpnService
import android.os.ParcelFileDescriptor
import kittoku.osc.preference.AppString
import org.json.JSONObject
import java.net.InetAddress

// Rust supplies numeric addresses, DNS servers, app rules and route prefixes.
// This adapter applies that plan to Android's per-session VpnService.Builder.
internal class IPTerminal(private val service: VpnService) {
    private var tunnel: ParcelFileDescriptor? = null
    var mtu = 0
        private set
    val apps = mutableListOf<AppString>()
    var ipv4 = false
        private set
    var ipv6 = false
        private set

    fun open(plan: ByteArray): Int {
        val config = JSONObject(String(plan, Charsets.UTF_8))
        val builder = service.Builder()
        val addresses = config.getJSONArray("addresses")
        repeat(addresses.length()) { i ->
            val item = addresses.getJSONArray(i)
            val address = InetAddress.getByName(item.getString(0))
            builder.addAddress(address, item.getInt(1))
            if (address.address.size == 4) ipv4 = true else ipv6 = true
        }
        val dns = config.getJSONArray("dns")
        repeat(dns.length()) { builder.addDnsServer(InetAddress.getByName(dns.getString(it))) }
        val routes = config.getJSONArray("routes")
        repeat(routes.length()) { i ->
            val route = routes.getJSONArray(i)
            builder.addRoute(route.getString(0), route.getInt(1))
        }
        config.optJSONObject("apps")?.also { rules ->
            val packages = rules.getJSONArray("packages")
            val manager = service.packageManager
            repeat(packages.length()) { i ->
                val name = packages.getString(i)
                try {
                    val info = manager.getApplicationInfo(name, 0)
                    if (rules.getBoolean("allow")) builder.addAllowedApplication(name)
                    else builder.addDisallowedApplication(name)
                    apps.add(AppString(name, manager.getApplicationLabel(info).toString()))
                } catch (_: PackageManager.NameNotFoundException) {
                    // A profile can reference packages missing on this phone.
                }
            }
        }
        mtu = config.getInt("mtu")
        builder.setMtu(mtu)
        builder.setBlocking(false)
        val fd = builder.establish() ?: throw PlatformFailure("VPN: Grant VPN permission again")
        tunnel = fd
        return fd.fd
    }

    fun close() {
        tunnel?.close()
    }
}
