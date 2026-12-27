package kittoku.osc.preference.custom

import android.content.Context
import android.util.AttributeSet
import androidx.preference.SwitchPreferenceCompat
import kittoku.osc.preference.accessor.getBooleanPrefValue

internal class SwitchPreference(context: Context, attrs: AttributeSet) : SwitchPreferenceCompat(context, attrs), OscPreference {
    override fun updateView() {
        isChecked = getBooleanPrefValue(key, sharedPreferences!!)
    }

    override fun onAttached() {
        super.onAttached()
        initialize()
    }
}
