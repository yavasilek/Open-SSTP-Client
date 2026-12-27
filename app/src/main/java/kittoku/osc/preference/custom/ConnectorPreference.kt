package kittoku.osc.preference.custom

import android.content.Context
import android.content.SharedPreferences
import android.util.AttributeSet
import androidx.preference.SwitchPreferenceCompat
import kittoku.osc.preference.accessor.getBooleanPrefValue

internal class HomeConnectorPreference(context: Context, attrs: AttributeSet) : SwitchPreferenceCompat(context, attrs), OscPreference {
    override fun updateView() {
        isChecked = getBooleanPrefValue(key, sharedPreferences!!)
    }

    private var listener = SharedPreferences.OnSharedPreferenceChangeListener { _, key ->
        if (key == this.key) {
            updateView()
        }
    }

    override fun onAttached() {
        super.onAttached()
        sharedPreferences!!.registerOnSharedPreferenceChangeListener(listener)
    }

    override fun onDetached() {
        super.onDetached()
        sharedPreferences!!.unregisterOnSharedPreferenceChangeListener(listener)
    }
}
