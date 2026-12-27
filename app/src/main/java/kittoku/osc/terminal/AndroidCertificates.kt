package kittoku.osc.terminal

import android.app.PendingIntent
import android.content.Intent
import android.net.Uri
import androidx.core.app.NotificationCompat
import androidx.documentfile.provider.DocumentFile
import kittoku.osc.R
import kittoku.osc.activity.BLANK_ACTIVITY_TYPE_SAVE_CERT
import kittoku.osc.activity.BlankActivity
import kittoku.osc.activity.EXTRA_KEY_CERT
import kittoku.osc.activity.EXTRA_KEY_FILENAME
import kittoku.osc.activity.EXTRA_KEY_TYPE
import kittoku.osc.service.NOTIFICATION_CERTIFICATE_CHANNEL
import kittoku.osc.service.NOTIFICATION_CERTIFICATE_ID
import kittoku.osc.service.SstpVpnService
import java.security.KeyStore
import java.security.cert.CertificateException
import java.security.cert.CertificateFactory
import javax.net.ssl.TrustManagerFactory
import javax.net.ssl.X509TrustManager

internal class PlatformFailure(val status: String) : Exception(status)

// Supply DER trust anchors only. The app's Android network security config
// includes system and user CAs. A selected SAF directory replaces both.
internal class AndroidCertificates(private val service: SstpVpnService) {
    fun load(directory: String): Array<ByteArray> {
        if (directory.isEmpty()) {
            val factory = TrustManagerFactory.getInstance(TrustManagerFactory.getDefaultAlgorithm())
            factory.init(null as KeyStore?)
            val manager = factory.trustManagers.filterIsInstance<X509TrustManager>().firstOrNull()
                ?: throw PlatformFailure("CERT: Cannot access Android trust store")
            return manager.acceptedIssuers.map { it.encoded }.toTypedArray()
        }

        val error = "CERT: Select the trusted certificates folder again in Advanced settings."
        val folder = DocumentFile.fromTreeUri(service, Uri.parse(directory))
        if (folder == null || !folder.canRead()) throw PlatformFailure(error)
        val factory = CertificateFactory.getInstance("X.509")
        val anchors = folder.listFiles().filter { it.isFile }.flatMap { file ->
            val stream = service.contentResolver.openInputStream(file.uri) ?: throw PlatformFailure(error)
            try {
                stream.buffered().use { input ->
                    factory.generateCertificates(input).map { it.encoded }
                }
            } catch (_: CertificateException) {
                throw PlatformFailure("CERT: ERR_PARSING_FAILED")
            }
        }
        if (anchors.isEmpty()) throw PlatformFailure(error)
        return anchors.toTypedArray()
    }

    fun offerDownload(der: ByteArray) {
        val save = Intent(service, BlankActivity::class.java)
            .putExtra(EXTRA_KEY_TYPE, BLANK_ACTIVITY_TYPE_SAVE_CERT)
            .putExtra(EXTRA_KEY_CERT, der)
            .putExtra(EXTRA_KEY_FILENAME, "server.crt")
        val pending = PendingIntent.getActivity(
            service, 0, save, PendingIntent.FLAG_CANCEL_CURRENT or PendingIntent.FLAG_IMMUTABLE
        )
        val notice = NotificationCompat.Builder(service, NOTIFICATION_CERTIFICATE_CHANNEL)
            .setSmallIcon(R.drawable.ic_baseline_vpn_lock_24)
            .setAutoCancel(true)
            .setContentTitle("Untrusted VPN server certificate")
            .setContentText("Save a copy for inspection. Verify it before trusting it.")
            .setContentIntent(pending)
            .build()
        service.tryNotify(notice, NOTIFICATION_CERTIFICATE_ID)
    }
}
