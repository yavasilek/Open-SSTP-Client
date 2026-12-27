package kittoku.osc.control

import android.os.Build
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
import kittoku.osc.terminal.SSLTerminal
import java.io.IOException
import kotlin.concurrent.thread

// Android lifecycle and blocking platform calls. The same JNI invocation
// owns the session and every reconnect, off the main looper.
internal class Controller(private val service: SstpVpnService) : NativePlatform {
    private val prefs = PreferenceManager.getDefaultSharedPreferences(service)
    @Volatile private var socket: SSLTerminal? = null
    @Volatile private var stopping = false
    @Volatile private var finished = false
    private var observer: NetworkObserver? = null
    private var vpn: IPTerminal? = null

    fun start() {
        val snapshot = preferenceSnapshot(prefs)
        thread(name = "SSTP-service") {
            try {
                NativeClient.run(this, snapshot, Build.VERSION.SDK_INT)?.let { onNotice(it, false) }
            } catch (e: Exception) {
                onNotice("VPN: " + errorDetail(e), false)
            } catch (_: LinkageError) {
                onNotice("VPN: Rust library unavailable", false)
            } finally {
                snapshot.fill(0)
                closeSocket()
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

    override fun connectSocket(host: String, port: Int, timeout: Int, readTimeout: Int) {
        service.cancelNotification(NOTIFICATION_RECONNECT_ID)
        val current = SSLTerminal(service)
        socket = current
        if (stopping) throw PlatformFailure("VPN: Stopped")
        current.connect(host, port, timeout, readTimeout)
    }

    override fun prepareTls(host: String, port: Int, directory: String) =
        checkNotNull(socket).prepareTls(host, port, directory)

    override fun startTls(plan: ByteArray) = checkNotNull(socket).startTls(plan)
    override fun readNetwork(buffer: ByteArray, size: Int) = checkNotNull(socket).read(buffer, size)
    override fun writeNetwork(buffer: ByteArray, size: Int) = checkNotNull(socket).write(buffer, size)

    override fun openTunnel(plan: ByteArray): Int {
        if (stopping) throw PlatformFailure("VPN: Stopped")
        val current = IPTerminal(service)
        vpn = current
        val fd = current.open(plan)
        observer = NetworkObserver(service, prefs, checkNotNull(socket).session(), current)
        service.cancelNotification(NOTIFICATION_ERROR_ID)
        return fd
    }

    override fun isStopping() = stopping

    override fun closeSocket() {
        try { socket?.close() } catch (_: IOException) { }
    }

    override fun endAttempt() {
        observer?.close()
        observer = null
        try { vpn?.close() } catch (_: IOException) { }
        vpn = null
        socket = null
    }

    fun disconnect() {
        stopping = true
        // Give the native driver a read timeout to send Call Disconnect.
        // Android must also be able to stop a blocked platform handshake.
        Handler(Looper.getMainLooper()).postDelayed({
            if (!finished) {
                closeSocket()
                service.close()
            }
        }, 1500)
    }

    fun onServiceDestroyed() {
        stopping = true
        closeSocket()
    }
}
