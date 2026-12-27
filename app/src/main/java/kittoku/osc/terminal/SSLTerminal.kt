package kittoku.osc.terminal

import android.app.PendingIntent
import android.content.Intent
import android.net.Uri
import org.json.JSONArray
import org.json.JSONObject
import android.os.Build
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
import java.io.BufferedInputStream
import java.io.InputStream
import java.io.OutputStream
import java.net.InetSocketAddress
import java.net.Socket
import java.net.SocketTimeoutException
import java.security.KeyStore
import java.security.cert.CertPathValidatorException
import java.security.cert.Certificate
import java.security.cert.CertificateException
import java.security.cert.CertificateFactory
import java.security.cert.X509Certificate
import javax.net.ssl.HttpsURLConnection
import javax.net.ssl.SNIHostName
import javax.net.ssl.SSLContext
import javax.net.ssl.SSLException
import javax.net.ssl.SSLSocket
import javax.net.ssl.TrustManager
import javax.net.ssl.TrustManagerFactory


internal class PlatformFailure(val status: String) : Exception(status)

// The Android trust store, SAF certificate access and protected socket stay
// on the platform. The Rust driver owns the HTTP and SSTP byte streams.
internal class SSLTerminal(private val service: SstpVpnService) {
    private val socket = Socket()
    private lateinit var input: InputStream
    private lateinit var output: OutputStream
    private lateinit var tls: SSLSocket

    fun connect(host: String, port: Int, timeout: Int, readTimeout: Int) {
        socket.connect(InetSocketAddress(host, port), timeout)
        if (!service.protect(socket)) throw PlatformFailure("VPN: Grant VPN permission again")
        socket.soTimeout = readTimeout
        input = socket.getInputStream()
        output = socket.getOutputStream()
    }

    private fun trustManagers(certDir: Uri): Array<TrustManager> {
        val error = "CERT: Select the trusted certificates folder again in Advanced settings."
        val directory = DocumentFile.fromTreeUri(service, certDir)
        if (directory == null || !directory.canRead()) throw PlatformFailure(error)
        val factory = CertificateFactory.getInstance("X.509")
        val store = KeyStore.getInstance(KeyStore.getDefaultType())
        store.load(null, null)
        directory.listFiles().filter { it.isFile }.forEachIndexed { index, file ->
            val stream = service.contentResolver.openInputStream(file.uri) ?: throw PlatformFailure(error)
            val certificate = try {
                stream.buffered().use { factory.generateCertificate(it) }
            } catch (_: CertificateException) {
                throw PlatformFailure("CERT: ERR_PARSING_FAILED")
            }
            store.setCertificateEntry(index.toString(), certificate)
        }
        if (store.size() == 0) throw PlatformFailure(error)
        return TrustManagerFactory.getInstance(TrustManagerFactory.getDefaultAlgorithm()).apply {
            init(store)
        }.trustManagers
    }

    fun prepareTls(host: String, port: Int, directory: String): ByteArray {
        val context = if (directory.isEmpty()) SSLContext.getDefault() else {
            SSLContext.getInstance("TLS").apply { init(null, trustManagers(Uri.parse(directory)), null) }
        }
        tls = context.socketFactory.createSocket(socket, host, port, true) as SSLSocket
        tls.useClientMode = true
        return JSONObject()
            .put("versions", JSONArray(tls.supportedProtocols.toList()))
            .put("suites", JSONArray(tls.supportedCipherSuites.toList()))
            .toString().toByteArray()
    }

    fun startTls(plan: ByteArray): ByteArray {
        val config = JSONObject(String(plan, Charsets.UTF_8))
        tls.soTimeout = config.getInt("handshake_ms")
        if (!config.isNull("version")) tls.enabledProtocols = arrayOf(config.getString("version"))
        config.optJSONArray("suites")?.let { suites ->
            tls.enabledCipherSuites = Array(suites.length(), suites::getString)
        }
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.N && !config.isNull("sni")) {
            tls.sslParameters = tls.sslParameters.also {
                it.serverNames = listOf(SNIHostName(config.getString("sni")))
            }
        }

        try {
            tls.startHandshake()
        } catch (error: SSLException) {
            val cause = generateSequence<Throwable>(error) { it.cause }.take(8)
                .filterIsInstance<CertPathValidatorException>().firstOrNull() ?: throw error
            cause.certPath?.certificates?.firstOrNull()?.let { notifyUntrustedCertificate(it) }
            throw PlatformFailure("CERT_PATH: ERR_VERIFICATION_FAILED")
        }
        if (config.getBoolean("verify") &&
            !HttpsURLConnection.getDefaultHostnameVerifier().verify(config.getString("host"), tls.session)
        ) {
            throw PlatformFailure("SSL: ERR_VERIFICATION_FAILED")
        }
        tls.soTimeout = config.getInt("read_ms")
        input = BufferedInputStream(tls.inputStream)
        output = tls.outputStream
        return tls.session.peerCertificates.first().encoded
    }

    fun session() = tls.session

    fun read(buffer: ByteArray, size: Int): Int = try {
        input.read(buffer, 0, size)
    } catch (_: SocketTimeoutException) {
        0
    }

    @Synchronized
    fun write(buffer: ByteArray, size: Int) {
        output.write(buffer, 0, size)
        output.flush()
    }

    fun close() {
        socket.close()
    }

    private fun notifyUntrustedCertificate(cert: Certificate) {
        val basename = if (cert is X509Certificate) {
            cert.subjectX500Principal.name
        } else {
            "server"
        }

        val saveIntent = Intent(service, BlankActivity::class.java).also {
            it.putExtra(EXTRA_KEY_TYPE, BLANK_ACTIVITY_TYPE_SAVE_CERT)
            it.putExtra(EXTRA_KEY_CERT, cert.encoded)
            it.putExtra(EXTRA_KEY_FILENAME, "$basename.crt")
        }

        val pendingIntent = PendingIntent.getActivity(
            service,
            0,
            saveIntent,
            PendingIntent.FLAG_ONE_SHOT or PendingIntent.FLAG_IMMUTABLE
        )

        NotificationCompat.Builder(service, NOTIFICATION_CERTIFICATE_CHANNEL).also {
            it.priority = NotificationCompat.PRIORITY_DEFAULT
            it.setSmallIcon(R.drawable.ic_baseline_vpn_lock_24)
            it.setAutoCancel(true)
            it.setContentTitle("You can download the untrusted server certificate")
            it.setContentText("WARNING: untrusted certificates could have your device vulnerable")
            it.setStyle(NotificationCompat.BigTextStyle())
            it.setContentIntent(pendingIntent)
        }.build().also {
            service.tryNotify(it, NOTIFICATION_CERTIFICATE_ID)
        }
    }
}
