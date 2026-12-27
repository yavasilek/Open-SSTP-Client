package kittoku.osc.preference

import android.content.Context
import android.content.SharedPreferences
import kittoku.osc.io.NativeClient

// Preserve the default preferences file used by AndroidX in earlier versions.
internal fun appPreferences(context: Context): SharedPreferences =
    context.getSharedPreferences(context.packageName + "_preferences", Context.MODE_PRIVATE)

internal const val CURRENT_PROFILE = "CURRENT_PROFILE"

internal fun preferenceSnapshot(prefs: SharedPreferences) = NativeClient.snapshot(prefs)
