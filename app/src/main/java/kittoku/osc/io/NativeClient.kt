package kittoku.osc.io

import android.content.SharedPreferences
import android.net.LinkProperties
import android.net.VpnService

// Implemented by Android or by a host-side test adapter. Keep signatures
// in sync with the JNI calls in native/sstp-wire/src/android.rs.
internal interface NativePlatform {
    fun protectSocket(fd: Int): Boolean
    fun certificateFiles(directory: String): Iterator<String>
    fun trustedCertificates(uri: String): Iterator<java.security.cert.Certificate>
    fun onUntrustedCertificate(der: ByteArray)
    fun newTunnel(): VpnService.Builder
    fun addApplication(builder: VpnService.Builder, name: String, allow: Boolean): String?
    fun openTunnel(builder: VpnService.Builder, initial: ByteArray): Int
    fun onControl(id: Long)
    fun endAttempt()
    fun errorDetail(error: Throwable): String
    fun onNotice(message: String, retry: Boolean)
}

internal interface ExitPlatform {
    fun fetch(url: String, limit: Int)
}

internal interface UpdatePlatform {
    fun download(url: String, path: String, limit: Int): ByteArray?
    fun metadata(path: String): ByteArray?
}

internal object NativeClient {
    val available = try {
        System.loadLibrary("sstp_wire")
        true
    } catch (_: LinkageError) {
        false
    }

    external fun receive(connection: javax.net.ssl.HttpsURLConnection, version: String, vpn: Boolean,
                         path: String, limit: Int): ByteArray?
    external fun service(prefs: SharedPreferences, event: String, detail: String): String?
    external fun log(message: String?): String
    external fun signal(id: Long, network: Long, rank: Int)
    external fun run(platform: NativePlatform, prefs: SharedPreferences): String?
    external fun migrate(prefs: SharedPreferences, label: String)
    external fun update(prefs: SharedPreferences, platform: UpdatePlatform?, action: String, installed: String,
                        build: Int, sdk: Int, arm64: Boolean, directory: String): String
    external fun closeEditor(id: Long)
    external fun exportDraft(id: Long): ByteArray?
    external fun link(prefs: SharedPreferences, initial: ByteArray, properties: LinkProperties?, previous: Long, ru: Boolean): Long
    external fun bindExit(previous: Long, addresses: Int, defaults: Int): Long
    external fun exitValue(platform: ExitPlatform, id: Long, now: Long): String
    external fun finishExit(id: Long, now: Long, data: ByteArray?)
    external fun tileState(prefs: SharedPreferences, prepared: Boolean): Int
    external fun stage(prefs: SharedPreferences, file: String, out: java.io.OutputStream): Boolean
}
