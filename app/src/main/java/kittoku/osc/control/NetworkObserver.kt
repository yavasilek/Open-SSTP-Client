package kittoku.osc.control

import android.net.ConnectivityManager
import android.net.LinkProperties
import android.net.Network
import android.net.NetworkCapabilities
import android.net.NetworkRequest
import android.os.Build
import android.content.SharedPreferences
import kittoku.osc.io.NativeClient
import kittoku.osc.terminal.IPTerminal
import org.json.JSONArray
import org.json.JSONObject
import kittoku.osc.service.SstpVpnService
import kittoku.osc.preference.OscPrefKey
import java.net.InetAddress
import java.util.Locale


internal class NetworkObserver(
    service: SstpVpnService,
    private val prefs: SharedPreferences,
    private val protocol: String,
    private val suite: String,
    private val vpn: IPTerminal,
) {
    @Volatile private var closed = false
    private val manager = service.getSystemService(ConnectivityManager::class.java)
    private val callback: ConnectivityManager.NetworkCallback
    private val live = LiveConnection()
    private val assigned = vpn.addresses.map { InetAddress.getByName(it) }

    init {
        val request = NetworkRequest.Builder().let {
            it.addTransportType(NetworkCapabilities.TRANSPORT_VPN)
            it.removeCapability(NetworkCapabilities.NET_CAPABILITY_NOT_VPN)
            it.build()
        }


        callback = object : ConnectivityManager.NetworkCallback() {
            override fun onAvailable(network: Network) {
                if (Build.VERSION.SDK_INT < Build.VERSION_CODES.O) {
                    manager.getLinkProperties(network)?.also {
                        observe(network, it)
                    }
                }
            }

            override fun onLinkPropertiesChanged(network: Network, linkProperties: LinkProperties) {
                observe(network, linkProperties)
            }

            override fun onLost(network: Network) {
                synchronized(this@NetworkObserver) { live.lost(network) }
            }
        }

        synchronized(this) {
            manager.registerNetworkCallback(request, callback)
            LiveConnection.current.set(live)
            updateSummary(null)
        }
    }

    @Synchronized
    private fun observe(network: Network, properties: LinkProperties) {
        if (closed) return
        if (properties.linkAddresses.none { it.address in assigned }) {
            live.lost(network)
            return
        }
        live.bind(network, properties)
        updateSummary(properties)
    }

    private fun updateSummary(properties: LinkProperties?) {
        val link = JSONObject()
            .put("ru", Locale.getDefault().language == "ru")
            .put("protocol", protocol)
            .put("suite", suite)
            .put("addresses", JSONArray(properties?.linkAddresses?.mapNotNull { it.address.hostAddress } ?: vpn.addresses))
            .put("dns", JSONArray(properties?.dnsServers?.mapNotNull { it.hostAddress } ?: vpn.dns))
            .put("routes", JSONArray(properties?.routes?.map { it.toString() } ?: vpn.routes))
            .put("allow", vpn.allow)
            .put("apps", JSONArray(vpn.apps))
        // Publish the state and summary together so details never appear as an error.
        prefs.edit().putBoolean(OscPrefKey.TUNNEL_ESTABLISHED, true)
            .putString(OscPrefKey.HOME_STATUS, NativeClient.status(link.toString().toByteArray()))
            .apply()
    }

    @Synchronized
    internal fun close() {
        closed = true
        LiveConnection.current.compareAndSet(live, null)
        live.close()
        prefs.edit().putBoolean(OscPrefKey.TUNNEL_ESTABLISHED, false)
            .remove(OscPrefKey.HOME_STATUS).apply()
        try {
            manager.unregisterNetworkCallback(callback)
        } catch (_: IllegalArgumentException) {} // already unregistered
    }
}
