package kittoku.osc.update

import android.content.Context
import android.content.pm.PackageInfo
import android.content.pm.PackageManager
import android.os.Build
import androidx.core.content.pm.PackageInfoCompat
import kittoku.osc.BuildConfig
import kittoku.osc.io.NativeClient
import org.json.JSONObject
import java.io.ByteArrayOutputStream
import java.io.File
import java.io.IOException
import java.io.OutputStream
import java.net.URL
import java.security.MessageDigest
import javax.net.ssl.HttpsURLConnection

internal class InvalidUpdate : IOException()

internal object ReleaseFiles {
    // Numeric repository ID stays the same when the GitHub project is renamed.
    const val LATEST = "https://api.github.com/repositories/1487729565/releases/latest"
    private const val MAX_APK = 32 * 1024 * 1024

    private fun download(url: String, out: OutputStream, limit: Int) {
        val request = URL(url).openConnection() as HttpsURLConnection
        try {
            request.connectTimeout = 12000
            request.readTimeout = 20000
            request.instanceFollowRedirects = false
            request.useCaches = false
            request.setRequestProperty("User-Agent", "Open-SSTP-Client-Rust/" + BuildConfig.VERSION_NAME)
            if (request.responseCode != 200 || request.contentLength > limit) throw IOException()
            request.inputStream.use { input ->
                val buffer = ByteArray(16384)
                var remaining = limit
                while (true) {
                    if (Thread.currentThread().isInterrupted) throw IOException()
                    val size = input.read(buffer)
                    if (size < 0) break
                    remaining -= size
                    if (remaining < 0) throw IOException()
                    out.write(buffer, 0, size)
                }
            }
        } finally {
            request.disconnect()
        }
    }

    private fun get(url: String, limit: Int) =
        ByteArrayOutputStream().apply { download(url, this, limit) }.toByteArray()

    fun latest(): JSONObject? {
        if (!NativeClient.available) throw IOException()
        val result = NativeClient.updatePlan(
            get(LATEST, 512 * 1024), BuildConfig.VERSION_NAME,
            Build.SUPPORTED_ABIS.firstOrNull() == "arm64-v8a"
        ) ?: throw InvalidUpdate()
        return JSONObject(String(result, Charsets.UTF_8)).takeIf { it.has("version") }
    }

    internal fun checksum(sums: String, name: String): String {
        val entries = sums.lineSequence().map { it.trim().split(Regex("\\s+"), limit = 2) }
            .filter { it.size == 2 && it[1] == name }.toList()
        return entries.singleOrNull()?.first()?.lowercase()
            ?.takeIf { it.matches(Regex("[a-f0-9]{64}")) } ?: throw InvalidUpdate()
    }

    internal fun digest(file: File): String {
        val hash = MessageDigest.getInstance("SHA-256")
        file.inputStream().use { input ->
            val buffer = ByteArray(16384)
            while (true) {
                val size = input.read(buffer)
                if (size < 0) break
                hash.update(buffer, 0, size)
            }
        }
        return hash.digest().joinToString("") { "%02x".format(it) }
    }

    @Suppress("DEPRECATION")
    private fun signers(info: PackageInfo) = if (Build.VERSION.SDK_INT >= 28) {
        info.signingInfo?.apkContentsSigners?.toSet().orEmpty()
    } else info.signatures?.toSet().orEmpty()

    internal fun compatible(installed: PackageInfo, apk: PackageInfo, version: String): Boolean =
        apk.packageName == installed.packageName && apk.versionName == version &&
            PackageInfoCompat.getLongVersionCode(apk) > PackageInfoCompat.getLongVersionCode(installed) &&
            signers(installed).isNotEmpty() && signers(installed) == signers(apk)

    @Suppress("DEPRECATION")
    fun verify(context: Context, file: File, version: String, sha: String) {
        if (file.length() !in 1L..MAX_APK.toLong() || digest(file) != sha) throw InvalidUpdate()
        val pm = context.packageManager
        val flags = if (Build.VERSION.SDK_INT >= 28) PackageManager.GET_SIGNING_CERTIFICATES
            else PackageManager.GET_SIGNATURES
        val installed = pm.getPackageInfo(context.packageName, flags)
        val candidate = pm.getPackageArchiveInfo(file.absolutePath, flags) ?: throw InvalidUpdate()
        if (!compatible(installed, candidate, version)) throw InvalidUpdate()
    }

    fun apk(context: Context, version: String) = File(context.cacheDir, "updates/$version.apk")

    fun fetch(context: Context, plan: JSONObject): String {
        val base = plan.getString("base")
        val name = plan.getString("name")
        val version = plan.getString("version")
        val sha = checksum(String(get(base + plan.getString("sums"), 16384), Charsets.UTF_8), name)
        val target = apk(context, version)
        val directory = checkNotNull(target.parentFile)
        directory.mkdirs()
        // PackageManager requires an .apk suffix. Keep the partial file private.
        val tmp = File.createTempFile("update-", ".apk", directory)
        try {
            tmp.outputStream().use { download(base + name, it, MAX_APK) }
            verify(context, tmp, version, sha)
            if (!tmp.renameTo(target)) throw IOException()
        } finally {
            tmp.delete()
        }
        return sha
    }
}
