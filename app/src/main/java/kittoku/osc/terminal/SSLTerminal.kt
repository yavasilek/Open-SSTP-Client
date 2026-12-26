package kittoku.osc.terminal

import android.app.PendingIntent
import android.content.Intent
import android.os.Build
import android.util.Base64
import androidx.core.app.NotificationCompat
import androidx.documentfile.provider.DocumentFile
import kittoku.osc.ControlMessage
import kittoku.osc.R
import kittoku.osc.Result
import kittoku.osc.SharedBridge
import kittoku.osc.Where
import kittoku.osc.activity.BLANK_ACTIVITY_TYPE_SAVE_CERT
import kittoku.osc.activity.BlankActivity
import kittoku.osc.activity.EXTRA_KEY_CERT
import kittoku.osc.activity.EXTRA_KEY_FILENAME
import kittoku.osc.activity.EXTRA_KEY_TYPE
import kittoku.osc.preference.OscPrefKey
import kittoku.osc.preference.accessor.getBooleanPrefValue
import kittoku.osc.preference.accessor.getIntPrefValue
import kittoku.osc.preference.accessor.getSetPrefValue
import kittoku.osc.preference.accessor.getStringPrefValue
import kittoku.osc.preference.accessor.getURIPrefValue
import kittoku.osc.service.NOTIFICATION_CERTIFICATE_CHANNEL
import kittoku.osc.service.NOTIFICATION_CERTIFICATE_ID
import kotlinx.coroutines.Job
import kotlinx.coroutines.launch
import kotlinx.coroutines.sync.Mutex
import kotlinx.coroutines.sync.withLock
import java.io.BufferedInputStream
import java.io.EOFException
import java.io.InputStream
import java.io.OutputStream
import java.net.InetSocketAddress
import java.net.Socket
import java.net.SocketTimeoutException
import java.nio.ByteBuffer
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
import javax.net.ssl.SSLSession
import javax.net.ssl.SSLSocket
import javax.net.ssl.TrustManager
import javax.net.ssl.TrustManagerFactory


private const val HTTP_DELIMITER = "\r\n"
private const val HTTP_SUFFIX = "\r\n\r\n"

internal const val SSL_REQUEST_INTERVAL = 10_000L

internal class SSLTerminal(private val bridge: SharedBridge) {
    private val mutex = Mutex()

    private val socket = Socket()
    private lateinit var socketInputStream: InputStream
    private lateinit var socketOutputStream: OutputStream
    private lateinit var tlsSocket: SSLSocket

    private var jobInitialize: Job? = null

    private val doUseProxy = getBooleanPrefValue(OscPrefKey.PROXY_DO_USE_PROXY, bridge.prefs)
    private val sslHostname = getStringPrefValue(OscPrefKey.HOME_HOSTNAME, bridge.prefs).trim()
    private val sslPort = getIntPrefValue(OscPrefKey.SSL_PORT, bridge.prefs)
    private val selectedVersion = getStringPrefValue(OscPrefKey.SSL_VERSION, bridge.prefs)
    private val enabledSuites = getSetPrefValue(OscPrefKey.SSL_SUITES, bridge.prefs)

    internal fun initialize() {
        jobInitialize = bridge.service.scope.launch(bridge.handler) {
            if (!establishSSL()) return@launch

            if (!establishHttp()) return@launch

            bridge.controlMailbox.send(ControlMessage(Where.SSL, Result.PROCEEDED))
        }
    }

    private suspend fun createTrustManagers(): Array<TrustManager>? {
        val uri = getURIPrefValue(OscPrefKey.SSL_CERT_DIR, bridge.prefs)
        val document = uri?.let { DocumentFile.fromTreeUri(bridge.service, it) }
        if (document == null || !document.canRead()) {
            bridge.controlMailbox.send(ControlMessage(Where.CERT, Result.ERR_DIRECTORY_ACCESS))
            return null
        }

        val certFactory = CertificateFactory.getInstance("X.509")
        val keyStore = KeyStore.getDefaultType().let {
            KeyStore.getInstance(it)
        }
        keyStore.load(null, null)

        for (file in document.listFiles()) {
            if (file.isFile) {
                val stream = bridge.service.contentResolver.openInputStream(file.uri)
                if (stream == null) {
                    bridge.controlMailbox.send(ControlMessage(Where.CERT, Result.ERR_DIRECTORY_ACCESS))
                    return null
                }
                val ca = try {
                    stream.buffered().use { certFactory.generateCertificate(it) as X509Certificate }
                } catch (e: CertificateException) {
                    bridge.controlMailbox.send(ControlMessage(Where.CERT, Result.ERR_PARSING_FAILED, generateParsingCertLog(file.name, e)))

                    return null
                }

                keyStore.setCertificateEntry(file.name, ca)
            }
        }

        if (keyStore.size() == 0) {
            bridge.controlMailbox.send(ControlMessage(Where.CERT, Result.ERR_DIRECTORY_ACCESS))
            return null
        }

        val tmFactory = TrustManagerFactory.getDefaultAlgorithm().let {
            TrustManagerFactory.getInstance(it)
        }
        tmFactory.init(keyStore)

        return tmFactory.trustManagers
    }

    private suspend fun establishSSL(): Boolean {
        val sslContext = if (getBooleanPrefValue(OscPrefKey.SSL_DO_SPECIFY_CERT, bridge.prefs)) {
            val managers = createTrustManagers() ?: return false

            SSLContext.getInstance(selectedVersion).also {
                it.init(null, managers, null)
            }
        } else {
            SSLContext.getDefault()
        }

        val host = if (doUseProxy) getStringPrefValue(OscPrefKey.PROXY_HOSTNAME, bridge.prefs).trim() else sslHostname
        val port = if (doUseProxy) getIntPrefValue(OscPrefKey.PROXY_PORT, bridge.prefs) else sslPort
        socket.connect(InetSocketAddress(host, port), SSL_REQUEST_INTERVAL.toInt())
        if (!bridge.service.protect(socket)) {
            bridge.controlMailbox.send(ControlMessage(Where.IP, Result.ERR_VPN_PERMISSION))
            return false
        }
        socket.soTimeout = SSL_REQUEST_INTERVAL.toInt()
        if (doUseProxy && !establishProxy()) return false

        tlsSocket = sslContext.socketFactory.createSocket(socket, sslHostname, sslPort, true) as SSLSocket
        tlsSocket.useClientMode = true

        if (selectedVersion != "DEFAULT") {
            tlsSocket.enabledProtocols = arrayOf(selectedVersion)
        }

        if (getBooleanPrefValue(OscPrefKey.SSL_DO_SELECT_SUITES, bridge.prefs)) {
            val suites = tlsSocket.supportedCipherSuites.filter { it in enabledSuites }
            if (suites.isEmpty()) {
                bridge.controlMailbox.send(ControlMessage(Where.SSL, Result.ERR_OPTION_REJECTED))
                return false
            }
            tlsSocket.enabledCipherSuites = suites.toTypedArray()
        }

        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.N && getBooleanPrefValue(OscPrefKey.SSL_DO_USE_CUSTOM_SNI, bridge.prefs)) {
            tlsSocket.sslParameters = tlsSocket.sslParameters.also {
                it.serverNames = listOf(SNIHostName(getStringPrefValue(OscPrefKey.SSL_CUSTOM_SNI, bridge.prefs)))
            }
        }

        try {
            tlsSocket.startHandshake()
        } catch (error: SSLException) {
            val cause = generateSequence<Throwable>(error) { it.cause }
                .filterIsInstance<CertPathValidatorException>().firstOrNull() ?: throw error
            cause.certPath?.certificates?.firstOrNull()?.let { notifyUntrustedCertificate(it) }
            bridge.controlMailbox.send(ControlMessage(Where.CERT_PATH, Result.ERR_VERIFICATION_FAILED, generateCertPathLog(cause)))
            return false
        }

        if (getBooleanPrefValue(OscPrefKey.SSL_DO_VERIFY, bridge.prefs) &&
            !HttpsURLConnection.getDefaultHostnameVerifier().verify(sslHostname, tlsSocket.session)
        ) {
            bridge.controlMailbox.send(ControlMessage(Where.SSL, Result.ERR_VERIFICATION_FAILED))
            return false
        }

        // Keep any SSTP bytes read together with the final HTTP header.
        socketInputStream = BufferedInputStream(tlsSocket.inputStream)
        socketOutputStream = tlsSocket.outputStream
        return true
    }

    private suspend fun establishProxy(): Boolean {
        val username = getStringPrefValue(OscPrefKey.PROXY_USERNAME, bridge.prefs)
        val password = getStringPrefValue(OscPrefKey.PROXY_PASSWORD, bridge.prefs)

        val request = mutableListOf(
            "CONNECT ${sslHostname}:${sslPort} HTTP/1.1",
            "Host: ${sslHostname}:${sslPort}",
            "SSTPVERSION: 1.0"
        ).also {
            if (username.isNotEmpty() || password.isNotEmpty()) {
                val encoded = Base64.encode(
                    "$username:$password".toByteArray(Charsets.US_ASCII),
                    Base64.NO_WRAP
                ).toString(Charsets.US_ASCII)

                it.add("Proxy-Authorization: Basic $encoded")
            }
        }.joinToString(separator = HTTP_DELIMITER, postfix = HTTP_SUFFIX).toByteArray(Charsets.US_ASCII)

        socket.getOutputStream().apply {
            write(request)
            flush()
        }

        when (readHttpStatus(socket.getInputStream())) {
            200 -> return true
            403, 407 -> bridge.controlMailbox.send(ControlMessage(Where.PROXY, Result.ERR_AUTHENTICATION_FAILED))
            else -> bridge.controlMailbox.send(ControlMessage(Where.PROXY, Result.ERR_UNEXPECTED_MESSAGE))
        }
        return false
    }

    private suspend fun establishHttp(): Boolean {
        val request = arrayOf(
            "SSTP_DUPLEX_POST /sra_{BA195980-CD49-458b-9E23-C84EE0ADCD75}/ HTTP/1.1",
            "Content-Length: 18446744073709551615",
            "Host: $sslHostname",
            "SSTPCORRELATIONID: {${bridge.guid}}"
        ).joinToString(separator = HTTP_DELIMITER, postfix = HTTP_SUFFIX).toByteArray(Charsets.US_ASCII)

        socketOutputStream.write(request)
        socketOutputStream.flush()
        if (readHttpStatus(socketInputStream) != 200) {
            bridge.controlMailbox.send(ControlMessage(Where.SSTP_REQUEST, Result.ERR_UNEXPECTED_MESSAGE))
            return false
        }

        tlsSocket.soTimeout = 1_000
        return true
    }

    private fun generateParsingCertLog(filename: String?, exception: CertificateException): String {
        var log = "[FAILED FILE]\n$filename\n\n"

        log += "[STACK TRACE]\n${exception.stackTraceToString()}"

        return log
    }

    private fun generateCertPathLog(exception: CertPathValidatorException): String {
        var log = "[MESSAGE]\n${exception.message}\n\n"

        if (Build.VERSION.SDK_INT >= 24) {
            log += "[REASON]\n${exception.reason}\n\n"
        }

        log += "[CERT PATH]\n"
        exception.certPath?.certificates?.forEachIndexed { i, cert ->
            log += "-----CERT at $i-----\n"
            log += "$cert\n"
            log += "-----END CERT-----\n\n"
        }

        log += "[FAILED CERT INDEX]\n"
        log += if (exception.index == -1) "NOT DEFINED" else exception.index.toString()
        log += "\n\n"

        log += "[STACK TRACE]\n${exception.stackTraceToString()}"

        return log
    }

    private fun notifyUntrustedCertificate(cert: Certificate) {
        val basename = if (cert is X509Certificate) {
            cert.subjectX500Principal.name
        } else {
            "server"
        }

        val saveIntent = Intent(bridge.service, BlankActivity::class.java).also {
            it.putExtra(EXTRA_KEY_TYPE, BLANK_ACTIVITY_TYPE_SAVE_CERT)
            it.putExtra(EXTRA_KEY_CERT, cert.encoded)
            it.putExtra(EXTRA_KEY_FILENAME, "$basename.crt")
        }

        val pendingIntent = PendingIntent.getActivity(
            bridge.service,
            0,
            saveIntent,
            PendingIntent.FLAG_ONE_SHOT or PendingIntent.FLAG_IMMUTABLE
        )

        NotificationCompat.Builder(bridge.service, NOTIFICATION_CERTIFICATE_CHANNEL).also {
            it.priority = NotificationCompat.PRIORITY_DEFAULT
            it.setSmallIcon(R.drawable.ic_baseline_vpn_lock_24)
            it.setAutoCancel(true)
            it.setContentTitle("You can download the untrusted server certificate")
            it.setContentText("WARNING: untrusted certificates could have your device vulnerable")
            it.setStyle(NotificationCompat.BigTextStyle())
            it.setContentIntent(pendingIntent)
        }.build().also {
            bridge.service.tryNotify(it, NOTIFICATION_CERTIFICATE_ID)
        }
    }

    internal fun getSession(): SSLSession {
        return tlsSocket.session
    }

    internal fun getServerCertificate(): ByteArray {
        return tlsSocket.session.peerCertificates[0].encoded
    }

    internal fun getApplicationBufferSize(): Int {
        return tlsSocket.session.applicationBufferSize
    }

    internal fun receive(buffer: ByteBuffer) {
        buffer.compact()
        try {
            val read = socketInputStream.read(buffer.array(), buffer.position(), buffer.remaining())
            if (read < 0) throw EOFException()
            buffer.position(buffer.position() + read)
        } catch (_: SocketTimeoutException) {
            // Return to the read loop so it can service the SSTP and PPP echo timers.
        } finally {
            buffer.flip()
        }
    }

    internal suspend fun send(buffer: ByteBuffer) {
        mutex.withLock {
            socketOutputStream.write(buffer.array(), buffer.arrayOffset() + buffer.position(), buffer.remaining())
            socketOutputStream.flush()
            buffer.position(buffer.limit())
        }
    }

    internal fun close() {
        jobInitialize?.cancel()
        socket.close()
    }
}
