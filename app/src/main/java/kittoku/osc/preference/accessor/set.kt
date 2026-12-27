package kittoku.osc.preference.accessor

import android.content.SharedPreferences
import kittoku.osc.preference.defaults
import kittoku.osc.preference.strings


internal fun getSetPrefValue(key: String, prefs: SharedPreferences): Set<String> {
    return prefs.getStringSet(key, defaults.optJSONArray(key)?.strings()?.toSet() ?: emptySet())!!
}

internal fun setSetPrefValue(value: Set<String>, key: String, prefs: SharedPreferences) {
    prefs.edit().also {
        it.putStringSet(key, value)
        it.apply()
    }
}
