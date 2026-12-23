package com.linkforge.app.pc

import android.content.Context

/** How sharp the picture of the PC is. */
enum class PcQuality(val maxWidth: Int, val jpegQuality: Int, val maxFps: Int) {
    /** The real pixels of the PC; the PC never enlarges its screen. */
    Sharp(maxWidth = 2560, jpegQuality = 80, maxFps = 12),

    /** A smaller picture for a slow connection. */
    Light(maxWidth = 1280, jpegQuality = 65, maxFps = 12),
}

/** Choices for the PC screen that stay after the app closes. */
class PcSettings(context: Context) {
    private val prefs = context.applicationContext.getSharedPreferences("pc_remote", Context.MODE_PRIVATE)

    var quality: PcQuality
        get() = PcQuality.entries.firstOrNull { it.name == prefs.getString(QUALITY, null) } ?: PcQuality.Sharp
        set(value) = prefs.edit().putString(QUALITY, value.name).apply()

    var autoZoom: Boolean
        get() = prefs.getBoolean(AUTO_ZOOM, true)
        set(value) = prefs.edit().putBoolean(AUTO_ZOOM, value).apply()

    private companion object {
        const val QUALITY = "quality"
        const val AUTO_ZOOM = "auto_zoom"
    }
}
