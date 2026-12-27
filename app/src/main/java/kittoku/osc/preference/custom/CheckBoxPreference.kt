package kittoku.osc.preference.custom

import android.content.Context
import android.util.AttributeSet
import androidx.preference.CheckBoxPreference
import kittoku.osc.preference.accessor.getBooleanPrefValue

internal class ModifiedCheckBoxPreference(context: Context, attrs: AttributeSet) : CheckBoxPreference(context, attrs), OscPreference {
    override fun updateView() {
        isChecked = getBooleanPrefValue(key, sharedPreferences!!)
    }

    override fun onAttached() {
        super.onAttached()
        initialize()
    }
}
