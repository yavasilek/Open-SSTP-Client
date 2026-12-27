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

// Drafts live in memory only. The service and tile continue using the last
// selected profile until a save or an explicit connection changes it.
internal class ProfileDraft(val original: String, var name: String, val values: JSONObject) {
    var dirty = original.isEmpty()

    fun update(changes: JSONObject) {
        changes.keys().forEach { key -> values.put(key, changes.get(key)) }
        dirty = true
    }

    fun export(): ByteArray {
        val bytes = values.toString().toByteArray()
        return try { NativeClient.exportProfile(bytes) } finally { bytes.fill(0) }
    }
}

internal class ProfileStore(private val prefs: SharedPreferences) {
    val selected get() = prefs.getString(CURRENT_PROFILE, "").orEmpty()
    val names get() = prefs.all.keys.filter { it.startsWith(PROFILE_KEY_HEADER) }
        .map { it.removePrefix(PROFILE_KEY_HEADER) }.sorted()

    fun nextName(base: String): String {
        var index = 1
        while (prefs.contains(PROFILE_KEY_HEADER + "$base $index")) index++
        return "$base $index"
    }

    private fun decode(raw: String?) =
        raw?.let { deserializeProfile(it.toByteArray())?.getJSONObject("values") }

    fun load(name: String) = decode(prefs.getString(PROFILE_KEY_HEADER + name, null))

    // Match the legacy working copy by its complete normalized configuration.
    // Distinct accounts on the same host must survive the upgrade separately.
    fun migrate(base: String) {
        if (prefs.contains(CURRENT_PROFILE)) return
        val current = exportProfile(prefs).consumeString()
        val normalized = ProfileDraft("", "", defaults).export().consumeString()
        val existing = names
        val patch = JSONObject()
        val name = if (current == normalized) {
            existing.firstOrNull { load(it) != null }.orEmpty()
        } else {
            existing.firstOrNull {
                val values = load(it) ?: return@firstOrNull false
                ProfileDraft("", "", values).export().consumeString() == current
            } ?: nextName(base).also { patch.put(PROFILE_KEY_HEADER + it, current) }
        }
        apply(patch.put(CURRENT_PROFILE, name))
    }

    // Apply the profile record, tile selection and complete service snapshot
    // atomically, including empty certificate paths and empty app lists.
    fun apply(patch: JSONObject) {
        val editor = prefs.edit()
        if (patch.has(CURRENT_PROFILE)) {
            val name = patch.getString(CURRENT_PROFILE)
            val key = PROFILE_KEY_HEADER + name
            val values = if (patch.has(key)) decode(patch.optString(key)) else load(name)
            editor.writeValues(values ?: defaults)
            if (values == null) patch.put(CURRENT_PROFILE, "")
            if (!prefs.getBoolean(OscPrefKey.ROOT_STATE, false)) editor.remove(OscPrefKey.HOME_STATUS)
        }
        editor.writeValues(patch).apply()
    }
}
