package kittoku.osc.preference.accessor

import android.content.SharedPreferences
import kittoku.osc.preference.defaults


internal fun getBooleanPrefValue(key: String, prefs: SharedPreferences): Boolean {
    return prefs.getBoolean(key, defaults.optBoolean(key, false))
}
