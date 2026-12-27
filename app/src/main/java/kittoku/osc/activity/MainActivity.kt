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
import android.view.MenuItem
import android.view.View
import android.view.WindowManager
import android.widget.EditText
import android.widget.PopupMenu
import android.widget.ScrollView
import android.widget.Toast
import androidx.core.view.ViewCompat
import androidx.core.view.doOnLayout
import androidx.core.view.WindowCompat
import androidx.core.view.WindowInsetsCompat
import kittoku.osc.BuildConfig
import kittoku.osc.R
import kittoku.osc.io.NativeClient
import kittoku.osc.preference.OscPrefKey
import kittoku.osc.preference.PROFILE_KEY_HEADER
import kittoku.osc.preference.appPreferences
import kittoku.osc.preference.applyValues
import kittoku.osc.preference.defaults
import kittoku.osc.preference.deserializeProfile
import kittoku.osc.preference.exportProfile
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
    PopupMenu.OnMenuItemClickListener, SharedPreferences.OnSharedPreferenceChangeListener {
    private val prefs by lazy { appPreferences(this) }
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
        event("render")
    }

    override fun onStop() {
        started = false
        prefs.unregisterOnSharedPreferenceChangeListener(this)
        handler.removeCallbacks(render)
        needsRefresh = false
        super.onStop()
    }

    override fun onDestroy() {
        dialog?.dismiss()
        appQuery++
        super.onDestroy()
    }

    override fun onSaveInstanceState(out: Bundle) {
        super.onSaveInstanceState(out)
        out.putString("route", route)
        out.putInt("scroll", scroll?.scrollY ?: 0)
    }

    @Deprecated("Legacy Android back button")
    override fun onBackPressed() = event("back")

    override fun onSharedPreferenceChanged(prefs: SharedPreferences, key: String?) = refresh()

    private fun refresh() {
        if (started && !needsRefresh) {
            needsRefresh = true
            handler.post(render)
        }
    }

    private fun event(action: String, value: String = "") {
        val all = prefs.all
        val keys = all.keys.filter { it.startsWith(PROFILE_KEY_HEADER) }.map { it.removePrefix(PROFILE_KEY_HEADER) }
        val state = JSONObject()
            .put("prefs", JSONObject(all.filterKeys(defaults::has)))
            .put("active", prefs.getBoolean(OscPrefKey.ROOT_STATE, false))
            .put("established", prefs.getBoolean(OscPrefKey.TUNNEL_ESTABLISHED, false))
            .put("status", prefs.getString(OscPrefKey.HOME_STATUS, ""))
            .put("advanced", prefs.getBoolean("show_advanced_settings", false))
            .put("profiles", JSONArray(keys))
            .put("route", route)
            .put("sdk", Build.VERSION.SDK_INT)
            .put("version", BuildConfig.VERSION_NAME)
            .put("density", resources.displayMetrics.density.toDouble())
            .put("ru", Locale.getDefault().language == "ru")
            .put("dark", resources.configuration.uiMode and Configuration.UI_MODE_NIGHT_MASK == Configuration.UI_MODE_NIGHT_YES)
            .put("icons", JSONArray(listOf(R.drawable.ui_shield, R.drawable.ui_home, R.drawable.ui_settings,
                R.drawable.ui_profiles, R.drawable.ui_chevron, R.drawable.ui_more, R.drawable.ui_back)))
        if (route.startsWith("apps:")) state.put("apps", appList)
        val bytes = state.toString().toByteArray()
        try { nativeUi(action, value, bytes) } finally { bytes.fill(0) }
    }

    override fun onClick(view: View) = event(view.tag as String)
    override fun onMenuItemClick(item: MenuItem): Boolean {
        event("item:" + item.itemId)
        return true
    }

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
        try { applyValues(JSONObject(String(data, Charsets.UTF_8)), prefs) } finally { data.fill(0) }
        refresh()
    }

    fun install(root: View, content: ScrollView, page: String) {
        val y = if (page == route) scroll?.scrollY ?: initialY else 0
        initialY = 0
        route = page
        scroll = content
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
        val background = prefs.getBoolean(OscPrefKey.ROUTE_DO_SHOW_BACKGROUND_APPS, false)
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

    fun command(operation: String, arg: String) {
        try {
            when (operation) {
                "connect" -> {
                    val request = VpnService.prepare(this)
                    if (request != null) startActivityForResult(request, VPN) else startTunnel()
                }
                "disconnect" -> startService(Intent(this, SstpVpnService::class.java).setAction(ACTION_VPN_DISCONNECT))
                "tile" -> requestVpnTile()
                "url" -> startActivity(Intent(Intent.ACTION_VIEW, Uri.parse(arg)))
                "message" -> Toast.makeText(this, arg, Toast.LENGTH_LONG).show()
                "home" -> {
                    route = "home"
                    scroll = null
                    refresh()
                }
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

    private fun startTunnel() {
        val intent = Intent(this, SstpVpnService::class.java).setAction(ACTION_VPN_CONNECT)
        if (Build.VERSION.SDK_INT >= 26) startForegroundService(intent) else startService(intent)
    }

    override fun onActivityResult(requestCode: Int, resultCode: Int, data: Intent?) {
        super.onActivityResult(requestCode, resultCode, data)
        if (requestCode == VPN) {
            if (resultCode == RESULT_OK) startTunnel() else event("denied")
            return
        }
        if (resultCode != RESULT_OK) return
        val uri = data?.data ?: return
        try {
            when (requestCode) {
                IMPORT -> {
                    val profile = contentResolver.openInputStream(uri)?.use { deserializeProfile(it.readBytes()) }
                    if (profile == null) return toast(R.string.invalid_profile)
                    applyValues(profile.getJSONObject("values"), prefs)
                    command("home", "")
                    toast(R.string.imported)
                }
                EXPORT -> {
                    val bytes = exportProfile(prefs)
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
                    prefs.edit().putString(key, uri.toString()).apply()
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
