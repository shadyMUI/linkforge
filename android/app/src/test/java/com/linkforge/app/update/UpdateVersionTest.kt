package com.linkforge.app.update

import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test

class UpdateVersionTest {

    @Test
    fun versionsCompareAsNumbers() {
        assertTrue(isNewerVersion("v0.1.8", "0.1.7"))
        assertTrue(isNewerVersion("0.2.0", "0.1.9"))
        assertTrue(isNewerVersion("1.0.0", "0.9.9"))
        assertFalse(isNewerVersion("v0.1.7", "0.1.7"))
        assertFalse(isNewerVersion("v0.1.6", "0.1.7"))
    }

    @Test
    fun tagsParseWithOrWithoutThePrefix() {
        assertEquals(AppVersion(0, 1, 8), parseUpdateVersion("v0.1.8"))
        assertEquals(AppVersion(0, 1, 8), parseUpdateVersion("0.1.8"))
        assertEquals(AppVersion(1, 2, 3), parseUpdateVersion("v1.2.3-test"))
        assertNull(parseUpdateVersion("bad"))
    }
}
