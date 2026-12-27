package kittoku.osc.preference.custom

import android.content.Context
import android.text.InputType
import android.util.AttributeSet
import androidx.preference.EditTextPreference
import androidx.preference.Preference
import kittoku.osc.preference.accessor.getStringPrefValue

internal interface OscPreference {
    fun updateView()
}

internal fun <T> T.initialize() where T : Preference, T : OscPreference {
    isSingleLineTitle = false
    updateView()
}

internal abstract class OscEditTextPreference(context: Context, attrs: AttributeSet) : EditTextPreference(context, attrs), OscPreference {
    protected open val inputType = InputType.TYPE_CLASS_TEXT
    protected open val hint: String? = null
    protected open val provider: SummaryProvider<out Preference> = SimpleSummaryProvider.getInstance()

    override fun updateView() {
        text = getStringPrefValue(key, sharedPreferences!!)
    }

    override fun onAttached() {
        super.onAttached()
        setOnBindEditTextListener {
            it.inputType = inputType
            it.hint = hint
            it.setSelection(it.text.length)
        }

        summaryProvider = provider

        initialize()
    }
}
