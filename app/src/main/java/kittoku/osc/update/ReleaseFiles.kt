package kittoku.osc.update

import android.content.Context
import android.content.pm.PackageInfo
import android.content.pm.PackageManager
import android.os.Build
import androidx.core.content.pm.PackageInfoCompat
import kittoku.osc.io.UpdatePlatform
import kittoku.osc.io.https
import org.json.JSONArray
import org.json.JSONObject
import java.io.File

/** The system parser verifies APK signatures. Rust compares the full signer
 * sets and package identities, stages the download and checks its digest. */
internal class ReleaseFiles(private val context: Context) : UpdatePlatform {
    companion object {
        fun directory(context: Context) = File(context.cacheDir, "updates")
        fun apk(context: Context, version: String) = File(directory(context), "$version.apk")

        @Suppress("DEPRECATION")
        private fun describe(info: PackageInfo): JSONObject {
            val signers = if (Build.VERSION.SDK_INT >= 28) info.signingInfo?.apkContentsSigners
                else info.signatures
            return JSONObject().put("package", info.packageName).put("name", info.versionName.orEmpty())
                .put("code", PackageInfoCompat.getLongVersionCode(info))
                .put("signers", JSONArray(signers.orEmpty().map { it.toCharsString() }))
        }

        fun packages(installed: PackageInfo, candidate: PackageInfo): ByteArray =
            JSONArray().put(describe(installed)).put(describe(candidate)).toString().toByteArray()
    }

    override fun download(url: String, path: String, limit: Int) = https(url, null, path, limit)

    @Suppress("DEPRECATION")
    override fun metadata(path: String): ByteArray? {
        val flags = if (Build.VERSION.SDK_INT >= 28) PackageManager.GET_SIGNING_CERTIFICATES
            else PackageManager.GET_SIGNATURES
        val pm = context.packageManager
        return packages(pm.getPackageInfo(context.packageName, flags),
            pm.getPackageArchiveInfo(path, flags) ?: return null)
    }
}
