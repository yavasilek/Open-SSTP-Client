package kittoku.osc.control

import androidx.preference.PreferenceManager
import kittoku.osc.io.NativeClient
import kittoku.osc.preference.OscPrefKey
import kittoku.osc.preference.accessor.getBooleanPrefValue
import kittoku.osc.preference.accessor.getIntPrefValue
import kittoku.osc.preference.accessor.resetReconnectionLife
import kittoku.osc.preference.serializeProfile
import kittoku.osc.service.NOTIFICATION_ERROR_ID
import kittoku.osc.service.SstpVpnService
import kittoku.osc.terminal.IPTerminal
import kittoku.osc.terminal.PlatformFailure
import kittoku.osc.terminal.SSLTerminal
import kotlinx.coroutines.Job
import kotlinx.coroutines.NonCancellable
import kotlinx.coroutines.delay
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext
import java.io.IOException
import java.util.concurrent.atomic.AtomicBoolean

// JNI callbacks are synchronous on two IO workers. The protocol and the
// uplink have separate buffers and serialize their writes to the TLS stream.
internal class Controller(private val service: SstpVpnService) {
    private val prefs = PreferenceManager.getDefaultSharedPreferences(service)
    private val socket = SSLTerminal(service, prefs)
    private val vpn = IPTerminal(service)
    private val snapshot = serializeProfile(prefs).toByteArray()
    private val stopping = AtomicBoolean(false)
    @Volatile private var finished = false
    @Volatile private var stage = "SSL"
    @Volatile private var uplinkFailure: String? = null
    private var observer: NetworkObserver? = null
    private var uplink: Job? = null

    fun launchJobMain() {
        service.scope.launch {
            val error = try {
                if (stopping.get()) null else NativeClient.run(this@Controller, snapshot)
            } catch (e: Exception) {
                describe(e, stage)
            } catch (_: LinkageError) {
                "VPN: Rust library unavailable"
            } finally {
                snapshot.fill(0)
                finished = true
                closeSocket()
                // Rust may still be duplicating the Android descriptor on
                // its other worker. Keep the original alive until it exits.
                withContext(NonCancellable) { uplink?.join() }
                closeResources()
            }
            val failure = uplinkFailure ?: error
            if (!stopping.get() && failure != null) {
                service.notifyError(failure)
                try { service.logWriter?.report(failure) } catch (_: IOException) { }
                if (getBooleanPrefValue(OscPrefKey.RECONNECTION_ENABLED, prefs) &&
                    getIntPrefValue(OscPrefKey.RECONNECTION_LIFE, prefs) > 0 && !stopping.get()
                ) {
                    service.launchJobReconnect()
                    return@launch
                }
            }
            service.close()
        }
    }

    private fun describe(error: Exception, operation: String): String {
        if (error is PlatformFailure) return error.status
        val causes = generateSequence<Throwable>(error) { it.cause }.take(4)
            .map { it.javaClass.simpleName }.distinct().joinToString(" / ")
        return "$operation: $causes"
    }

    fun connectSocket(host: String, port: Int) = socket.connect(host, port)

    fun startTls(host: String, port: Int): ByteArray {
        val certificate = socket.startTls(host, port)
        stage = "SSTP_REQUEST"
        return certificate
    }

    fun readNetwork(buffer: ByteArray, size: Int): Int =
        if (stopping.get()) -2 else socket.read(buffer, size)

    fun writeNetwork(buffer: ByteArray, size: Int) = socket.write(buffer, size)

    @Synchronized
    fun openTunnel(plan: ByteArray): Int {
        if (stopping.get()) throw PlatformFailure("VPN: Stopped")
        stage = "IP"
        val fd = vpn.open(plan)
        observer = NetworkObserver(service, prefs, socket.session(), vpn.apps)
        service.cancelNotification(NOTIFICATION_ERROR_ID)
        resetReconnectionLife(prefs)
        stage = "SSTP_CONTROL"
        uplink = service.scope.launch {
            val error = try {
                NativeClient.pump(this@Controller, fd, vpn.mtu, vpn.ipv4, vpn.ipv6)
            } catch (e: Exception) {
                describe(e, "OUTGOING")
            } catch (_: LinkageError) {
                "OUTGOING: Rust library unavailable"
            }
            if (error != null && !stopping.get() && !finished) {
                uplinkFailure = error
                closeSocket()
            }
        }
        return fd
    }

    fun isStopping(): Boolean = stopping.get() || finished

    fun disconnect(): Boolean {
        stopping.set(true)
        if (finished) return false
        // Allow one read timeout for a graceful SSTP disconnect. A blocked
        // handshake or write must not prevent Android from releasing the VPN.
        service.scope.launch {
            delay(1500)
            if (!finished) {
                closeSocket()
                service.close()
            }
        }
        return true
    }

    fun onServiceDestroyed() {
        stopping.set(true)
        closeSocket()
    }

    private fun closeSocket() {
        try { socket.close() } catch (_: IOException) { }
    }

    @Synchronized
    private fun closeResources() {
        observer?.close()
        observer = null
        try { vpn.close() } catch (_: IOException) { }
    }
}
