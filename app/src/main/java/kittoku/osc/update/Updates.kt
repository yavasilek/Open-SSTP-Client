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
import java.util.concurrent.TimeUnit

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
    private val day = TimeUnit.DAYS.toMillis(1)
    private val worker = Executors.newSingleThreadExecutor()
    private val main = Handler(Looper.getMainLooper())
    private val versionPattern = Regex("[0-9]+\\.[0-9]+\\.[0-9]+")
    private var checking = false // main thread only

    fun ready(context: Context): String {
        val prefs = appPreferences(context)
        if (prefs.getInt(BUILD, -1) != BuildConfig.VERSION_CODE) return ""
        val version = prefs.getString(VERSION, "").orEmpty()
        return if (versionPattern.matches(version) && ReleaseFiles.apk(context, version).isFile)
            version else ""
    }

    private fun clear(context: Context, status: String) {
        appPreferences(context).edit().remove(VERSION).remove(HASH).remove(BUILD)
            .putString(STATUS, status).apply()
        context.getSystemService(android.app.NotificationManager::class.java).cancel(UpdateInstaller.ID)
    }

    fun schedule(context: Context) {
        val prefs = appPreferences(context)
        if (prefs.contains(VERSION) && ready(context).isEmpty()) clear(context, "")
        val scheduler = context.getSystemService(JobScheduler::class.java)
        if (!prefs.getBoolean(AUTO, true)) {
            scheduler.cancel(JOB)
            return
        }
        if (scheduler.allPendingJobs.none { it.id == JOB }) {
            val service = ComponentName(context, UpdateJob::class.java)
            scheduler.schedule(JobInfo.Builder(JOB, service)
                .setRequiredNetworkType(JobInfo.NETWORK_TYPE_ANY)
                .setPersisted(true).setPeriodic(day).build())
        }
        val elapsed = System.currentTimeMillis() - prefs.getLong(LAST, 0)
        if (elapsed !in 0 until day) check(context, automatic = true)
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
        if (checking || (automatic && !prefs.getBoolean(AUTO, true))) {
            main.post { finished?.invoke() }
            return
        }
        checking = true
        prefs.edit().putString(STATUS, "checking").putLong(LAST, System.currentTimeMillis()).apply()
        worker.execute {
            try {
                val plan = ReleaseFiles.latest()
                if (automatic && !prefs.getBoolean(AUTO, true)) {
                    status(app, "")
                    return@execute
                }
                if (plan == null) {
                    clear(app, "current")
                    return@execute
                }
                val version = plan.getString("version")
                val file = ReleaseFiles.apk(app, version)
                status(app, "downloading")
                if (ready(app) == version) {
                    ReleaseFiles.verify(app, file, version, prefs.getString(HASH, "").orEmpty())
                } else {
                    val sha = ReleaseFiles.fetch(app, plan)
                    prefs.edit().putString(VERSION, version).putString(HASH, sha)
                        .putInt(BUILD, BuildConfig.VERSION_CODE).apply()
                    file.parentFile?.listFiles()?.filter { it != file }?.forEach { it.delete() }
                }
                status(app, "ready")
                if (automatic && !prefs.getBoolean(AUTO, true)) return@execute
                if (Build.VERSION.SDK_INT >= 31 && allowed(app) &&
                    prefs.getBoolean(AUTO, true) && prefs.getBoolean(INSTALL, false) &&
                    !prefs.getBoolean(OscPrefKey.ROOT_STATE, false) &&
                    UpdateInstaller.submit(app, file)) return@execute
                UpdateInstaller.notifyReady(app)
            } catch (_: InvalidUpdate) {
                clear(app, "invalid")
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
                ReleaseFiles.verify(app, file, version, prefs.getString(HASH, "").orEmpty())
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
