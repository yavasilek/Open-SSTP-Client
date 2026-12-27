package kittoku.osc.control

import android.os.Handler
import android.os.Looper
import kittoku.osc.preference.appPreferences
import kittoku.osc.io.NativeClient
import kittoku.osc.io.NativePlatform
import kittoku.osc.preference.preferenceSnapshot
import kittoku.osc.service.NOTIFICATION_ERROR_ID
import kittoku.osc.service.NOTIFICATION_RECONNECT_ID
import kittoku.osc.service.SstpVpnService
import android.net.VpnService
import android.content.pm.PackageManager
import android.os.ParcelFileDescriptor
import kittoku.osc.terminal.PlatformFailure
import kittoku.osc.terminal.AndroidCertificates
import java.io.IOException
import kotlin.concurrent.thread

// Android lifecycle and blocking platform calls. The same JNI invocation
// owns the session and every reconnect, off the main looper.
internal class Controller(private val service: SstpVpnService) : NativePlatform {
    private val prefs = appPreferences(service)
    private val certificates = AndroidCertificates(service)
    @Volatile private var stopping = false
    @Volatile private var finished = false
    private var observer: NetworkObserver? = null
    private var vpn: ParcelFileDescriptor? = null

    fun start() {
        val snapshot = preferenceSnapshot(prefs)
        thread(name = "SSTP-service") {
            try {
                NativeClient.run(this, snapshot)?.let { onNotice(it, false) }
            } catch (e: Exception) {
                onNotice("VPN: " + errorDetail(e), false)
            } catch (_: LinkageError) {
                onNotice("VPN: Rust library unavailable", false)
            } finally {
                snapshot.fill(0)
                endAttempt()
                finished = true
                service.close()
            }
        }
    }

    override fun errorDetail(error: Throwable): String =
        if (error is PlatformFailure) error.status
        else generateSequence(error) { it.cause }.take(4)
            .map { it.javaClass.simpleName }.distinct().joinToString(" / ")

    override fun onNotice(message: String, retry: Boolean) {
        if (stopping) return
        service.notifyError(message, retry)
        service.writeLog(message)
    }

    override fun protectSocket(fd: Int): Boolean {
        service.cancelNotification(NOTIFICATION_RECONNECT_ID)
        return !stopping && service.protect(fd)
    }

    override fun trustedCertificates(directory: String) = certificates.load(directory)

    override fun onUntrustedCertificate(der: ByteArray) = certificates.offerDownload(der)

    override fun newTunnel(): VpnService.Builder = service.Builder()

    override fun addApplication(builder: VpnService.Builder, name: String, allow: Boolean): String? = try {
        val manager = service.packageManager
        val label = manager.getApplicationLabel(manager.getApplicationInfo(name, 0))
        if (allow) builder.addAllowedApplication(name) else builder.addDisallowedApplication(name)
        label.toString()
    } catch (_: PackageManager.NameNotFoundException) {
        null
    }

    override fun openTunnel(builder: VpnService.Builder, initial: ByteArray): Int {
        if (stopping) throw PlatformFailure("VPN: Stopped")
        val fd = builder.establish() ?: throw PlatformFailure("VPN: Grant VPN permission again")
        vpn = fd
        observer = NetworkObserver(service, prefs, initial)
        service.cancelNotification(NOTIFICATION_ERROR_ID)
        return fd.fd
    }

    override fun isStopping() = stopping

    override fun endAttempt() {
        observer?.close()
        observer = null
        try { vpn?.close() } catch (_: IOException) { }
        vpn = null
    }

    fun disconnect() {
        stopping = true
        // The Rust loop normally exits on its next poll. A stalled OS DNS
        // resolver or document provider must not keep the service foregrounded.
        Handler(Looper.getMainLooper()).postDelayed({
            if (!finished) service.close()
        }, 1500)
    }

    fun onServiceDestroyed() {
        stopping = true
    }
}
