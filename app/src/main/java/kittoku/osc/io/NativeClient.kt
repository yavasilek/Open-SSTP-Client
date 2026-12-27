package kittoku.osc.io

// Implemented by Android or by a host-side test adapter. Keep signatures
// in sync with the JNI calls in native/sstp-wire/src/android.rs.
internal interface NativePlatform {
    fun connectSocket(host: String, port: Int, timeout: Int, readTimeout: Int)
    fun prepareTls(host: String, port: Int, directory: String): ByteArray
    fun startTls(plan: ByteArray): ByteArray
    fun readNetwork(buffer: ByteArray, size: Int): Int
    fun writeNetwork(buffer: ByteArray, size: Int)
    fun openTunnel(plan: ByteArray): Int
    fun isStopping(): Boolean
    fun closeSocket()
    fun endAttempt()
    fun errorDetail(error: Throwable): String
    fun onNotice(message: String, retry: Boolean)
}

internal object NativeClient {
    val available = try {
        System.loadLibrary("sstp_wire")
        true
    } catch (_: LinkageError) {
        false
    }

    external fun settings(): ByteArray
    external fun importProfile(profile: ByteArray): ByteArray?
    external fun exportProfile(preferences: ByteArray): ByteArray
    external fun validate(preferences: ByteArray, sdk: Int): String?
    external fun status(link: ByteArray): String?
    external fun run(platform: NativePlatform, preferences: ByteArray, sdk: Int): String?
}
