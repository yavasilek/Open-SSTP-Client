package kittoku.osc.preference.custom

import android.content.Context
import android.text.InputType
import android.util.AttributeSet
import androidx.preference.Preference
import kittoku.osc.preference.accessor.getStringPrefValue

internal class PasswordPreference(context: Context, attrs: AttributeSet) : OscEditTextPreference(context, attrs) {
    override val inputType = InputType.TYPE_CLASS_TEXT or InputType.TYPE_TEXT_VARIATION_PASSWORD
    override val provider = SummaryProvider<Preference> {
        val currentValue = getStringPrefValue(key, it.sharedPreferences!!)

        if (currentValue.isEmpty()) {
            "[No Value Entered]"
        } else {
            "[Password Entered]"
        }
    }
}
