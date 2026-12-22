package com.linkforge.app.files

import java.io.File
import java.io.IOException
import java.nio.file.Files
import java.util.UUID

/** Result of [renameFile]. */
internal enum class RenameResult { Done, NameTaken, Failed }

/**
 * Rename [entry] to [target] in the same folder, never over another file.
 *
 * Android's shared storage does not tell upper and lower case apart, so for
 * `photo.JPG` → `photo.jpg` the target already "exists": it is the same file.
 */
internal fun renameFile(entry: File, target: File): RenameResult {
    if (!target.exists()) {
        return if (entry.renameTo(target)) RenameResult.Done else RenameResult.Failed
    }
    if (!isCaseChange(entry, target)) {
        return RenameResult.NameTaken
    }
    if (entry.renameTo(target) && hasExactName(target)) {
        return RenameResult.Done
    }
    // Some storage reports success and keeps the old case: use a name between.
    val between = File(target.parentFile, ".linkforge-${UUID.randomUUID()}.rename")
    if (!entry.renameTo(between)) {
        return RenameResult.Failed
    }
    if (!between.renameTo(target)) {
        between.renameTo(entry)
        return RenameResult.Failed
    }
    return RenameResult.Done
}

private fun isCaseChange(entry: File, target: File): Boolean =
    entry.name != target.name &&
        entry.name.equals(target.name, ignoreCase = true) &&
        try {
            Files.isSameFile(entry.toPath(), target.toPath())
        } catch (_: IOException) {
            false
        }

private fun hasExactName(file: File): Boolean =
    file.parentFile?.list()?.contains(file.name) == true
