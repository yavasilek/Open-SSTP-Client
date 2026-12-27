package kittoku.osc.preference.custom

import android.content.Context
import android.util.AttributeSet
import androidx.preference.DropDownPreference
import kittoku.osc.preference.settingOptions
import kittoku.osc.preference.accessor.getStringPrefValue
import javax.net.ssl.SSLContext

internal abstract class ModifiedDropDownPreference(context: Context, attrs: AttributeSet) : DropDownPreference(context, attrs), OscPreference {
    protected abstract val values: Array<String>
    protected open val names: Array<String>? = null
    override fun updateView() {
        value = getStringPrefValue(key, sharedPreferences!!)
    }

    override fun onAttached() {
        super.onAttached()
        entryValues = values
        entries = names ?: values
        summaryProvider = SimpleSummaryProvider.getInstance()

        initialize()
    }
}

internal class SSLVersionPreference(context: Context, attrs: AttributeSet) : ModifiedDropDownPreference(context, attrs) {
    override val values = arrayOf("DEFAULT") + SSLContext.getDefault().supportedSSLParameters.protocols
}

internal class RouteAppListTypePreference(context: Context, attrs: AttributeSet) : ModifiedDropDownPreference(context, attrs) {
    override val values = settingOptions("appLists")
}
