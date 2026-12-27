package kittoku.osc.preference

import android.content.SharedPreferences
import kittoku.osc.io.NativeClient
import kittoku.osc.io.TestClient
import org.json.JSONObject

// Legacy profile fixtures for Android tests.
private fun ByteArray.consumeString(): String =
    try { String(this, Charsets.UTF_8) } finally { fill(0) }

internal fun exportProfile(prefs: SharedPreferences): ByteArray {
    val snapshot = TestClient.snapshot(prefs)
    return try { TestClient.exportProfile(snapshot) } finally { snapshot.fill(0) }
}

internal fun deserializeProfile(input: ByteArray): JSONObject? {
    val json = try {
        if (!NativeClient.available) return null
        TestClient.importProfile(input)
    } finally {
        input.fill(0)
    }
    return json?.let { JSONObject(it.consumeString()) }
}

internal class ProfileStore(private val prefs: SharedPreferences) {
    val selected get() = prefs.getString(CURRENT_PROFILE, "").orEmpty()
    val names get() = prefs.all.keys.filter { it.startsWith("PROFILE.") }.map { it.removePrefix("PROFILE.") }
    fun load(name: String) = prefs.getString("PROFILE." + name, null)?.let {
        deserializeProfile(Vault.open("PROFILE.$name", it))?.getJSONObject("values")
    }
    fun migrate(base: String) = NativeClient.migrate(prefs,base)
}

// Robolectric has no Android Keystore provider. Production has no software fallback.
internal fun installTestKey() {
    val field = Vault::class.java.getDeclaredField("cached").apply { isAccessible = true }
    field.set(null, javax.crypto.KeyGenerator.getInstance("AES").apply { init(256) }.generateKey())
}
