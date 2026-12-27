package kittoku.osc.io

import android.net.Network
import kittoku.osc.BuildConfig
import java.net.Proxy
import java.net.URL
import javax.net.ssl.HttpsURLConnection

// Use the Android trust store and network selector. A VPN-bound call must
// never retry through the phone's default network. Stream large APKs to disk.
internal fun https(url: String, network: Network?, path: String, limit: Int): ByteArray? {
    val address = URL(url)
    val conn = (if (network == null) address.openConnection()
        else network.openConnection(address, Proxy.NO_PROXY)) as HttpsURLConnection
    try {
        return NativeClient.receive(conn, BuildConfig.VERSION_NAME, network != null, path, limit)
    } finally {
        conn.disconnect()
    }
}
