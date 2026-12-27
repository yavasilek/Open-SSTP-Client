package kittoku.osc.preference.accessor

import android.content.SharedPreferences
import android.net.Uri
import kittoku.osc.extension.toUri


internal fun getURIPrefValue(key: String, prefs: SharedPreferences): Uri? {
    return prefs.getString(key, null)?.toUri()
}

internal fun setURIPrefValue(value: Uri?, key: String, prefs: SharedPreferences) {
    prefs.edit().also {
        it.putString(key, value?.toString() ?: "")
        it.apply()
    }
}
