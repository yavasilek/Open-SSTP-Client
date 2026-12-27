package kittoku.osc.preference.accessor

import android.content.SharedPreferences

internal fun setStringPrefValue(value: String, key: String, prefs: SharedPreferences) {
    prefs.edit().also {
        it.putString(key, value)
        it.apply()
    }
}
