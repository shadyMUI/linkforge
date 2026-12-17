package com.linkforge.app.photo

import android.Manifest
import android.content.ContentUris
import android.content.Context
import android.content.pm.PackageManager
import android.graphics.Bitmap
import android.os.Build
import android.provider.MediaStore
import android.util.Log
import android.util.Size
import androidx.core.content.ContextCompat
import com.linkforge.app.files.FileStore
import java.io.ByteArrayOutputStream
import uniffi.linkforge_core.RemotePhoto

/** One encoded thumbnail. */
class Thumbnail(
    val mime: String,
    val width: Int,
    val height: Int,
    val bytes: ByteArray,
)

/**
 * Reads the phone gallery for the desktop.
 *
 * Photos stay on the phone: the desktop asks for one page of metadata, then
 * for each thumbnail it shows. A full file is sent only when the user asks
 * to view or save it.
 */
object PhotoStore {

    private const val TAG = "LinkForgePhoto"

    @Volatile
    private var appContext: Context? = null

    /** Keep the context for later requests. */
    fun attach(context: Context) {
        appContext = context.applicationContext
    }

    /** True when the app may read images. */
    fun hasPermission(context: Context): Boolean =
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.TIRAMISU) {
            ContextCompat.checkSelfPermission(
                context,
                Manifest.permission.READ_MEDIA_IMAGES,
            ) == PackageManager.PERMISSION_GRANTED
        } else {
            ContextCompat.checkSelfPermission(
                context,
                Manifest.permission.READ_EXTERNAL_STORAGE,
            ) == PackageManager.PERMISSION_GRANTED
        }

    /** One page of photos, newest first, plus the token for the next page. */
    fun page(limit: Int, pageToken: String): Pair<List<RemotePhoto>, String> {
        val context = appContext ?: return emptyList<RemotePhoto>() to ""
        if (!hasPermission(context)) {
            return emptyList<RemotePhoto>() to ""
        }
        val before = pageToken.toLongOrNull()
        val collection = MediaStore.Images.Media.EXTERNAL_CONTENT_URI
        val projection = arrayOf(
            MediaStore.Images.Media._ID,
            MediaStore.Images.Media.DISPLAY_NAME,
            MediaStore.Images.Media.MIME_TYPE,
            MediaStore.Images.Media.WIDTH,
            MediaStore.Images.Media.HEIGHT,
            MediaStore.Images.Media.SIZE,
            MediaStore.Images.Media.DATE_TAKEN,
            MediaStore.Images.Media.DATE_ADDED,
            MediaStore.Images.Media.BUCKET_DISPLAY_NAME,
        )
        val selection = if (before == null) null else "${MediaStore.Images.Media._ID} < ?"
        val arguments = if (before == null) null else arrayOf(before.toString())
        val rows = ArrayList<RemotePhoto>()
        try {
            context.contentResolver.query(
                collection,
                projection,
                selection,
                arguments,
                "${MediaStore.Images.Media._ID} DESC",
            )?.use { cursor ->
                val idIndex = cursor.getColumnIndexOrThrow(MediaStore.Images.Media._ID)
                val nameIndex = cursor.getColumnIndexOrThrow(MediaStore.Images.Media.DISPLAY_NAME)
                val mimeIndex = cursor.getColumnIndexOrThrow(MediaStore.Images.Media.MIME_TYPE)
                val widthIndex = cursor.getColumnIndexOrThrow(MediaStore.Images.Media.WIDTH)
                val heightIndex = cursor.getColumnIndexOrThrow(MediaStore.Images.Media.HEIGHT)
                val sizeIndex = cursor.getColumnIndexOrThrow(MediaStore.Images.Media.SIZE)
                val takenIndex = cursor.getColumnIndexOrThrow(MediaStore.Images.Media.DATE_TAKEN)
                val addedIndex = cursor.getColumnIndexOrThrow(MediaStore.Images.Media.DATE_ADDED)
                val bucketIndex =
                    cursor.getColumnIndexOrThrow(MediaStore.Images.Media.BUCKET_DISPLAY_NAME)
                while (cursor.moveToNext() && rows.size < limit) {
                    val taken = if (cursor.isNull(takenIndex)) {
                        cursor.getLong(addedIndex) * 1000L
                    } else {
                        cursor.getLong(takenIndex)
                    }
                    rows.add(
                        RemotePhoto(
                            mediaId = cursor.getLong(idIndex),
                            displayName = cursor.getString(nameIndex) ?: "",
                            mime = cursor.getString(mimeIndex) ?: "image/jpeg",
                            width = cursor.getInt(widthIndex).coerceAtLeast(0).toUInt(),
                            height = cursor.getInt(heightIndex).coerceAtLeast(0).toUInt(),
                            sizeBytes = cursor.getLong(sizeIndex).coerceAtLeast(0).toULong(),
                            dateTakenUnixMs = taken.coerceAtLeast(0).toULong(),
                            bucketName = cursor.getString(bucketIndex) ?: "",
                        ),
                    )
                }
            }
        } catch (error: SecurityException) {
            Log.w(TAG, "cannot read the gallery", error)
            return emptyList<RemotePhoto>() to ""
        } catch (error: Exception) {
            Log.w(TAG, "gallery query failed", error)
            return emptyList<RemotePhoto>() to ""
        }
        val next = if (rows.size == limit) rows.last().mediaId.toString() else ""
        return rows to next
    }

    /** A small WebP thumbnail for one photo, or null when it cannot be made. */
    fun thumbnail(mediaId: Long, maxDim: Int): Thumbnail? {
        val context = appContext ?: return null
        if (!hasPermission(context)) {
            return null
        }
        val size = maxDim.coerceIn(64, 1024)
        val uri = ContentUris.withAppendedId(MediaStore.Images.Media.EXTERNAL_CONTENT_URI, mediaId)
        return try {
            val bitmap = context.contentResolver.loadThumbnail(uri, Size(size, size), null)
            val out = ByteArrayOutputStream()
            bitmap.compress(Bitmap.CompressFormat.WEBP_LOSSY, THUMBNAIL_QUALITY, out)
            val width = bitmap.width
            val height = bitmap.height
            bitmap.recycle()
            Thumbnail("image/webp", width, height, out.toByteArray())
        } catch (error: Exception) {
            Log.w(TAG, "thumbnail failed for $mediaId", error)
            null
        }
    }

    /** One chunk of a full photo file. */
    class MediaChunk(
        val mime: String,
        val bytes: ByteArray,
        val last: Boolean,
    )

    /** One chunk of a full photo, read from the MediaStore stream. */
    fun readChunk(mediaId: Long, offset: Long, maxBytes: Int): MediaChunk? {
        val context = appContext ?: return null
        if (!hasPermission(context)) {
            return null
        }
        val limit = maxBytes.coerceIn(1, 512 * 1024)
        val uri = ContentUris.withAppendedId(MediaStore.Images.Media.EXTERNAL_CONTENT_URI, mediaId)
        return try {
            context.contentResolver.openInputStream(uri)?.use { stream ->
                var skipped = 0L
                var atEnd = false
                while (skipped < offset) {
                    val step = stream.skip(offset - skipped)
                    if (step > 0) {
                        skipped += step
                    } else if (stream.read() < 0) {
                        atEnd = true
                        break
                    } else {
                        skipped += 1
                    }
                }
                val mime = context.contentResolver.getType(uri) ?: "application/octet-stream"
                if (atEnd) {
                    return MediaChunk(mime, ByteArray(0), true)
                }
                val buffer = ByteArray(limit)
                var read = 0
                while (read < limit) {
                    val count = stream.read(buffer, read, limit - read)
                    if (count < 0) {
                        break
                    }
                    read += count
                }
                MediaChunk(mime, buffer.copyOf(read), read < limit)
            }
        } catch (error: Exception) {
            Log.w(TAG, "photo read failed for $mediaId", error)
            null
        }
    }

    /**
     * Remove one photo from the gallery. Returns an empty string when the photo
     * is gone, else a message for the desktop.
     */
    fun delete(mediaId: Long): String {
        val context = appContext ?: return "Cannot delete this photo."
        if (hasPermission(context) && !FileStore.hasAccess(context)) {
            return "Allow all files access on the phone to delete photos."
        }
        val uri = ContentUris.withAppendedId(MediaStore.Images.Media.EXTERNAL_CONTENT_URI, mediaId)
        return try {
            val removed = context.contentResolver.delete(uri, null, null)
            if (removed > 0) "" else "This photo is no longer on the phone."
        } catch (error: SecurityException) {
            Log.w(TAG, "photo delete not allowed for $mediaId", error)
            "Allow all files access on the phone to delete photos."
        } catch (error: Exception) {
            Log.w(TAG, "photo delete failed for $mediaId", error)
            "Cannot delete this photo."
        }
    }

    private const val THUMBNAIL_QUALITY = 70
}
