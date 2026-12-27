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
    prefs.edit().writeValues(values).apply()
}

private fun SharedPreferences.Editor.writeValues(values: JSONObject): SharedPreferences.Editor {
    val editor = this
    values.keys().forEach { key ->
        when (val value = values.get(key)) {
            JSONObject.NULL -> editor.remove(key)
            is Boolean -> editor.putBoolean(key, value)
            is String -> editor.putString(key, value)
            is JSONArray -> editor.putStringSet(key, value.strings().toSet())
        }
    }
    return editor
}

internal const val CURRENT_PROFILE = "CURRENT_PROFILE"

internal class ProfileStore(private val prefs: SharedPreferences) {
    val selected get() = prefs.getString(CURRENT_PROFILE, "").orEmpty()
    val names get() = prefs.all.keys.filter { it.startsWith(PROFILE_KEY_HEADER) }
        .map { it.removePrefix(PROFILE_KEY_HEADER) }.sorted()

    private fun change(request: JSONObject): JSONObject {
        val bytes = request.toString().toByteArray()
        return try { JSONObject(NativeClient.profileChange(bytes).consumeString()) }
        finally { bytes.fill(0) }
    }

    fun load(name: String) = prefs.getString(PROFILE_KEY_HEADER + name, null)?.let {
        deserializeProfile(it.toByteArray())?.getJSONObject("values")
    }

    fun migrate(base: String) {
        if (prefs.contains(CURRENT_PROFILE)) return
        // Read legacy records once. Only names are sent to the screen renderer.
        val records = JSONObject()
        names.forEach { records.put(it, prefs.getString(PROFILE_KEY_HEADER + it, null)) }
        val patch = change(JSONObject().put("action", "migrate").put("label", base)
            .put("records", records).put("current", JSONObject(prefs.all.filterKeys(defaults::has))))
        applyValues(patch, prefs)
    }

    fun apply(patch: JSONObject) {
        if (!patch.has(CURRENT_PROFILE)) return applyValues(patch, prefs)
        val key = PROFILE_KEY_HEADER + patch.getString(CURRENT_PROFILE)
        val request = JSONObject().put("action", "select").put("patch", patch)
            .put("active", prefs.getBoolean(OscPrefKey.ROOT_STATE, false))
        if (!patch.has(key)) request.put("previous", prefs.getString(key, null))
        applyValues(change(request), prefs)
    }
}
