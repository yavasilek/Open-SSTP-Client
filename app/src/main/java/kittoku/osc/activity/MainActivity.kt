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
import android.service.quicksettings.TileService
import android.view.View
import android.view.WindowManager
import android.widget.EditText
import android.widget.ScrollView
import android.widget.TextView
import android.widget.Toast
import androidx.core.view.ViewCompat
import androidx.core.view.doOnLayout
import androidx.core.view.WindowCompat
import androidx.core.view.WindowInsetsCompat
import kittoku.osc.BuildConfig
import kittoku.osc.R
import kittoku.osc.control.LiveConnection
import kittoku.osc.io.NativeClient
import kittoku.osc.preference.OscPrefKey
import kittoku.osc.preference.appPreferences
import kittoku.osc.preference.defaults
import kittoku.osc.preference.ProfileDraft
import kittoku.osc.preference.ProfileStore
import kittoku.osc.preference.CURRENT_PROFILE
import kittoku.osc.update.Updates
import kittoku.osc.preference.deserializeProfile
import kittoku.osc.preference.getInstalledAppInfos
import kittoku.osc.service.ACTION_VPN_CONNECT
import kittoku.osc.service.ACTION_VPN_DISCONNECT
import kittoku.osc.service.SstpTileService
import kittoku.osc.service.SstpVpnService
import org.json.JSONArray
import org.json.JSONObject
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
    private val profiles by lazy { ProfileStore(prefs) }
    private var draft: ProfileDraft? = null
    private var nextProfile: String? = null
    private var switching = false
    private var permissionPending = false
    private val handler = Handler(Looper.getMainLooper())
    private var route = "home"
    private var scroll: ScrollView? = null
    private var initialY = 0
    private var appList: JSONArray? = null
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

    // Update just the visible labels. Never redraw a profile list, move focus
    // or write preferences on the one-second timer.
    private val tick = object : Runnable {
        override fun run() {
            if (!started || route != "home" || isFinishing || isDestroyed) return
            val content = scroll ?: return
            val time = content.findViewWithTag<TextView>("elapsed") ?: return
            val live = LiveConnection.current.get()
            val fields = NativeClient.traffic(live?.elapsedMs ?: 0L, Locale.getDefault().language == "ru")
            fun show(label: TextView, value: String) {
                if (label.text != value) label.text = value
            }
            show(time, fields[0])
            val tags = arrayOf("rx_rate", "tx_rate", "rx_bytes", "tx_bytes", "total_bytes")
            tags.forEachIndexed { i, key ->
                content.findViewWithTag<TextView>(key)?.let { show(it, fields[i + 1]) }
            }
            content.findViewWithTag<TextView>("public_ip")?.let { show(it, live?.publicIp() ?: "—") }
            // Keep the next tick aligned with the tunnel's clock even if a
            // frame was delayed or Home reopened partway through a second.
            handler.postDelayed(this, 1000L - (live?.elapsedMs ?: 0L) % 1000L)
        }
    }

    private external fun nativeUi(action: String, value: String, snapshot: ByteArray)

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
        profiles.migrate(getString(R.string.profile))
        draft = lastNonConfigurationInstance as? ProfileDraft
        if (draft == null && (route == "editor" || route.startsWith("apps:"))) route = "profiles"
        nextProfile = savedInstanceState?.getString("next")
        permissionPending = savedInstanceState?.getBoolean("permissionPending") == true
        switching = savedInstanceState?.getBoolean("switching") == true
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
        resumeSwitch()
        event("render")
    }

    override fun onNewIntent(intent: Intent) {
        super.onNewIntent(intent)
        if (intent.action == Updates.OPEN && draft == null) {
            route = "settings"
            refresh()
        }
    }

    override fun onRetainNonConfigurationInstance(): Any? = draft

    override fun onStop() {
        started = false
        prefs.unregisterOnSharedPreferenceChangeListener(this)
        handler.removeCallbacks(render)
        handler.removeCallbacks(tick)
        needsRefresh = false
        super.onStop()
    }

    override fun onDestroy() {
        dialog?.dismiss()
        handler.removeCallbacksAndMessages(null)
        appQuery++
        super.onDestroy()
    }

    override fun onSaveInstanceState(out: Bundle) {
        super.onSaveInstanceState(out)
        out.putString("route", route)
        out.putString("next", nextProfile)
        out.putBoolean("permissionPending", permissionPending)
        out.putBoolean("switching", switching)
        out.putInt("scroll", scroll?.scrollY ?: 0)
    }

    @Deprecated("Legacy Android back button")
    override fun onBackPressed() = event("back")

    override fun onSharedPreferenceChanged(prefs: SharedPreferences, key: String?) {
        if (key == OscPrefKey.ROOT_STATE && switching) handler.post { resumeSwitch() }
        refresh()
    }

    private fun refresh() {
        if (started && !needsRefresh) {
            needsRefresh = true
            handler.post(render)
        }
    }

    private fun event(action: String, value: String = "") {
        val editor = draft
        val state = JSONObject()
            .put("prefs", editor?.values ?: JSONObject())
            .put("original", editor?.original.orEmpty())
            .put("name", editor?.name.orEmpty())
            .put("dirty", editor?.dirty == true)
            .put("selected", profiles.selected)
            .put("switching", switching || permissionPending)
            .put("automatic", prefs.getBoolean(Updates.AUTO, true))
            .put("unattended", prefs.getBoolean(Updates.INSTALL, false))
            .put("update", prefs.getString(Updates.STATUS, ""))
            .put("ready", Updates.ready(this))
            .put("active", prefs.getBoolean(OscPrefKey.ROOT_STATE, false))
            .put("established", prefs.getBoolean(OscPrefKey.TUNNEL_ESTABLISHED, false))
            .put("status", prefs.getString(OscPrefKey.HOME_STATUS, ""))
            .put("show_connection_details", prefs.getBoolean("show_connection_details", true))
            .put("lookup_public_ip", prefs.getBoolean("lookup_public_ip", true))
            .put("advanced", prefs.getBoolean("show_advanced_settings", false))
            .put("profiles", JSONArray(profiles.names))
            .put("route", route)
            .put("sdk", Build.VERSION.SDK_INT)
            .put("version", BuildConfig.VERSION_NAME)
            .put("density", resources.displayMetrics.density.toDouble())
            .put("ru", Locale.getDefault().language == "ru")
            .put("dark", resources.configuration.uiMode and Configuration.UI_MODE_NIGHT_MASK == Configuration.UI_MODE_NIGHT_YES)
            .put("icons", JSONArray(listOf(R.drawable.ui_shield, R.drawable.ui_home, R.drawable.ui_settings,
                R.drawable.ui_profiles, R.drawable.ui_chevron, R.drawable.ui_back)))
        if (route.startsWith("apps:")) state.put("apps", appList)
        val bytes = state.toString().toByteArray()
        try { nativeUi(action, value, bytes) } finally { bytes.fill(0) }
    }

    override fun onClick(view: View) = event(view.tag as String)
    override fun onClick(dialog: DialogInterface, which: Int) {
        if (this.dialog === dialog) readDialog?.invoke(which)
    }

    // The following public callbacks are invoked by name from Rust via JNI.
    fun present(box: AlertDialog, edit: EditText?, action: String, alternate: String, choices: Boolean) {
        dialog = box
        readDialog = { which ->
            val value = if (choices) {
                val list = box.listView
                JSONArray((0 until list.count).filter(list::isItemChecked)).toString()
            } else edit?.text?.toString().orEmpty()
            event(if (which == DialogInterface.BUTTON_NEUTRAL) alternate else action, value)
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

    fun saved(key: String): ByteArray? = prefs.getString(key, null)?.toByteArray()

    fun commit(data: ByteArray) {
        val patch = try { JSONObject(String(data, Charsets.UTF_8)) } finally { data.fill(0) }
        if (patch.keys().asSequence().all(defaults::has)) {
            draft?.update(patch)
        } else {
            profiles.apply(patch)
            if (patch.has(CURRENT_PROFILE) && Build.VERSION.SDK_INT >= 26) {
                TileService.requestListeningState(this, ComponentName(this, SstpTileService::class.java))
            }
        }
        refresh()
    }

    fun install(root: View, content: ScrollView, page: String) {
        val y = if (page == route) scroll?.scrollY ?: initialY else 0
        initialY = 0
        route = page
        scroll = content
        handler.removeCallbacks(tick)
        if (page == "home") tick.run()
        ViewCompat.setOnApplyWindowInsetsListener(root) { view, insets ->
            val safe = insets.getInsets(WindowInsetsCompat.Type.systemBars() or WindowInsetsCompat.Type.displayCutout())
            view.setPadding(safe.left, safe.top, safe.right, safe.bottom)
            insets
        }
        setContentView(root)
        ViewCompat.requestApplyInsets(root)
        if (y > 0) content.doOnLayout { content.scrollTo(0, y) }
        if (page.startsWith("apps:")) queryApps()
    }

    private fun queryApps() {
        val background = draft?.values?.optBoolean(OscPrefKey.ROUTE_DO_SHOW_BACKGROUND_APPS, false) ?: false
        if (backgroundApps == background) return
        backgroundApps = background
        appList = null
        val request = ++appQuery
        val pm = applicationContext.packageManager
        thread(name = "InstalledApps") {
            val entries = JSONArray()
            try {
                getInstalledAppInfos(background, pm).forEach {
                    entries.put(JSONArray(listOf(it.packageName, it.loadLabel(pm).toString())))
                }
            } catch (_: RuntimeException) {
                // Package visibility can change while enumerating apps.
            }
            handler.post {
                if (request == appQuery) {
                    appList = entries
                    if (route.startsWith("apps:")) refresh()
                }
            }
        }
    }

    private fun openEditor(original: String, values: JSONObject) {
        val name = original.ifEmpty { profiles.nextName(getString(R.string.profile)) }
        draft = ProfileDraft(original, name, values)
        route = "editor"
        scroll = null
        refresh()
    }

    fun command(operation: String, arg: String) {
        try {
            when (operation) {
                "connect" -> {
                    nextProfile = arg
                    val request = VpnService.prepare(this)
                    if (request != null) {
                        permissionPending = true
                        startActivityForResult(request, VPN)
                    } else connectSelected()
                }
                "disconnect" -> startService(Intent(this, SstpVpnService::class.java).setAction(ACTION_VPN_DISCONNECT))
                "tile" -> requestVpnTile()
                "url" -> startActivity(Intent(Intent.ACTION_VIEW, Uri.parse(arg)))
                "message" -> Toast.makeText(this, arg, Toast.LENGTH_LONG).show()
                "new" -> openEditor("", JSONObject(defaults.toString()))
                "edit" -> {
                    val values = profiles.load(arg) ?: return toast(R.string.invalid_profile)
                    openEditor(arg, values)
                }
                "name" -> {
                    draft?.apply { name = arg; dirty = true }
                    refresh()
                }
                "close_editor" -> {
                    draft = null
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
            toast(R.string.unavailable)
        } catch (_: SecurityException) {
            toast(R.string.unavailable)
        }
    }

    private fun connectSelected() {
        switching = true
        if (prefs.getBoolean(OscPrefKey.ROOT_STATE, false)) {
            startService(Intent(this, SstpVpnService::class.java).setAction(ACTION_VPN_DISCONNECT))
            refresh()
        }
        resumeSwitch()
    }

    // The previous service must fully release its TUN before a second start.
    private fun resumeSwitch() {
        if (!started || !switching || prefs.getBoolean(OscPrefKey.ROOT_STATE, false)) return
        switching = false
        val name = nextProfile ?: return
        nextProfile = null
        if (profiles.load(name) == null) return toast(R.string.invalid_profile)
        profiles.apply(JSONObject().put(CURRENT_PROFILE, name))
        val intent = Intent(this, SstpVpnService::class.java).setAction(ACTION_VPN_CONNECT)
        if (Build.VERSION.SDK_INT >= 26) startForegroundService(intent) else startService(intent)
    }

    override fun onActivityResult(requestCode: Int, resultCode: Int, data: Intent?) {
        super.onActivityResult(requestCode, resultCode, data)
        if (requestCode == Updates.PERMISSION || requestCode == Updates.PERMISSION + 1) {
            Updates.permissionResult(this, requestCode)
            return
        }
        if (requestCode == VPN) {
            permissionPending = false
            if (resultCode == RESULT_OK) connectSelected() else {
                nextProfile = null
                event("denied")
            }
            return
        }
        if (resultCode != RESULT_OK) return
        val uri = data?.data ?: return
        try {
            when (requestCode) {
                IMPORT -> {
                    val profile = contentResolver.openInputStream(uri)?.use { deserializeProfile(it.readBytes()) }
                    if (profile == null) return toast(R.string.invalid_profile)
                    openEditor("", profile.getJSONObject("values"))
                }
                EXPORT -> {
                    val bytes = draft?.export() ?: return toast(R.string.document_error)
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
                    draft?.update(JSONObject().put(key, uri.toString()))
                    refresh()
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
