package kittoku.osc.preference.accessor

import android.content.SharedPreferences
import kittoku.osc.preference.defaults


internal fun getBooleanPrefValue(key: String, prefs: SharedPreferences): Boolean {
    return prefs.getBoolean(key, defaults.optBoolean(key, false))
}

internal fun setBooleanPrefValue(value: Boolean, key: String, prefs: SharedPreferences) {
    prefs.edit().also {
        it.putBoolean(key, value)
        it.apply()
    }
}
