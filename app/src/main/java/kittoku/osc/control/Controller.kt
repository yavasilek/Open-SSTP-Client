package kittoku.osc.control

import android.os.Handler
import android.os.Looper
import kittoku.osc.preference.appPreferences
import kittoku.osc.io.NativeClient
import kittoku.osc.io.NativePlatform
import kittoku.osc.service.NOTIFICATION_ERROR_ID
import kittoku.osc.service.NOTIFICATION_RECONNECT_ID
import kittoku.osc.service.SstpVpnService
import android.net.VpnService
import android.net.ConnectivityManager
import android.net.Network
import android.net.NetworkRequest
import android.net.NetworkCapabilities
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

    @Volatile private var control = 0L
    private val networks = service.getSystemService(ConnectivityManager::class.java)
    private var underlay: ConnectivityManager.NetworkCallback? = null

    fun start() {
        thread(name = "SSTP-service") {
            try {
                NativeClient.run(this, prefs)?.let { onNotice(it, false) }
            } catch (_: kittoku.osc.preference.StorageFailure) {
                onNotice(service.getString(kittoku.osc.R.string.storage_failure), false)
            } catch (e: Exception) {
                onNotice("VPN: " + errorDetail(e), false)
            } catch (_: LinkageError) {
                onNotice("VPN: Rust library unavailable", false)
            } finally {
                endAttempt()
                underlay?.let { runCatching { networks.unregisterNetworkCallback(it) } }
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

    override fun certificateFiles(directory: String) = certificates.files(directory)
    override fun trustedCertificates(uri: String) = certificates.load(uri)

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

    override fun onControl(id: Long) {
        control = id
        if (stopping) return NativeClient.signal(id, 0, -1)
        val request = NetworkRequest.Builder().addCapability(NetworkCapabilities.NET_CAPABILITY_INTERNET)
            .addCapability(NetworkCapabilities.NET_CAPABILITY_NOT_VPN).build()
        val callback = object : ConnectivityManager.NetworkCallback() {
            override fun onCapabilitiesChanged(network: Network, caps: NetworkCapabilities) {
                NativeClient.signal(id, network.networkHandle, when {
                    !caps.hasCapability(NetworkCapabilities.NET_CAPABILITY_VALIDATED) -> 0
                    caps.hasTransport(NetworkCapabilities.TRANSPORT_WIFI) -> 2
                    else -> 1
                })
            }
            override fun onLost(network: Network) = NativeClient.signal(id, network.networkHandle, 0)
        }
        runCatching { networks.registerNetworkCallback(request, callback) }.onSuccess { underlay = callback }
    }

    override fun endAttempt() {
        observer?.close()
        observer = null
        try { vpn?.close() } catch (_: IOException) { }
        vpn = null
    }

    fun disconnect() {
        stopping = true
        NativeClient.signal(control, 0, -1)
        // The Rust loop normally exits on its next poll. A stalled OS DNS
        // resolver or document provider must not keep the service foregrounded.
        Handler(Looper.getMainLooper()).postDelayed({
            if (!finished) service.close()
        }, 1500)
    }

    fun onServiceDestroyed() {
        stopping = true
        NativeClient.signal(control, 0, -1)
    }
}
