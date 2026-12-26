package kittoku.osc.fragment

import android.app.Activity
import android.content.Intent
import android.content.SharedPreferences
import android.os.Bundle
import androidx.activity.result.contract.ActivityResultContracts.StartActivityForResult
import androidx.preference.Preference
import androidx.preference.PreferenceFragmentCompat
import androidx.preference.SwitchPreferenceCompat
import kittoku.osc.R
import kittoku.osc.activity.BLANK_ACTIVITY_TYPE_APPS
import kittoku.osc.activity.BlankActivity
import kittoku.osc.activity.EXTRA_KEY_TYPE
import kittoku.osc.preference.OscPrefKey
import kittoku.osc.preference.accessor.setURIPrefValue
import kittoku.osc.preference.custom.DirectoryPreference
import kittoku.osc.preference.custom.RouteSelectedAppsPreference


internal class SettingFragment : PreferenceFragmentCompat() {
    private lateinit var prefs: SharedPreferences

    private lateinit var certDirPref: DirectoryPreference
    private lateinit var logDirPref: DirectoryPreference
    private lateinit var selectAppsPref: RouteSelectedAppsPreference

    private val certDirLauncher = registerForActivityResult(StartActivityForResult()) { result ->
        if (result.resultCode != Activity.RESULT_OK) return@registerForActivityResult
        val uri = result.data?.data ?: return@registerForActivityResult
        requireContext().contentResolver.takePersistableUriPermission(uri, Intent.FLAG_GRANT_READ_URI_PERMISSION)

        setURIPrefValue(uri, OscPrefKey.SSL_CERT_DIR, prefs)

        certDirPref.updateView()
    }

    private val logDirLauncher = registerForActivityResult(StartActivityForResult()) { result ->
        if (result.resultCode != Activity.RESULT_OK) return@registerForActivityResult
        val uri = result.data?.data ?: return@registerForActivityResult
        requireContext().contentResolver.takePersistableUriPermission(uri, Intent.FLAG_GRANT_WRITE_URI_PERMISSION)

        setURIPrefValue(uri, OscPrefKey.LOG_DIR, prefs)

        logDirPref.updateView()
    }

    private val selectAppsLauncher = registerForActivityResult(StartActivityForResult()) {
        selectAppsPref.updateView()
    }

    override fun onCreatePreferences(savedInstanceState: Bundle?, rootKey: String?) {
        setPreferencesFromResource(R.xml.settings, rootKey)
        prefs = preferenceManager.sharedPreferences!!

        certDirPref = findPreference(OscPrefKey.SSL_CERT_DIR.name)!!
        logDirPref = findPreference(OscPrefKey.LOG_DIR.name)!!
        selectAppsPref = findPreference(OscPrefKey.ROUTE_SELECTED_APPS.name)!!

        setCertDirListener()
        setLogDirListener()
        setSelectAppsListener()
        attachAdvancedSettings()
    }

    private fun attachAdvancedSettings() {
        val toggle = requireNotNull(findPreference<SwitchPreferenceCompat>("show_advanced_settings"))
        val advancedKeys = listOf(
            "proxy_settings",
            "ppp_layer_settings",
            "ppp_network_settings",
            "log_settings",
            OscPrefKey.SSL_VERSION.name,
            OscPrefKey.SSL_DO_VERIFY.name,
            OscPrefKey.SSL_DO_SPECIFY_CERT.name,
            OscPrefKey.SSL_CERT_DIR.name,
            OscPrefKey.SSL_DO_SELECT_SUITES.name,
            OscPrefKey.SSL_SUITES.name,
            OscPrefKey.SSL_DO_USE_CUSTOM_SNI.name,
            OscPrefKey.SSL_CUSTOM_SNI.name,
            OscPrefKey.PPP_AUTH_TIMEOUT.name,
            OscPrefKey.DNS_DO_USE_CUSTOM_SERVER.name,
            OscPrefKey.DNS_CUSTOM_ADDRESS.name,
            OscPrefKey.RECONNECTION_COUNT.name,
            OscPrefKey.RECONNECTION_INTERVAL.name,
        )
        val advancedPreferences = advancedKeys.map { requireNotNull(findPreference<Preference>(it)) }
        advancedPreferences.forEach { it.isVisible = toggle.isChecked }
        toggle.setOnPreferenceChangeListener { _, value ->
            advancedPreferences.forEach { it.isVisible = value == true }
            true
        }
    }

    private fun setCertDirListener() {
        certDirPref.onPreferenceClickListener = Preference.OnPreferenceClickListener {
            Intent(Intent.ACTION_OPEN_DOCUMENT_TREE).also {
                it.flags = Intent.FLAG_GRANT_READ_URI_PERMISSION
                certDirLauncher.launch(it)
            }

            true
        }
    }

    private fun setLogDirListener() {
        logDirPref.onPreferenceClickListener = Preference.OnPreferenceClickListener {
            Intent(Intent.ACTION_OPEN_DOCUMENT_TREE).also {
                it.flags = Intent.FLAG_GRANT_WRITE_URI_PERMISSION
                logDirLauncher.launch(it)
            }

            true
        }
    }

    private fun setSelectAppsListener() {
        selectAppsPref.onPreferenceClickListener = Preference.OnPreferenceClickListener {
            Intent(requireContext(), BlankActivity::class.java).also {
                it.putExtra(EXTRA_KEY_TYPE, BLANK_ACTIVITY_TYPE_APPS)
                selectAppsLauncher.launch(it)
            }

            true
        }
    }
}
