package kittoku.osc.terminal

import android.app.PendingIntent
import android.content.Intent
import android.net.Uri
import kittoku.osc.service.notification
import androidx.documentfile.provider.DocumentFile
import kittoku.osc.R
import kittoku.osc.activity.BlankActivity
import kittoku.osc.activity.EXTRA_KEY_CERT
import kittoku.osc.activity.EXTRA_KEY_FILENAME
import kittoku.osc.service.NOTIFICATION_CERTIFICATE_CHANNEL
import kittoku.osc.service.NOTIFICATION_CERTIFICATE_ID
import kittoku.osc.service.SstpVpnService
import java.security.KeyStore
import java.security.cert.Certificate
import java.security.cert.CertificateException
import java.security.cert.CertificateFactory
import javax.net.ssl.TrustManagerFactory
import javax.net.ssl.X509TrustManager

internal class PlatformFailure(val status: String) : Exception(status)

// Supply DER trust anchors only. The app's Android network security config
// includes system and user CAs. A selected SAF directory replaces both.
internal class AndroidCertificates(private val service: SstpVpnService) {
    private val error = "CERT: Select the trusted certificates folder again in Advanced settings."
    fun files(directory: String): Iterator<String> {
        val folder = DocumentFile.fromTreeUri(service, Uri.parse(directory))
        if (folder == null || !folder.canRead()) throw PlatformFailure(error)
        return folder.listFiles().asSequence().filter { it.isFile }.map { it.uri.toString() }.iterator()
    }

    fun load(uri: String): Iterator<Certificate> {
        if (uri.isEmpty()) {
            val factory = TrustManagerFactory.getInstance(TrustManagerFactory.getDefaultAlgorithm())
            factory.init(null as KeyStore?)
            val manager = factory.trustManagers.filterIsInstance<X509TrustManager>().firstOrNull()
                ?: throw PlatformFailure("CERT: Cannot access Android trust store")
            return manager.acceptedIssuers.iterator()
        }
        val stream = service.contentResolver.openInputStream(Uri.parse(uri)) ?: throw PlatformFailure(error)
        return try {
            stream.buffered().use { CertificateFactory.getInstance("X.509").generateCertificates(it).iterator() }
        } catch (_: CertificateException) {
            throw PlatformFailure("CERT: ERR_PARSING_FAILED")
        }
    }

    fun offerDownload(der: ByteArray) {
        val save = Intent(service, BlankActivity::class.java)
            .putExtra(EXTRA_KEY_CERT, der)
            .putExtra(EXTRA_KEY_FILENAME, "server.crt")
        val pending = PendingIntent.getActivity(
            service, 0, save, PendingIntent.FLAG_CANCEL_CURRENT or PendingIntent.FLAG_IMMUTABLE
        )
        val notice = service.notification(NOTIFICATION_CERTIFICATE_CHANNEL)
            .setSmallIcon(R.drawable.ic_baseline_vpn_lock_24)
            .setAutoCancel(true)
            .setContentTitle("Untrusted VPN server certificate")
            .setContentText("Save a copy for inspection. Verify it before trusting it.")
            .setContentIntent(pending)
            .build()
        service.tryNotify(notice, NOTIFICATION_CERTIFICATE_ID)
    }
}
