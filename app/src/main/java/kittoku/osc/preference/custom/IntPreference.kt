package kittoku.osc.preference.custom

import android.content.Context
import android.text.InputType
import android.util.AttributeSet

internal class IntPreference(context: Context, attrs: AttributeSet) : OscEditTextPreference(context, attrs), OscPreference {
    override val inputType = InputType.TYPE_CLASS_NUMBER
}
