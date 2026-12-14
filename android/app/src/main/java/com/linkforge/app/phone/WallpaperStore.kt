package com.linkforge.app.phone

import android.app.WallpaperManager
import android.content.Context
import android.graphics.Bitmap
import android.graphics.BitmapFactory
import android.graphics.drawable.BitmapDrawable
import android.graphics.drawable.Drawable
import android.os.Build
import android.os.Environment
import android.util.Log
import android.view.View
import androidx.core.graphics.drawable.toBitmap
import java.io.ByteArrayOutputStream
import kotlin.math.max
import kotlin.math.min

/**
 * Home and lock screen pictures.
 *
 * Android gives them only to apps with access to all files. Without that the
 * id stays empty and the desktop keeps its own colours.
 */
class WallpaperStore(context: Context) {

    private val appContext = context.applicationContext
    private val manager = WallpaperManager.getInstance(appContext)

    /** Changes with either picture; empty when they cannot be read. */
    fun id(): String {
        if (!allowed()) {
            return ""
        }
        val home = manager.getWallpaperId(WallpaperManager.FLAG_SYSTEM)
        val lock = manager.getWallpaperId(WallpaperManager.FLAG_LOCK)
        val live = manager.wallpaperInfo?.component?.flattenToShortString().orEmpty()
        return "$home/$lock/$live"
    }

    fun home(): ByteArray = encode {
        manager.wallpaperInfo?.loadThumbnail(appContext.packageManager)
            ?: if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.UPSIDE_DOWN_CAKE) {
                manager.getDrawable(WallpaperManager.FLAG_SYSTEM)
            } else {
                manager.drawable
            }
    }

    /** Empty when the lock screen shows the home picture. */
    fun lock(): ByteArray {
        if (manager.getWallpaperId(WallpaperManager.FLAG_LOCK) < 0) {
            return ByteArray(0)
        }
        return encode {
            manager.getWallpaperFile(WallpaperManager.FLAG_LOCK)?.use { file ->
                BitmapFactory.decodeFileDescriptor(file.fileDescriptor)
                    ?.let { BitmapDrawable(appContext.resources, it) }
            }
        }
    }

    private fun allowed(): Boolean =
        Build.VERSION.SDK_INT < Build.VERSION_CODES.TIRAMISU ||
            Environment.isExternalStorageManager()

    private fun encode(load: () -> Drawable?): ByteArray = try {
        load()?.let { compress(screenPart(it)) } ?: ByteArray(0)
    } catch (error: Exception) {
        Log.w(TAG, "wallpaper not readable", error)
        ByteArray(0)
    }

    /**
     * The part of the picture the first home page shows: a picture wider than
     * the screen starts at its left edge, or at the right one in languages
     * written from right to left.
     */
    private fun screenPart(picture: Drawable): Bitmap {
        val metrics = appContext.resources.displayMetrics
        val ratio = min(metrics.widthPixels, metrics.heightPixels).toFloat() /
            max(metrics.widthPixels, metrics.heightPixels)
        val width = (HEIGHT_PX * ratio).toInt()
        val sourceWidth = picture.intrinsicWidth.coerceAtLeast(1)
        val sourceHeight = picture.intrinsicHeight.coerceAtLeast(1)
        val scale = max(width.toFloat() / sourceWidth, HEIGHT_PX.toFloat() / sourceHeight)
        val scaled = picture.toBitmap(
            max(width, (sourceWidth * scale).toInt()),
            max(HEIGHT_PX, (sourceHeight * scale).toInt()),
        )
        val fromRight = appContext.resources.configuration.layoutDirection ==
            View.LAYOUT_DIRECTION_RTL
        return Bitmap.createBitmap(
            scaled,
            if (fromRight) scaled.width - width else 0,
            (scaled.height - HEIGHT_PX) / 2,
            width,
            HEIGHT_PX,
        )
    }

    private fun compress(bitmap: Bitmap): ByteArray {
        val out = ByteArrayOutputStream()
        bitmap.compress(Bitmap.CompressFormat.WEBP_LOSSY, QUALITY, out)
        return out.toByteArray()
    }

    private companion object {
        const val TAG = "LinkForgeWallpaper"
        const val HEIGHT_PX = 1400
        const val QUALITY = 82
    }
}
