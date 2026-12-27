package kittoku.osc.io

// Implemented by Android or by a host-side test adapter. Keep signatures
// in sync with the JNI calls in native/sstp-wire/src/android.rs.
internal interface NativePlatform {
    fun protectSocket(fd: Int): Boolean
    fun trustedCertificates(directory: String): Array<ByteArray>
    fun onUntrustedCertificate(der: ByteArray)
    fun openTunnel(plan: ByteArray, protocol: String, suite: String): Int
    fun isStopping(): Boolean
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
    external fun updatePlan(data: ByteArray, installed: String, arm64: Boolean): ByteArray?
    external fun importProfile(profile: ByteArray): ByteArray?
    external fun exportProfile(preferences: ByteArray): ByteArray
    external fun validate(preferences: ByteArray): String?
    external fun status(link: ByteArray): String?
    external fun traffic(elapsedMs: Long, ru: Boolean): Array<String>
    external fun publicIp(response: ByteArray): String?
    external fun run(platform: NativePlatform, preferences: ByteArray): String?
}
