package kittoku.osc.preference

import android.content.Intent
import android.content.pm.ApplicationInfo
import android.content.pm.PackageManager


internal fun getInstalledAppInfos(doShowBackgroundApps: Boolean, pm: PackageManager): List<ApplicationInfo> {
    val appInfos = if (doShowBackgroundApps) {
        pm.getInstalledApplications(PackageManager.GET_META_DATA)
    } else {
        Intent(Intent.ACTION_MAIN).let { intent ->
            intent.addCategory(Intent.CATEGORY_LAUNCHER)
            pm.queryIntentActivities(intent, 0).map { it.activityInfo.applicationInfo }
        }
    }

    return appInfos.distinctBy { it.packageName }
}
