package kittoku.osc.preference

import android.content.Context
import android.content.SharedPreferences
import android.os.Build
import android.widget.Toast
import kittoku.osc.io.NativeClient
import kittoku.osc.preference.accessor.getBooleanPrefValue

internal fun toastInvalidSetting(message: String, context: Context) {
    Toast.makeText(context, "INVALID SETTING: $message", Toast.LENGTH_LONG).show()
}

internal fun checkPreferences(prefs: SharedPreferences): String? {
    if (!NativeClient.available) return "VPN: Cannot load the Rust library for this device"
    if (Build.VERSION.SDK_INT < Build.VERSION_CODES.N &&
        getBooleanPrefValue(OscPrefKey.SSL_DO_USE_CUSTOM_SNI, prefs)
    ) return "Custom SNI needs Android 7 or higher"
    val snapshot = serializeProfile(prefs).toByteArray()
    return try { NativeClient.validate(snapshot) } finally { snapshot.fill(0) }
}
