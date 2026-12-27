package kittoku.osc.service

import android.Manifest
import android.app.Notification
import android.app.NotificationChannel
import android.app.NotificationManager
import android.app.PendingIntent
import android.content.ComponentName
import android.content.Context
import android.content.Intent
import android.content.SharedPreferences
import android.content.pm.PackageManager
import android.net.Uri
import android.net.VpnService
import android.os.Build
import android.service.quicksettings.TileService
import androidx.documentfile.provider.DocumentFile
import kittoku.osc.R
import kittoku.osc.update.Updates
import kittoku.osc.control.Controller
import kittoku.osc.io.NativeClient
import kittoku.osc.preference.appPreferences
import java.io.OutputStream

internal const val ACTION_VPN_CONNECT = "kittoku.osc.connect"
internal const val ACTION_VPN_DISCONNECT = "kittoku.osc.disconnect"
internal const val NOTIFICATION_ERROR_ID = 1
internal const val NOTIFICATION_RECONNECT_ID = 2
private const val DISCONNECT_ID = 3
internal const val NOTIFICATION_CERTIFICATE_ID = 4
internal const val NOTIFICATION_CERTIFICATE_CHANNEL = "CERTIFICATE"
private const val ERROR = "ERROR"
private const val RECONNECT = "RECONNECT"
private const val DISCONNECT = "DISCONNECT"

@Suppress("DEPRECATION")
internal fun Context.notification(channel: String) = if (Build.VERSION.SDK_INT >= 26)
    Notification.Builder(this, channel) else Notification.Builder(this)

internal fun Context.requestTileRefresh() {
    if (Build.VERSION.SDK_INT >= 26) {
        TileService.requestListeningState(this, ComponentName(this, SstpTileService::class.java))
    }
}

internal fun Context.dispatchVpn(action: String) {
    val intent = Intent(this, SstpVpnService::class.java).setAction(action)
    if (action == ACTION_VPN_CONNECT && Build.VERSION.SDK_INT >= 26) startForegroundService(intent)
    else startService(intent)
}

internal class SstpVpnService : VpnService() {
    companion object {
        fun reconcile(prefs: SharedPreferences) {
            if (NativeClient.available) NativeClient.service(prefs, "reconcile", "")
        }
    }

    private val prefs by lazy { appPreferences(this) }
    private val notifications by lazy { getSystemService(NotificationManager::class.java) }
    internal var logWriter: OutputStream? = null
    private var controller: Controller? = null

    override fun onCreate() {
        super.onCreate()
        if (NativeClient.available) NativeClient.service(prefs,"created","")
    }

    override fun onStartCommand(intent: Intent?, flags: Int, startId: Int): Int {
        if (intent?.action != ACTION_VPN_CONNECT || !NativeClient.available) {
            controller?.disconnect() ?: close()
            return START_NOT_STICKY
        }
        if (controller != null) return START_STICKY
        foreground()
        cancelNotification(NOTIFICATION_ERROR_ID)
        NativeClient.service(prefs, "start", "")?.let { directory ->
            try {
                val folder = DocumentFile.fromTreeUri(this, Uri.parse(directory))
                val file = folder?.createFile("text/plain", NativeClient.log(null))
                logWriter = file?.let { contentResolver.openOutputStream(it.uri, "wa")?.buffered() }
                if (logWriter == null) notifyError("LOG: Cannot open the log file.")
            } catch (_: Exception) {
                notifyError("LOG: Select the log folder again in Advanced settings.")
            }
        }
        writeLog("Establish VPN connection")
        requestTileRefresh()
        controller = Controller(this).also { it.start() }
        return START_STICKY
    }

    @Synchronized
    fun writeLog(message: String) {
        // A revoked document grant must never stop the VPN.
        val stream = logWriter ?: return
        try {
            stream.write(NativeClient.log(message).toByteArray())
        } catch (_: Exception) {
            runCatching { stream.close() }
            logWriter = null
        }
    }

    @Suppress("DEPRECATION")
    private fun foreground() {
        if (Build.VERSION.SDK_INT >= 26) {
            notifications.createNotificationChannels(listOf(ERROR, RECONNECT, DISCONNECT, NOTIFICATION_CERTIFICATE_CHANNEL)
                .map { NotificationChannel(it, it, NotificationManager.IMPORTANCE_DEFAULT) })
        }
        val stop = PendingIntent.getService(this, 0,
            Intent(this, SstpVpnService::class.java).setAction(ACTION_VPN_DISCONNECT),
            PendingIntent.FLAG_ONE_SHOT or PendingIntent.FLAG_IMMUTABLE)
        startForeground(DISCONNECT_ID, notification(DISCONNECT)
            .setOngoing(true).setAutoCancel(true).setSmallIcon(R.drawable.ic_baseline_vpn_lock_24)
            .addAction(R.drawable.ic_baseline_close_24, DISCONNECT, stop).build())
    }

    internal fun notifyError(message: String, retry: Boolean = false) {
        if (!retry) NativeClient.service(prefs, "error", message)
        val notice = notification(if (retry) RECONNECT else ERROR)
            .setSmallIcon(R.drawable.ic_baseline_vpn_lock_24).setContentText(message)
            .setAutoCancel(true).build()
        tryNotify(notice, if (retry) NOTIFICATION_RECONNECT_ID else NOTIFICATION_ERROR_ID)
    }

    internal fun tryNotify(notification: Notification, id: Int) {
        if (Build.VERSION.SDK_INT < 33 || checkSelfPermission(Manifest.permission.POST_NOTIFICATIONS) ==
            PackageManager.PERMISSION_GRANTED) notifications.notify(id, notification)
    }

    internal fun cancelNotification(id: Int) = notifications.cancel(id)

    @Suppress("DEPRECATION")
    internal fun close() {
        if (Build.VERSION.SDK_INT >= 24) stopForeground(STOP_FOREGROUND_REMOVE) else stopForeground(true)
        stopSelf()
    }

    override fun onDestroy() {
        cancelNotification(NOTIFICATION_RECONNECT_ID)
        controller?.onServiceDestroyed()
        controller = null
        synchronized(this) {
            writeLog("Terminate VPN connection")
            runCatching { logWriter?.close() }
            logWriter = null
        }
        if (NativeClient.available) {
            NativeClient.service(prefs, "stop", "")
            Updates.afterVpnStopped(this)
        }
        requestTileRefresh()
        super.onDestroy()
    }
}
