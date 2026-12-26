package kittoku.osc.preference

import android.content.SharedPreferences
import kittoku.osc.io.NativeClient
import kittoku.osc.preference.accessor.getBooleanPrefValue
import kittoku.osc.preference.accessor.getIntPrefValue
import kittoku.osc.preference.accessor.getSetPrefValue
import kittoku.osc.preference.accessor.getStringPrefValue
import kittoku.osc.preference.accessor.getURIPrefValue
import org.json.JSONArray
import org.json.JSONObject

private val booleans = DEFAULT_BOOLEAN_MAP.keys - setOf(OscPrefKey.ROOT_STATE, OscPrefKey.HOME_CONNECTOR)
private val strings = DEFAULT_STRING_MAP.keys - OscPrefKey.HOME_STATUS

// Only Android owns the preference store. Never import transient service state.
internal fun serializeProfile(prefs: SharedPreferences): String {
    val result = JSONObject()
    fun putMap(name: String, keys: Set<OscPrefKey>, value: (OscPrefKey) -> Any?) {
        val map = JSONObject()
        keys.forEach { key -> value(key)?.let { map.put(key.name, it) } }
        result.put(name, map)
    }
    putMap("booleanSetting", booleans) { getBooleanPrefValue(it, prefs) }
    putMap("intSetting", DEFAULT_INT_MAP.keys) { getIntPrefValue(it, prefs) }
    putMap("stringSetting", strings) { getStringPrefValue(it, prefs) }
    putMap("setSetting", DEFAULT_SET_MAP.keys) { JSONArray(getSetPrefValue(it, prefs).toList()) }
    putMap("uriSetting", DEFAULT_URI_MAP.keys) { getURIPrefValue(it, prefs)?.toString() }
    return result.toString()
}

internal fun deserializeProfile(serialized: String): JSONObject? {
    if (!NativeClient.available) return null
    val input = serialized.toByteArray()
    val json = try { NativeClient.normalize(input) } finally { input.fill(0) }
    return json?.let {
        try { JSONObject(String(it, Charsets.UTF_8)) } finally { it.fill(0) }
    }
}

internal fun importProfile(profile: JSONObject?, prefs: SharedPreferences) {
    val editor = prefs.edit()
    val flags = profile?.getJSONObject("booleanSetting")
    val ints = profile?.getJSONObject("intSetting")
    val text = profile?.getJSONObject("stringSetting")
    val sets = profile?.getJSONObject("setSetting")
    val uris = profile?.getJSONObject("uriSetting")
    booleans.forEach { key ->
        val fallback = DEFAULT_BOOLEAN_MAP.getValue(key)
        editor.putBoolean(key.name, flags?.optBoolean(key.name, fallback) ?: fallback)
    }
    DEFAULT_INT_MAP.forEach { (key, fallback) ->
        editor.putString(key.name, (ints?.optInt(key.name, fallback) ?: fallback).toString())
    }
    strings.forEach { key ->
        val fallback = DEFAULT_STRING_MAP.getValue(key)
        editor.putString(key.name, text?.optString(key.name, fallback) ?: fallback)
    }
    DEFAULT_SET_MAP.forEach { (key, fallback) ->
        val array = sets?.optJSONArray(key.name)
        val value = array?.let { List(it.length(), it::getString).toSet() } ?: fallback
        editor.putStringSet(key.name, value)
    }
    DEFAULT_URI_MAP.keys.forEach { editor.putString(it.name, uris?.optString(it.name).orEmpty()) }
    editor.apply()
}

internal fun summarizeProfile(profile: JSONObject): String {
    val strings = profile.getJSONObject("stringSetting")
    val hostname = strings.optString("HOME_HOSTNAME")
    val username = strings.optString("HOME_USERNAME")
    val port = profile.getJSONObject("intSetting").optInt("SSL_PORT", 443)
    return "[Hostname]\n$hostname\n\n[Username]\n$username\n\n[Port Number]\n$port"
}
