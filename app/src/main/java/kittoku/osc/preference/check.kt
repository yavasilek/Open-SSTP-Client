package kittoku.osc.preference

import android.content.SharedPreferences
import kittoku.osc.io.NativeClient

internal fun checkPreferences(prefs: SharedPreferences): String? {
    if (!NativeClient.available) return "VPN: Cannot load the Rust library for this device"
    val snapshot = preferenceSnapshot(prefs)
    return try { NativeClient.validate(snapshot) } finally { snapshot.fill(0) }
}
