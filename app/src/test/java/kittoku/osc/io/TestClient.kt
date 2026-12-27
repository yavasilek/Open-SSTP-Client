package kittoku.osc.io

import android.content.SharedPreferences

// Host-only probes, deliberately absent from the APK and Android library.
internal object TestClient {
    init { check(NativeClient.available) }

    external fun readProfile(input: java.io.InputStream): ByteArray?
    external fun settings(): ByteArray
    external fun snapshot(prefs: SharedPreferences): ByteArray
    external fun updatePlan(data: ByteArray, installed: String, arm64: Boolean): ByteArray?
    external fun importProfile(profile: ByteArray): ByteArray?
    external fun exportProfile(preferences: ByteArray): ByteArray
    external fun validate(preferences: ByteArray): String?
    external fun status(link: ByteArray): String?
    external fun run(platform: NativePlatform, preferences: ByteArray): String?
}
