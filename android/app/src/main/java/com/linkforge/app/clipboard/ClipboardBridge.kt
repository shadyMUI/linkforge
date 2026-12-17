package com.linkforge.app.clipboard

import android.content.ClipData
import android.content.ClipboardManager
import android.content.Context
import android.os.Handler
import android.os.Looper
import android.os.PersistableBundle
import android.util.Log
import androidx.core.content.FileProvider
import java.io.ByteArrayOutputStream
import java.io.File
import java.io.InputStream

/** An image read from the phone clipboard, encoded as PNG, JPEG or WebP. */
data class ClipboardImage(val mime: String, val bytes: ByteArray)

/**
 * The phone side of clipboard sync.
 *
 * The desktop pushes text or images while a session is live; [setText] and
 * [setImage] write them. The reverse path is assisted: the user taps "Send
 * clipboard to desktop" in the app, and [readText] and [readImage] work
 * because the activity is in the foreground. Android 10 and later hide the
 * clipboard from background apps, so there is no silent read in Base Mode.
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
                    clip.description.extras = sensitiveExtras()
                }
                manager.setPrimaryClip(clip)
            } catch (error: RuntimeException) {
                Log.w(TAG, "clipboard write failed", error)
            }
        }
    }

    /**
     * Write an image on the main thread. The bytes go to a cache file exposed
     * through [FileProvider], because a clipboard image is a content URI.
     */
    fun setImage(mime: String, bytes: ByteArray, sensitive: Boolean) {
        if (bytes.isEmpty() || bytes.size > MAX_IMAGE_BYTES) {
            return
        }
        val normalized = normalizeImageMime(mime) ?: return
        handler.post {
            try {
                val extension = when (normalized) {
                    "image/png" -> "png"
                    "image/webp" -> "webp"
                    else -> "jpg"
                }
                val dir = File(appContext.cacheDir, CLIP_DIR).apply { mkdirs() }
                dir.listFiles()?.forEach { it.delete() }
                val file = File(dir, "clip.$extension")
                file.writeBytes(bytes)
                val uri = FileProvider.getUriForFile(
                    appContext,
                    "${appContext.packageName}.files",
                    file,
                )
                val clip = ClipData.newUri(appContext.contentResolver, LABEL, uri)
                if (sensitive) {
                    clip.description.extras = sensitiveExtras()
                }
                appContext.getSystemService(ClipboardManager::class.java).setPrimaryClip(clip)
                Log.i(TAG, "clipboard image set: $normalized, ${bytes.size} bytes")
            } catch (error: Exception) {
                Log.w(TAG, "clipboard image write failed", error)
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

    /**
     * Read a clipboard image (PNG, JPEG or WebP, up to 8 MiB). Returns null
     * when the clipboard holds text, another format, or a larger image.
     */
    fun readImage(): ClipboardImage? = try {
        val manager = appContext.getSystemService(ClipboardManager::class.java)
        val clip = manager.primaryClip
        if (clip == null || clip.itemCount == 0) {
            null
        } else {
            val uri = clip.getItemAt(0).uri
            if (uri == null) {
                null
            } else {
                val resolver = appContext.contentResolver
                val mime = normalizeImageMime(resolver.getType(uri))
                if (mime == null) {
                    null
                } else {
                    val bytes = resolver.openInputStream(uri)?.use { readLimited(it) }
                    if (bytes == null || bytes.isEmpty()) null else ClipboardImage(mime, bytes)
                }
            }
        }
    } catch (error: Exception) {
        Log.w(TAG, "clipboard image read failed", error)
        null
    }

    /** True when the app that copied the content marked it as a secret. */
    fun isSensitive(): Boolean = try {
        appContext.getSystemService(ClipboardManager::class.java)
            .primaryClipDescription
            ?.extras
            ?.getBoolean(SENSITIVE, false) ?: false
    } catch (error: RuntimeException) {
        false
    }

    private fun readLimited(input: InputStream): ByteArray? {
        val output = ByteArrayOutputStream()
        val buffer = ByteArray(64 * 1024)
        while (true) {
            val count = input.read(buffer)
            if (count < 0) {
                break
            }
            if (output.size() + count > MAX_IMAGE_BYTES) {
                return null
            }
            output.write(buffer, 0, count)
        }
        return output.toByteArray()
    }

    private fun sensitiveExtras(): PersistableBundle = PersistableBundle().apply {
        putBoolean(SENSITIVE, true)
    }

    private fun normalizeImageMime(type: String?): String? = when (type?.lowercase()) {
        "image/png" -> "image/png"
        "image/jpeg", "image/jpg" -> "image/jpeg"
        "image/webp" -> "image/webp"
        else -> null
    }

    private companion object {
        /** `ClipDescription.EXTRA_IS_SENSITIVE`, readable before Android 13 too. */
        const val SENSITIVE = "android.content.extra.IS_SENSITIVE"
        const val TAG = "LinkForgeClipboard"
        const val LABEL = "LinkForge"
        const val CLIP_DIR = "clipboard"
        const val MAX_IMAGE_BYTES = 8 * 1024 * 1024
    }
}
