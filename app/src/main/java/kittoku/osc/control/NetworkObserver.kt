package kittoku.osc.control

import android.net.ConnectivityManager
import android.net.LinkProperties
import android.net.Network
import android.net.NetworkCapabilities
import android.net.NetworkRequest
import android.os.Build
import android.content.SharedPreferences
import kittoku.osc.io.NativeClient
import kittoku.osc.service.SstpVpnService
import java.util.Locale

internal class NetworkObserver(
    service: SstpVpnService,
    private val prefs: SharedPreferences,
    private val initial: ByteArray,
) {
    @Volatile private var closed = false
    private val manager = service.getSystemService(ConnectivityManager::class.java)
    private val callback: ConnectivityManager.NetworkCallback
    private val live = LiveConnection()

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
            NativeClient.link(prefs, initial, null, 0L, Locale.getDefault().language == "ru")
        }
    }

    @Synchronized
    private fun observe(network: Network, properties: LinkProperties) {
        if (closed) return
        live.bind(network, properties, prefs, initial)
    }

    @Synchronized
    internal fun close() {
        closed = true
        LiveConnection.current.compareAndSet(live, null)
        live.close()
        NativeClient.service(prefs, "lost", "")
        try {
            manager.unregisterNetworkCallback(callback)
        } catch (_: IllegalArgumentException) {} // already unregistered
    }
}
