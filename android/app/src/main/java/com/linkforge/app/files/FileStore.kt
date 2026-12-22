package com.linkforge.app.files

import android.Manifest
import android.content.Context
import android.content.pm.PackageManager
import android.os.Build
import android.os.Environment
import android.util.Log
import androidx.core.content.ContextCompat
import uniffi.linkforge_core.RemoteFileEntry
import java.io.File
import java.io.RandomAccessFile
import java.util.concurrent.ConcurrentHashMap

/**
 * Lists phone folders and moves file bytes for the desktop.
 *
 * The phone keeps the files: the desktop asks for a folder, then for chunks of
 * one file. Uploaded files land in the folder the desktop shows, and every path
 * must stay inside shared storage.
 */
object FileStore {

    private const val TAG = "LinkForgeFiles"
    private const val NAME_TAKEN = "A file with this name already exists."

    /** One more than the core sends, so it sees and reports that it cut the list. */
    private const val MAX_ENTRIES = 2001

    /** Unfinished uploads by transfer id. */
    private val uploads = ConcurrentHashMap<String, File>()

    /** One folder listing. */
    data class Listing(
        val path: String,
        val entries: List<RemoteFileEntry>,
        val freeBytes: Long,
        val writable: Boolean,
    )

    /**
     * One file chunk; `last` marks the end of the file. The size and the time
     * tell the desktop when the file changed between two chunks.
     */
    class Chunk(
        val bytes: ByteArray,
        val last: Boolean,
        val totalBytes: Long,
        val mtimeUnixMs: Long,
    )

    /** Shared storage root, usually `/storage/emulated/0`. */
    fun root(): String = Environment.getExternalStorageDirectory().absolutePath

    /** True when the app may read and write shared storage. */
    fun hasAccess(context: Context): Boolean =
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.R) {
            Environment.isExternalStorageManager()
        } else {
            ContextCompat.checkSelfPermission(
                context,
                Manifest.permission.READ_EXTERNAL_STORAGE,
            ) == PackageManager.PERMISSION_GRANTED
        }

    /** List one folder, or null when it is outside shared storage. */
    fun list(path: String): Listing? {
        val dir = resolveDir(path) ?: return null
        val children = dir.listFiles() ?: return null
        val entries = children
            .asSequence()
            .map { file ->
                RemoteFileEntry(
                    path = file.absolutePath,
                    name = file.name,
                    isDir = file.isDirectory,
                    sizeBytes = if (file.isDirectory) 0uL else file.length().coerceAtLeast(0).toULong(),
                    mtimeUnixMs = file.lastModified().coerceAtLeast(0).toULong(),
                    hidden = file.name.startsWith('.'),
                )
            }
            .sortedWith(compareBy({ !it.isDir }, { it.name.lowercase() }))
            .take(MAX_ENTRIES)
            .toList()
        return Listing(dir.absolutePath, entries, dir.usableSpace, dir.canWrite())
    }

    /** Read up to `maxBytes` from `offset`, or null when the file is unreadable. */
    fun readChunk(path: String, offset: Long, maxBytes: Int): Chunk? {
        val file = resolveFile(path) ?: return null
        return try {
            RandomAccessFile(file, "r").use { handle ->
                val length = handle.length()
                val modified = file.lastModified().coerceAtLeast(0)
                if (offset >= length) {
                    return Chunk(ByteArray(0), true, length, modified)
                }
                val size = minOf(maxBytes.toLong(), length - offset).toInt()
                val buffer = ByteArray(size)
                var read = 0
                handle.seek(offset)
                while (read < size) {
                    val count = handle.read(buffer, read, size - read)
                    if (count <= 0) {
                        break
                    }
                    read += count
                }
                val cut = if (read == size) buffer else buffer.copyOf(read)
                Chunk(cut, offset + read >= length, length, modified)
            }
        } catch (error: Exception) {
            Log.w(TAG, "cannot read $path", error)
            null
        }
    }

    /**
     * Write one chunk at `offset`; returns the new file size.
     *
     * Bytes go to a hidden `.part` file. Only the last chunk gives it the real
     * name, so a broken upload never leaves half a file, and a file that
     * already has this name is never replaced.
     */
    fun writeChunk(
        transferId: String,
        targetDir: String,
        fileName: String,
        offset: Long,
        data: ByteArray,
        last: Boolean,
    ): Long {
        val target = File(resolveOrCreateDir(targetDir), cleanName(fileName))
        val part = if (offset == 0L) {
            if (target.exists()) {
                error(NAME_TAKEN)
            }
            val id = transferId.filter { it.isLetterOrDigit() }.take(64)
            File(target.parentFile, ".linkforge-$id.part").also { uploads[transferId] = it }
        } else {
            uploads[transferId] ?: error("The upload was interrupted. Try again.")
        }
        try {
            RandomAccessFile(part, "rw").use { handle ->
                handle.seek(offset)
                handle.write(data)
                if (last) {
                    handle.setLength(offset + data.size)
                }
            }
            if (last) {
                if (target.exists()) {
                    error(NAME_TAKEN)
                }
                if (!part.renameTo(target)) {
                    error("Cannot save this file.")
                }
                uploads.remove(transferId)
            }
        } catch (error: Exception) {
            uploads.remove(transferId)
            part.delete()
            throw error
        }
        return offset + data.size
    }

    /** Remove the uploads that the closed session left unfinished. */
    fun discardUploads() {
        for (id in uploads.keys.toList()) {
            uploads.remove(id)?.delete()
        }
    }

    /** Rename one file or folder in its own folder; returns the new path. */
    fun rename(path: String, newName: String): String {
        val entry = resolveEntry(path) ?: error("This file is not available.")
        val parent = entry.parentFile ?: error("This file is not available.")
        val target = File(parent, cleanName(newName))
        when (renameFile(entry, target)) {
            RenameResult.Done -> Unit
            RenameResult.NameTaken -> error(NAME_TAKEN)
            RenameResult.Failed -> error("Cannot rename this file.")
        }
        return target.absolutePath
    }

    /** Delete one file or folder; a folder also loses everything inside. */
    fun delete(path: String, recursive: Boolean) {
        val entry = resolveEntry(path) ?: error("This file is not available.")
        if (entry.isDirectory && !recursive && entry.list()?.isNotEmpty() == true) {
            error("This folder is not empty.")
        }
        val removed = if (entry.isDirectory) entry.deleteRecursively() else entry.delete()
        if (!removed) {
            error("Cannot delete this file.")
        }
    }

    /** One existing file or folder inside the storage root, or null. */
    private fun resolveEntry(path: String): File? {
        val root = try {
            File(root()).canonicalFile
        } catch (error: Exception) {
            Log.w(TAG, "cannot resolve the storage root", error)
            return null
        }
        val entry = try {
            File(path).canonicalFile
        } catch (error: Exception) {
            return null
        }
        if (entry == root || !entry.path.startsWith(root.path + File.separator)) {
            return null
        }
        return if (entry.exists()) entry else null
    }

    private fun resolveDir(path: String): File? {
        val root = try {
            File(root()).canonicalFile
        } catch (error: Exception) {
            Log.w(TAG, "cannot resolve the storage root", error)
            return null
        }
        val dir = try {
            (if (path.isBlank()) root else File(path)).canonicalFile
        } catch (error: Exception) {
            return null
        }
        if (dir != root && !dir.path.startsWith(root.path + File.separator)) {
            return null
        }
        return if (dir.isDirectory) dir else null
    }

    private fun resolveFile(path: String): File? {
        val parent = File(path).parent ?: return null
        val dir = resolveDir(parent) ?: return null
        val file = try {
            File(dir, File(path).name).canonicalFile
        } catch (error: Exception) {
            return null
        }
        return if (file.isFile && file.canRead()) file else null
    }

    private fun resolveOrCreateDir(path: String): File {
        val existing = resolveDir(path)
        if (existing != null) {
            return existing
        }
        val root = File(root()).canonicalFile
        val dir = File(path).canonicalFile
        if (dir != root && !dir.path.startsWith(root.path + File.separator)) {
            error("path is outside shared storage")
        }
        if (!dir.exists() && !dir.mkdirs()) {
            error("cannot create the folder")
        }
        return dir
    }

    private fun cleanName(name: String): String {
        val clean = name.trim().replace('/', '_').replace('\\', '_')
        require(clean.isNotEmpty() && clean != "." && clean != "..") { "bad file name" }
        return clean
    }
}
