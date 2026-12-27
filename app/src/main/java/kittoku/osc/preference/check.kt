package kittoku.osc.preference

import android.content.Context
import android.content.SharedPreferences
import android.os.Build
import android.widget.Toast
import kittoku.osc.io.NativeClient

internal fun toastInvalidSetting(message: String, context: Context) {
    Toast.makeText(context, "INVALID SETTING: $message", Toast.LENGTH_LONG).show()
}

internal fun checkPreferences(prefs: SharedPreferences): String? {
    if (!NativeClient.available) return "VPN: Cannot load the Rust library for this device"
    val snapshot = preferenceSnapshot(prefs)
    return try { NativeClient.validate(snapshot, Build.VERSION.SDK_INT) } finally { snapshot.fill(0) }
}
