package kittoku.osc.control

import android.os.Handler
import android.os.Looper
import androidx.preference.PreferenceManager
import kittoku.osc.io.NativeClient
import kittoku.osc.io.NativePlatform
import kittoku.osc.preference.preferenceSnapshot
import kittoku.osc.service.NOTIFICATION_ERROR_ID
import kittoku.osc.service.NOTIFICATION_RECONNECT_CHANNEL
import kittoku.osc.service.NOTIFICATION_RECONNECT_ID
import kittoku.osc.service.SstpVpnService
import kittoku.osc.terminal.IPTerminal
import kittoku.osc.terminal.PlatformFailure
import kittoku.osc.terminal.AndroidCertificates
import java.io.IOException
import kotlin.concurrent.thread

// Android lifecycle and blocking platform calls. The same JNI invocation
// owns the session and every reconnect, off the main looper.
internal class Controller(private val service: SstpVpnService) : NativePlatform {
    private val prefs = PreferenceManager.getDefaultSharedPreferences(service)
    private val certificates = AndroidCertificates(service)
    @Volatile private var stopping = false
    @Volatile private var finished = false
    private var observer: NetworkObserver? = null
    private var vpn: IPTerminal? = null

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
        if (retry) service.notifyMessage(message, NOTIFICATION_RECONNECT_ID, NOTIFICATION_RECONNECT_CHANNEL)
        else service.notifyError(message)
        service.logWriter?.write(message)
    }

    override fun protectSocket(fd: Int): Boolean {
        service.cancelNotification(NOTIFICATION_RECONNECT_ID)
        return !stopping && service.protect(fd)
    }

    override fun trustedCertificates(directory: String) = certificates.load(directory)

    override fun onUntrustedCertificate(der: ByteArray) = certificates.offerDownload(der)

    override fun openTunnel(plan: ByteArray, protocol: String, suite: String): Int {
        if (stopping) throw PlatformFailure("VPN: Stopped")
        val current = IPTerminal(service)
        vpn = current
        val fd = current.open(plan)
        observer = NetworkObserver(service, prefs, protocol, suite, current)
        service.cancelNotification(NOTIFICATION_ERROR_ID)
        return fd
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
