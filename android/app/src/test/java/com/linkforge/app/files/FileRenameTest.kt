package com.linkforge.app.files

import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Rule
import org.junit.Test
import org.junit.rules.TemporaryFolder
import java.io.File

class FileRenameTest {

    @get:Rule
    val folder = TemporaryFolder()

    private fun names(): Set<String> = folder.root.list().orEmpty().toSet()

    @Test
    fun aCaseOnlyRenameWorks() {
        val entry = folder.newFile("photo.JPG").apply { writeText("picture") }
        val target = File(folder.root, "photo.jpg")
        assertEquals(RenameResult.Done, renameFile(entry, target))
        assertEquals(setOf("photo.jpg"), names())
        assertEquals("picture", target.readText())
    }

    @Test
    fun aFolderCanChangeCaseToo() {
        val entry = folder.newFolder("Trip")
        File(entry, "a.txt").writeText("a")
        assertEquals(RenameResult.Done, renameFile(entry, File(folder.root, "TRIP")))
        assertEquals(setOf("TRIP"), names())
        assertTrue(File(folder.root, "TRIP/a.txt").isFile)
    }

    @Test
    fun anotherFileIsNeverReplaced() {
        val entry = folder.newFile("a.txt").apply { writeText("a") }
        val other = folder.newFile("b.txt").apply { writeText("b") }
        assertEquals(RenameResult.NameTaken, renameFile(entry, other))
        assertEquals("b", other.readText())
        assertEquals(setOf("a.txt", "b.txt"), names())
    }

    @Test
    fun aNewNameWorksAndAMissingFileFails() {
        val entry = folder.newFile("a.txt")
        assertEquals(RenameResult.Done, renameFile(entry, File(folder.root, "c.txt")))
        assertEquals(setOf("c.txt"), names())
        assertEquals(RenameResult.Failed, renameFile(entry, File(folder.root, "d.txt")))
    }
}
