package kittoku.osc.update

import android.app.Activity
import android.app.job.JobInfo
import android.app.job.JobScheduler
import android.content.ComponentName
import android.content.Context
import android.content.Intent
import android.net.Uri
import android.os.Build
import android.os.Handler
import android.os.Looper
import android.provider.Settings
import android.widget.Toast
import androidx.core.content.FileProvider
import kittoku.osc.BuildConfig
import kittoku.osc.R
import kittoku.osc.preference.OscPrefKey
import kittoku.osc.preference.appPreferences
import java.util.concurrent.Executors
import kittoku.osc.io.NativeClient
import org.json.JSONObject

internal object Updates {
    const val AUTO = "AUTO_UPDATE"
    const val INSTALL = "AUTO_INSTALL"
    const val STATUS = "UPDATE_STATUS"
    const val OPEN = "kittoku.osc.updates"
    const val PERMISSION = 15
    private const val JOB = 105
    private const val LAST = "UPDATE_LAST"
    private const val HASH = "UPDATE_SHA256"
    private const val VERSION = "UPDATE_VERSION"
    private const val BUILD = "UPDATE_FROM_BUILD"
    private val worker = Executors.newSingleThreadExecutor()
    private val main = Handler(Looper.getMainLooper())
    private var checking = false // main thread only

    private fun policy(context: Context): JSONObject {
        if (!NativeClient.available) return JSONObject()
        val prefs = appPreferences(context)
        val data = JSONObject().put("installed", BuildConfig.VERSION_NAME)
            .put("version", prefs.getString(VERSION, ""))
            .put("from", prefs.getInt(BUILD, -1)).put("build", BuildConfig.VERSION_CODE)
            .put("enabled", prefs.getBoolean(AUTO, true)).put("unattended", prefs.getBoolean(INSTALL, false))
            .put("vpn", prefs.getBoolean(OscPrefKey.ROOT_STATE, false)).put("sdk", Build.VERSION.SDK_INT)
            .put("last", prefs.getLong(LAST, 0)).put("now", System.currentTimeMillis())
            .put("directory", ReleaseFiles.directory(context).absolutePath)
        return NativeClient.updatePolicy(data.toString().toByteArray())?.let { JSONObject(String(it)) } ?: JSONObject()
    }

    fun ready(context: Context): String = policy(context).optString("ready", "")

    fun canSubmit(context: Context) = policy(context).optBoolean("submit", false) && allowed(context)

    private fun clear(context: Context, status: String) {
        appPreferences(context).edit().remove(VERSION).remove(HASH).remove(BUILD)
            .putString(STATUS, status).apply()
        context.getSystemService(android.app.NotificationManager::class.java).cancel(UpdateInstaller.ID)
    }

    fun schedule(context: Context) {
        val prefs = appPreferences(context)
        val plan = policy(context)
        val period = plan.optLong("period", 0)
        if (prefs.contains(VERSION) && plan.optString("ready", "").isEmpty()) clear(context, "")
        val scheduler = context.getSystemService(JobScheduler::class.java)
        if (period == 0L) {
            scheduler.cancel(JOB)
            return
        }
        if (scheduler.allPendingJobs.none { it.id == JOB }) {
            val service = ComponentName(context, UpdateJob::class.java)
            scheduler.schedule(JobInfo.Builder(JOB, service)
                .setRequiredNetworkType(JobInfo.NETWORK_TYPE_ANY)
                .setPersisted(true).setPeriodic(period).build())
        }
        if (plan.optBoolean("due", false)) check(context, automatic = true)
    }

    fun automatic(context: Context, on: Boolean) {
        val edit = appPreferences(context).edit().putBoolean(AUTO, on)
        if (!on) edit.putBoolean(INSTALL, false)
        edit.apply()
        schedule(context)
    }

    private fun allowed(context: Context) =
        Build.VERSION.SDK_INT < 26 || context.packageManager.canRequestPackageInstalls()

    private fun permission(activity: Activity, request: Int) {
        activity.startActivityForResult(Intent(Settings.ACTION_MANAGE_UNKNOWN_APP_SOURCES,
            Uri.parse("package:" + activity.packageName)), request)
    }

    fun unattended(activity: Activity, on: Boolean) {
        if (Build.VERSION.SDK_INT < 31) return
        if (on && !allowed(activity)) {
            permission(activity, PERMISSION + 1)
            return
        }
        appPreferences(activity).edit().putBoolean(INSTALL, on).apply()
        if (on && ready(activity).isNotEmpty()) check(activity, automatic = true)
    }

    fun permissionResult(activity: Activity, request: Int) {
        if (!allowed(activity)) return
        if (request == PERMISSION) install(activity) else unattended(activity, true)
    }

    private fun status(context: Context, state: String) =
        appPreferences(context).edit().putString(STATUS, state).apply()

    fun check(context: Context, automatic: Boolean = false, finished: (() -> Unit)? = null) {
        val app = context.applicationContext
        val prefs = appPreferences(app)
        if (!NativeClient.available || checking || (automatic && !prefs.getBoolean(AUTO, true))) {
            main.post { finished?.invoke() }
            return
        }
        checking = true
        prefs.edit().putString(STATUS, "checking").putLong(LAST, System.currentTimeMillis()).apply()
        worker.execute {
            try {
                val result = ReleaseFiles(app, automatic).run(ready(app), prefs.getString(HASH, "").orEmpty())
                val state = result.getString("status")
                when (state) {
                    "current", "invalid" -> clear(app, state)
                    "ready" -> {
                        val version = result.getString("version")
                        prefs.edit().putString(VERSION, version).putString(HASH, result.getString("hash"))
                            .putInt(BUILD, BuildConfig.VERSION_CODE).putString(STATUS, state).apply()
                        if (automatic && !prefs.getBoolean(AUTO, true)) return@execute
                        if (Build.VERSION.SDK_INT >= 31 && canSubmit(app) &&
                            UpdateInstaller.submit(app, ReleaseFiles.apk(app, version))) return@execute
                        UpdateInstaller.notifyReady(app)
                    }
                    else -> status(app, state)
                }
            } catch (_: Exception) {
                status(app, "failed")
            } finally {
                main.post {
                    checking = false
                    finished?.invoke()
                }
            }
        }
    }

    fun install(activity: Activity) {
        val version = ready(activity)
        if (version.isEmpty()) return
        if (!allowed(activity)) return permission(activity, PERMISSION)
        val app = activity.applicationContext
        val prefs = appPreferences(app)
        worker.execute {
            try {
                val file = ReleaseFiles.apk(app, version)
                val result = ReleaseFiles(app, false).run(version, prefs.getString(HASH, "").orEmpty(), true)
                if (result.getString("status") != "verified") {
                    clear(app, "invalid")
                    return@execute
                }
                val uri = FileProvider.getUriForFile(app, app.packageName + ".updates", file)
                main.post {
                    if (!activity.isDestroyed && !activity.isFinishing && version == ready(app) &&
                        !prefs.getBoolean(OscPrefKey.ROOT_STATE, false)) {
                        try {
                            activity.startActivity(Intent(Intent.ACTION_VIEW)
                                .setDataAndType(uri, "application/vnd.android.package-archive")
                                .addFlags(Intent.FLAG_GRANT_READ_URI_PERMISSION))
                        } catch (_: RuntimeException) {
                            Toast.makeText(app, R.string.unavailable, Toast.LENGTH_LONG).show()
                        }
                    }
                }
            } catch (_: Exception) {
                clear(app, "invalid")
            }
        }
    }
}
