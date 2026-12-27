package kittoku.osc.activity

import android.Manifest
import android.app.Activity
import android.app.AlertDialog
import android.app.StatusBarManager
import android.content.ActivityNotFoundException
import android.content.ComponentName
import android.content.DialogInterface
import android.content.Intent
import android.content.SharedPreferences
import android.content.pm.PackageManager
import android.content.res.Configuration
import android.graphics.drawable.Icon
import android.net.Uri
import android.net.VpnService
import android.os.Build
import android.os.Bundle
import android.os.Handler
import android.os.Looper
import kittoku.osc.service.requestTileRefresh
import kittoku.osc.service.dispatchVpn
import android.view.View
import android.view.WindowManager
import android.widget.EditText
import android.widget.ScrollView
import android.widget.Toast
import androidx.core.view.ViewCompat
import androidx.core.view.WindowCompat
import androidx.core.view.WindowInsetsCompat
import kittoku.osc.BuildConfig
import kittoku.osc.R
import kittoku.osc.control.LiveConnection
import kittoku.osc.io.NativeClient
import kittoku.osc.preference.OscPrefKey
import kittoku.osc.preference.appPreferences
import kittoku.osc.preference.StorageFailure
import kittoku.osc.update.Updates
import kittoku.osc.preference.getInstalledAppInfos
import kittoku.osc.service.ACTION_VPN_CONNECT
import kittoku.osc.service.ACTION_VPN_DISCONNECT
import kittoku.osc.service.SstpTileService
import kittoku.osc.service.SstpVpnService
import android.widget.TextView
import java.util.Locale
import kotlin.concurrent.thread

private const val VPN = 10
private const val IMPORT = 11
private const val EXPORT = 12
private const val CERTS = 13
private const val LOGS = 14

/** Android lifecycle, event listeners and system intents for the Rust renderer. */
class MainActivity : Activity(), View.OnClickListener, DialogInterface.OnClickListener,
    SharedPreferences.OnSharedPreferenceChangeListener {
    private val prefs by lazy { appPreferences(this) }
    // A non-persistent handle. Draft contents never enter an Android Bundle.
    private var editor = 0L
    private var pending = ""
    private val handler = Handler(Looper.getMainLooper())
    private var route = "home"
    private var scroll: ScrollView? = null
    private var initialY = 0
    private var backgroundApps: Boolean? = null
    private var appQuery = 0
    private var dialog: AlertDialog? = null
    private var readDialog: ((Int) -> Unit)? = null
    private var started = false
    private var needsRefresh = false
    private val render = Runnable {
        needsRefresh = false
        if (started && !isFinishing && !isDestroyed) event("render")
    }

    private var metrics: Array<TextView?>? = null
    private external fun nativeTick(labels: Array<TextView?>, started: Long, ru: Boolean): Long
    fun publicIp() = LiveConnection.current.get()?.publicIp() ?: "—"

    private val tick = object : Runnable {
        override fun run() {
            if (!started || route != "home" || isFinishing || isDestroyed) return
            val delay = nativeTick(metrics ?: return, LiveConnection.current.get()?.started ?: -1L,
                Locale.getDefault().language == "ru")
            if (delay > 0) handler.postDelayed(this, delay)
        }
    }

    private val icons = intArrayOf(R.drawable.ui_shield, R.drawable.ui_home, R.drawable.ui_settings,
        R.drawable.ui_profiles, R.drawable.ui_chevron, R.drawable.ui_back)
    private external fun nativeUi(prefs: SharedPreferences, action: String, value: String, payload: Any?,
        editor: Long, pending: String, route: String, ready: String, version: String, sdk: Int,
        density: Float, ru: Boolean, dark: Boolean, icons: IntArray)

    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        if (!NativeClient.available) {
            toast(R.string.missing_library)
            finish()
            return
        }
        WindowCompat.setDecorFitsSystemWindows(window, false)
        title = getString(R.string.app_name) + " " + BuildConfig.VERSION_NAME
        route = savedInstanceState?.getString("route") ?: "home"
        SstpVpnService.reconcile(prefs)
        try { NativeClient.migrate(prefs, getString(R.string.profile)) }
        catch (_: StorageFailure) { toast(R.string.storage_failure); finish(); return }
        editor = lastNonConfigurationInstance as? Long ?: 0L
        pending = savedInstanceState?.getString("pending").orEmpty()
        if (intent.action == Updates.OPEN && savedInstanceState == null) route = "settings"
        initialY = savedInstanceState?.getInt("scroll") ?: 0
        if (Build.VERSION.SDK_INT >= 33) {
            onBackInvokedDispatcher.registerOnBackInvokedCallback(0) { event("back") }
            if (checkSelfPermission(Manifest.permission.POST_NOTIFICATIONS) != PackageManager.PERMISSION_GRANTED) {
                requestPermissions(arrayOf(Manifest.permission.POST_NOTIFICATIONS), 1)
            }
        }
    }

    override fun onStart() {
        super.onStart()
        if (isFinishing) return
        started = true
        prefs.registerOnSharedPreferenceChangeListener(this)
        Updates.schedule(this)
        if (pending.isNotEmpty()) event("resume")
        event("render")
    }

    override fun onNewIntent(intent: Intent) {
        super.onNewIntent(intent)
        if (intent.action == Updates.OPEN && editor == 0L) {
            route = "settings"
            refresh()
        }
    }

    override fun onRetainNonConfigurationInstance(): Any = editor

    override fun onStop() {
        started = false
        prefs.unregisterOnSharedPreferenceChangeListener(this)
        handler.removeCallbacks(render)
        handler.removeCallbacks(tick)
        needsRefresh = false
        super.onStop()
    }

    override fun onDestroy() {
        if (!isChangingConfigurations) {
            if (editor != 0L) NativeClient.closeEditor(editor)
            if (pending.isNotEmpty()) NativeClient.service(prefs, "cancel_switch", "")
        }
        dialog?.dismiss()
        metrics = null
        handler.removeCallbacksAndMessages(null)
        appQuery++
        super.onDestroy()
    }

    override fun onSaveInstanceState(out: Bundle) {
        super.onSaveInstanceState(out)
        out.putString("route", route)
        out.putString("pending", pending)
        out.putInt("scroll", scroll?.scrollY ?: 0)
    }

    @Deprecated("Legacy Android back button")
    override fun onBackPressed() = event("back")

    override fun onSharedPreferenceChanged(prefs: SharedPreferences, key: String?) {
        if (key == OscPrefKey.ROOT_STATE && pending.isNotEmpty()) handler.post { if (started) event("resume") }
        refresh()
    }

    private fun refresh() {
        if (started && !needsRefresh) {
            needsRefresh = true
            handler.post(render)
        }
    }

    private fun event(action: String, value: String = "", payload: Any? = null) {
        try { nativeUi(prefs, action, value, payload, editor, pending, route,
            if (route == "settings" || action == "settings") Updates.ready(this) else "",
            BuildConfig.VERSION_NAME, Build.VERSION.SDK_INT, resources.displayMetrics.density,
            Locale.getDefault().language == "ru",
            resources.configuration.uiMode and Configuration.UI_MODE_NIGHT_MASK == Configuration.UI_MODE_NIGHT_YES,
            icons) } catch (_: StorageFailure) {
            if (pending.isNotEmpty()) commandFailed("connect")
            toast(R.string.storage_failure)
        }
    }

    override fun onClick(view: View) = event(view.tag as String)
    override fun onClick(dialog: DialogInterface, which: Int) {
        if (this.dialog === dialog) readDialog?.invoke(which)
    }

    // The following public callbacks are invoked by name from Rust via JNI.
    fun present(box: AlertDialog, edit: EditText?, action: String, alternate: String, choices: Boolean) {
        dialog = box
        readDialog = { which ->
            event(if (which == DialogInterface.BUTTON_NEUTRAL) alternate else action,
                edit?.text?.toString().orEmpty(), if (choices) box.listView else null)
        }
        box.setOnDismissListener {
            if (dialog === box) {
                dialog = null
                readDialog = null
            }
        }
        if (edit != null) {
            box.window?.setSoftInputMode(WindowManager.LayoutParams.SOFT_INPUT_STATE_ALWAYS_VISIBLE)
            edit.requestFocus()
        }
        box.show()
    }

    fun editor(id: Long, open: Boolean) {
        editor = id
        if (open) {
            route = "editor"
            scroll = null
        }
        refresh()
    }

    fun install(root: View, content: ScrollView, labels: Array<TextView?>?, page: String, query: Int) {
        val y = if (page == route) scroll?.scrollY ?: initialY else 0
        initialY = 0
        route = page
        scroll = content
        metrics = labels
        handler.removeCallbacks(tick)
        if (labels != null) tick.run()
        ViewCompat.setOnApplyWindowInsetsListener(root) { view, insets ->
            val safe = insets.getInsets(WindowInsetsCompat.Type.systemBars() or WindowInsetsCompat.Type.displayCutout())
            view.setPadding(safe.left, safe.top, safe.right, safe.bottom)
            insets
        }
        setContentView(root)
        ViewCompat.requestApplyInsets(root)
        if (y > 0) content.post { content.scrollTo(0, y) }
        if (query >= 0) queryApps(query == 1)
    }

    private fun queryApps(background: Boolean) {
        if (backgroundApps == background) return
        backgroundApps = background
        val request = ++appQuery
        val pm = applicationContext.packageManager
        thread(name = "InstalledApps") {
            val entries = ArrayList<String>()
            try {
                getInstalledAppInfos(background, pm).forEach {
                    val label = it.loadLabel(pm).toString()
                    entries.add(it.packageName)
                    entries.add(label)
                }
            } catch (_: RuntimeException) {
                // Package visibility can change while enumerating apps.
            }
            handler.post {
                if (request == appQuery && editor != 0L) {
                    backgroundApps = null
                    event("apps_loaded", background.toString(), entries)
                    if (route.startsWith("apps:")) refresh()
                }
            }
        }
    }

    fun command(operation: String, arg: String) {
        try {
            when (operation) {
                "pending" -> { pending = arg; refresh() }
                "connect" -> VpnService.prepare(this)?.let { startActivityForResult(it, VPN) } ?: event("granted")
                "disconnect" -> dispatchVpn(ACTION_VPN_DISCONNECT)
                "start" -> dispatchVpn(ACTION_VPN_CONNECT)
                "cancel_switch" -> toast(R.string.invalid_profile)
                "tile" -> requestVpnTile()
                "refresh" -> refresh()
                "tile_refresh" -> requestTileRefresh()
                "url" -> startActivity(Intent(Intent.ACTION_VIEW, Uri.parse(arg)))
                "message" -> Toast.makeText(this, arg, Toast.LENGTH_LONG).show()
                "close_editor" -> {
                    NativeClient.closeEditor(editor)
                    editor = 0L
                    appQuery++
                    backgroundApps = null
                    route = "profiles"
                    scroll = null
                    refresh()
                }
                "check_update" -> Updates.check(this)
                "automatic" -> Updates.automatic(this, arg.toBoolean())
                "unattended" -> Updates.unattended(this, arg.toBoolean())
                "install_update" -> Updates.install(this)
                "finish" -> finish()
                "import" -> startActivityForResult(
                    Intent(Intent.ACTION_OPEN_DOCUMENT).addCategory(Intent.CATEGORY_OPENABLE)
                        .setType("application/json"), IMPORT
                )
                "export" -> startActivityForResult(
                    Intent(Intent.ACTION_CREATE_DOCUMENT).addCategory(Intent.CATEGORY_OPENABLE)
                        .setType("application/json").putExtra(Intent.EXTRA_TITLE, arg), EXPORT
                )
                "folder" -> startActivityForResult(
                    Intent(Intent.ACTION_OPEN_DOCUMENT_TREE), if (arg == OscPrefKey.SSL_CERT_DIR) CERTS else LOGS
                )
            }
        } catch (_: ActivityNotFoundException) {
            commandFailed(operation)
        } catch (_: SecurityException) {
            commandFailed(operation)
        } catch (_: IllegalStateException) {
            commandFailed(operation)
        }
    }

    private fun commandFailed(operation: String) {
        if (operation == "connect" || operation == "start" || operation == "disconnect") {
            pending = ""
            NativeClient.service(prefs, "cancel_switch", "")
            refresh()
        }
        toast(R.string.unavailable)
    }

    override fun onActivityResult(requestCode: Int, resultCode: Int, data: Intent?) {
        super.onActivityResult(requestCode, resultCode, data)
        if (requestCode == Updates.PERMISSION || requestCode == Updates.PERMISSION + 1) {
            Updates.permissionResult(this, requestCode)
            return
        }
        if (requestCode == VPN) {
            event(if (resultCode == RESULT_OK) "granted" else "denied")
            return
        }
        if (resultCode != RESULT_OK) return
        val uri = data?.data ?: return
        try {
            when (requestCode) {
                IMPORT -> {
                    contentResolver.openInputStream(uri)?.use { event("import_result", payload = it) }
                        ?: toast(R.string.invalid_profile)
                }
                EXPORT -> {
                    val bytes = NativeClient.exportDraft(editor) ?: return toast(R.string.document_error)
                    try {
                        checkNotNull(contentResolver.openOutputStream(uri)).use { it.write(bytes) }
                    } finally {
                        bytes.fill(0)
                    }
                    toast(R.string.exported)
                }
                CERTS, LOGS -> {
                    val read = Intent.FLAG_GRANT_READ_URI_PERMISSION
                    val flags = if (requestCode == CERTS) read else read or Intent.FLAG_GRANT_WRITE_URI_PERMISSION
                    contentResolver.takePersistableUriPermission(uri, flags)
                    val key = if (requestCode == CERTS) OscPrefKey.SSL_CERT_DIR else OscPrefKey.LOG_DIR
                    event("folder_result:$key", uri.toString())
                }
            }
        } catch (_: Exception) {
            toast(R.string.document_error)
        }
    }

    private fun requestVpnTile() {
        if (Build.VERSION.SDK_INT < 33) return toast(R.string.vpn_tile_manual)
        getSystemService(StatusBarManager::class.java).requestAddTileService(
            ComponentName(this, SstpTileService::class.java), getText(R.string.app_name),
            Icon.createWithResource(this, R.drawable.ic_baseline_vpn_lock_24), mainExecutor,
        ) { result ->
            when (result) {
                StatusBarManager.TILE_ADD_REQUEST_RESULT_TILE_ALREADY_ADDED -> toast(R.string.vpn_tile_already_added)
                StatusBarManager.TILE_ADD_REQUEST_RESULT_TILE_ADDED,
                StatusBarManager.TILE_ADD_REQUEST_RESULT_TILE_NOT_ADDED -> Unit
                else -> toast(R.string.vpn_tile_manual)
            }
        }
    }

    private fun toast(id: Int) = Toast.makeText(this, id, Toast.LENGTH_LONG).show()
}
