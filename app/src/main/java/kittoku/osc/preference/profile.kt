package kittoku.osc.preference

import android.content.Context
import android.content.SharedPreferences
import kittoku.osc.io.NativeClient
import org.json.JSONArray
import org.json.JSONObject

// Preserve the default preferences file used by AndroidX in earlier versions.
internal fun appPreferences(context: Context): SharedPreferences =
    context.getSharedPreferences(context.packageName + "_preferences", Context.MODE_PRIVATE)

private val settings by lazy {
    if (NativeClient.available) JSONObject(String(NativeClient.settings(), Charsets.UTF_8))
    else JSONObject()
}
internal val defaults by lazy { settings.optJSONObject("defaults") ?: JSONObject() }

internal fun JSONArray.strings() = Array(length(), ::getString)

// Never send other saved profiles, temporary UI keys or service state to JNI.
internal fun preferenceSnapshot(prefs: SharedPreferences): ByteArray =
    JSONObject(prefs.all.filterKeys(defaults::has)).toString().toByteArray()

private fun ByteArray.consumeString(): String =
    try { String(this, Charsets.UTF_8) } finally { fill(0) }

internal fun exportProfile(prefs: SharedPreferences): ByteArray {
    val snapshot = preferenceSnapshot(prefs)
    return try { NativeClient.exportProfile(snapshot) } finally { snapshot.fill(0) }
}

internal fun deserializeProfile(input: ByteArray): JSONObject? {
    val json = try {
        if (!NativeClient.available) return null
        NativeClient.importProfile(input)
    } finally {
        input.fill(0)
    }
    return json?.let { JSONObject(it.consumeString()) }
}

internal fun applyValues(values: JSONObject, prefs: SharedPreferences) {
    val editor = prefs.edit()
    values.keys().forEach { key ->
        when (val value = values.get(key)) {
            JSONObject.NULL -> editor.remove(key)
            is Boolean -> editor.putBoolean(key, value)
            is String -> editor.putString(key, value)
            is JSONArray -> editor.putStringSet(key, value.strings().toSet())
        }
    }
    editor.apply()
}
