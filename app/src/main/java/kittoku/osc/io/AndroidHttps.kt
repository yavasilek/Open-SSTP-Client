package kittoku.osc.io

import android.net.Network
import kittoku.osc.BuildConfig
import java.io.ByteArrayOutputStream
import java.io.File
import java.io.IOException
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
        conn.connectTimeout = if (network == null) 12000 else 5000
        conn.readTimeout = if (network == null) 20000 else 5000
        conn.instanceFollowRedirects = false
        conn.useCaches = false
        if (network == null) conn.setRequestProperty("User-Agent", "Open-SSTP-Client-Rust/" + BuildConfig.VERSION_NAME)
        if (conn.responseCode != 200 || conn.contentLength > limit) return null
        val memory = ByteArrayOutputStream()
        conn.inputStream.use { input ->
            (if (path.isEmpty()) memory else File(path).outputStream()).use { output ->
                val buffer = ByteArray(minOf(limit + 1, 16384))
                var remaining = limit
                while (true) {
                    if (Thread.currentThread().isInterrupted) throw IOException()
                    val n = input.read(buffer)
                    if (n < 0) break
                    if (n == 0 || n > remaining) return null
                    output.write(buffer, 0, n)
                    remaining -= n
                }
            }
        }
        return memory.toByteArray()
    } finally {
        conn.disconnect()
    }
}
