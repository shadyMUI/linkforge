package com.linkforge.app.clipboard

import android.content.ClipData
import android.content.ClipboardManager
import android.content.Context
import android.os.Handler
import android.os.Looper
import android.os.PersistableBundle
import android.util.Log

/**
 * The phone side of clipboard sync.
 *
 * The desktop pushes text while a session is live; [setText] writes it. The
 * reverse path is assisted: the user taps "Send clipboard to desktop" in the
 * app, and [readText] works because the activity is in the foreground. Android
 * 10 and later hide the clipboard from background apps, so there is no silent
 * read in Base Mode.
 */
class ClipboardBridge(context: Context) {

    private val appContext = context.applicationContext
    private val handler = Handler(Looper.getMainLooper())

    /** Write text on the main thread; safe from any session callback. */
    fun setText(text: String, sensitive: Boolean) {
        if (text.isEmpty()) {
            return
        }
        handler.post {
            try {
                val manager = appContext.getSystemService(ClipboardManager::class.java)
                val clip = ClipData.newPlainText(LABEL, text)
                if (sensitive) {
                    // Android then hides the text in its clipboard preview.
                    clip.description.extras = PersistableBundle().apply {
                        putBoolean(SENSITIVE, true)
                    }
                }
                manager.setPrimaryClip(clip)
            } catch (error: RuntimeException) {
                Log.w(TAG, "clipboard write failed", error)
            }
        }
    }

    /**
     * Read the current clipboard text. Must run while the app is in the
     * foreground; Android returns null otherwise.
     */
    fun readText(): String? = try {
        val manager = appContext.getSystemService(ClipboardManager::class.java)
        val clip = manager.primaryClip
        if (clip == null || clip.itemCount == 0) {
            null
        } else {
            clip.getItemAt(0)
                .coerceToText(appContext)
                ?.toString()
                ?.takeIf { it.isNotEmpty() }
        }
    } catch (error: RuntimeException) {
        Log.w(TAG, "clipboard read failed", error)
        null
    }

    /** True when the app that copied the text marked it as a secret. */
    fun isSensitive(): Boolean = try {
        appContext.getSystemService(ClipboardManager::class.java)
            .primaryClipDescription
            ?.extras
            ?.getBoolean(SENSITIVE, false) ?: false
    } catch (error: RuntimeException) {
        false
    }

    private companion object {
        /** `ClipDescription.EXTRA_IS_SENSITIVE`, readable before Android 13 too. */
        const val SENSITIVE = "android.content.extra.IS_SENSITIVE"
        const val TAG = "LinkForgeClipboard"
        const val LABEL = "LinkForge"
    }
}
