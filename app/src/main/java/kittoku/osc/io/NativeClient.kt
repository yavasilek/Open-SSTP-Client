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

internal interface ExitPlatform {
    fun fetch(url: String, limit: Int)
}

internal interface UpdatePlatform {
    fun download(url: String, path: String, limit: Int): ByteArray?
    fun metadata(path: String): ByteArray?
    fun progress(state: String): Boolean
}

internal object NativeClient {
    val available = try {
        System.loadLibrary("sstp_wire")
        true
    } catch (_: LinkageError) {
        false
    }

    external fun settings(): ByteArray
    external fun profileChange(data: ByteArray): ByteArray
    external fun updatePolicy(data: ByteArray): ByteArray?
    external fun checkUpdate(platform: UpdatePlatform, data: ByteArray): ByteArray
    external fun updatePlan(data: ByteArray, installed: String, arm64: Boolean): ByteArray?
    external fun importProfile(profile: ByteArray): ByteArray?
    external fun exportDraft(data: ByteArray): ByteArray?
    external fun exportProfile(preferences: ByteArray): ByteArray
    external fun validate(preferences: ByteArray): String?
    external fun status(link: ByteArray): String?
    external fun bindExit(previous: Long, addresses: Int, defaults: Int): Long
    external fun exitValue(platform: ExitPlatform, id: Long, now: Long): String
    external fun finishExit(id: Long, now: Long, data: ByteArray?)
    external fun tileState(active: Boolean, prepared: Boolean, profile: ByteArray?): Int
    external fun run(platform: NativePlatform, preferences: ByteArray): String?
}
