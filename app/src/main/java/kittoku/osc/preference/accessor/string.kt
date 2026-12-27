package kittoku.osc.preference.accessor

import android.content.SharedPreferences
import kittoku.osc.preference.defaults


internal fun getStringPrefValue(key: String, prefs: SharedPreferences): String {
    return prefs.getString(key, defaults.optString(key, ""))!!
}

internal fun setStringPrefValue(value: String, key: String, prefs: SharedPreferences) {
    prefs.edit().also {
        it.putString(key, value)
        it.apply()
    }
}
