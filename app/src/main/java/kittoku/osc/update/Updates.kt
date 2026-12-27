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
    private val worker = Executors.newSingleThreadExecutor()
    private val main = Handler(Looper.getMainLooper())
    private var checking = false // main thread only

    private fun action(context: Context, command: String, files: ReleaseFiles? = null): String {
        if (!NativeClient.available) return ""
        return NativeClient.update(appPreferences(context), files, command, BuildConfig.VERSION_NAME,
            BuildConfig.VERSION_CODE, Build.VERSION.SDK_INT, Build.SUPPORTED_ABIS.firstOrNull() == "arm64-v8a",
            ReleaseFiles.directory(context).absolutePath)
    }

    fun ready(context: Context) = action(context, "ready")
    fun canSubmit(context: Context) = action(context, "submit").isNotEmpty() && allowed(context)

    private fun cancelNotice(context: Context) =
        context.getSystemService(android.app.NotificationManager::class.java).cancel(UpdateInstaller.ID)

    fun schedule(context: Context) {
        if (!NativeClient.available) return
        val app = context.applicationContext
        worker.execute { action(app, "cleanup") }
        val plan = JSONObject(action(context, "schedule"))
        val period = plan.getLong("period")
        if (plan.getBoolean("cancel")) cancelNotice(context)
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
        if (plan.optBoolean("resume")) afterVpnStopped(context)
        else if (plan.optBoolean("due")) check(context, automatic = true)
    }

    fun automatic(context: Context, on: Boolean) {
        action(context, if (on) "enable" else "disable")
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
        if (action(activity, if (on) "unattended" else "confirm") == "check") check(activity, automatic = true)
    }

    fun permissionResult(activity: Activity, request: Int) {
        if (!allowed(activity)) return
        if (request == PERMISSION) install(activity) else unattended(activity, true)
    }

    fun check(context: Context, automatic: Boolean = false, finished: (() -> Unit)? = null) {
        val app = context.applicationContext
        if (checking || action(app, if (automatic) "begin_auto" else "begin") != "check") {
            main.post { finished?.invoke() }
            return
        }
        checking = true
        process(app, if (automatic) "background" else "check") {
            checking = false
            finished?.invoke()
        }
    }

    fun afterVpnStopped(context: Context) = process(context.applicationContext, "resume")

    private fun process(app: Context, command: String, finished: (() -> Unit)? = null) {
        worker.execute {
            try {
                when (val result = action(app, "work:$command", ReleaseFiles(app))) {
                    "" -> Unit
                    "cancel" -> cancelNotice(app)
                    "notify" -> UpdateInstaller.notifyReady(app)
                    else -> if (Build.VERSION.SDK_INT >= 31 && allowed(app) &&
                        UpdateInstaller.submit(app, ReleaseFiles.apk(app, result))) {
                        action(app, "submitted")
                        cancelNotice(app)
                    } else UpdateInstaller.notifyReady(app)
                }
            } catch (_: Exception) {
                action(app, "failed")
            } finally {
                if (finished != null) main.post { finished() }
            }
        }
    }

    fun install(activity: Activity) {
        val version = action(activity, "manual")
        if (version.isEmpty()) return
        if (!allowed(activity)) return permission(activity, PERMISSION)
        val app = activity.applicationContext
        worker.execute {
            try {
                val file = ReleaseFiles.apk(app, version)
                if (action(app, "verify", ReleaseFiles(app)) != "verified") {
                    cancelNotice(app)
                    return@execute
                }
                val uri = FileProvider.getUriForFile(app, app.packageName + ".updates", file)
                main.post {
                    if (!activity.isDestroyed && !activity.isFinishing && version == action(app, "manual")) {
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
                action(app, "failed")
            }
        }
    }
}
