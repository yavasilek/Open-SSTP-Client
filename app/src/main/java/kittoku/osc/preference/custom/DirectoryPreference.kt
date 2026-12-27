package kittoku.osc.preference.custom

import android.content.Context
import android.util.AttributeSet
import androidx.preference.Preference
import kittoku.osc.preference.accessor.getURIPrefValue

internal class DirectoryPreference(context: Context, attrs: AttributeSet) : Preference(context, attrs), OscPreference {
    override fun updateView() {
        summary = getURIPrefValue(key, sharedPreferences!!)?.path ?: "[No Directory Selected]"
    }

    override fun onAttached() {
        super.onAttached()
        initialize()
    }
}
