package com.linkforge.app.phone

import android.content.Context
import android.content.Intent
import android.graphics.Bitmap
import android.util.Log
import androidx.core.graphics.drawable.toBitmap
import uniffi.linkforge_core.PhoneApp
import java.io.ByteArrayOutputStream

/** Apps with a launcher icon. */
class AppStore(context: Context) {

    private val appContext = context.applicationContext

    fun all(): List<PhoneApp> {
        val packages = appContext.packageManager
        val launcher = Intent(Intent.ACTION_MAIN).addCategory(Intent.CATEGORY_LAUNCHER)
        return packages.queryIntentActivities(launcher, 0)
            .asSequence()
            .filter { it.activityInfo.packageName != appContext.packageName }
            .distinctBy { it.activityInfo.packageName }
            .take(MAX_APPS)
            .map { info ->
                PhoneApp(
                    `package` = info.activityInfo.packageName,
                    label = info.loadLabel(packages).toString(),
                    icon = try {
                        encode(info.loadIcon(packages).toBitmap(ICON_PX, ICON_PX))
                    } catch (error: RuntimeException) {
                        Log.w(TAG, "icon skipped", error)
                        ByteArray(0)
                    },
                )
            }
            .sortedBy { it.label.lowercase() }
            .toList()
    }

    /** Intent that opens one app, or `null` when it has no launcher entry. */
    fun launchIntent(name: String): Intent? =
        appContext.packageManager.getLaunchIntentForPackage(name)
            ?.addFlags(Intent.FLAG_ACTIVITY_NEW_TASK)

    private fun encode(bitmap: Bitmap): ByteArray {
        val out = ByteArrayOutputStream()
        bitmap.compress(Bitmap.CompressFormat.WEBP_LOSSY, ICON_QUALITY, out)
        return out.toByteArray()
    }

    private companion object {
        const val TAG = "LinkForgeApps"
        const val MAX_APPS = 600
        const val ICON_PX = 96
        const val ICON_QUALITY = 80
    }
}
