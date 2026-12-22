package com.linkforge.app.pc

import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test

class PcCombosTest {

    @Test
    fun everyComboIsUniqueAndLowercase() {
        val combos = PcCombos.all.map { it.combo }
        assertEquals(combos.size, combos.toSet().size)
        assertTrue(combos.size >= 20)
        combos.forEach { combo ->
            assertTrue("empty combo", combo.isNotBlank())
            assertEquals("combo must be lowercase: $combo", combo.lowercase(), combo)
            assertFalse("spaces in combo: $combo", combo.contains(' '))
        }
    }

    @Test
    fun menuCoversCtrlShiftAltAndWin() {
        val combos = PcCombos.all.map { it.combo }
        assertTrue(combos.any { it.startsWith("ctrl+") })
        assertTrue(combos.any { it.startsWith("ctrl+shift+") })
        assertTrue(combos.any { it.startsWith("alt+") })
        assertTrue(combos.any { it.startsWith("win+") })
        assertTrue(combos.any { it.startsWith("shift+") })
        assertTrue("single Win key for the Start menu", combos.contains("win"))
    }

    @Test
    fun everyEntryHasKeysAndALabel() {
        PcCombos.all.forEach { entry ->
            assertTrue("missing keys in $entry", entry.keys.isNotBlank())
            assertTrue("missing label in $entry", entry.label != 0)
        }
    }

    @Test
    fun theCommonEditingKeysArePresent() {
        val combos = PcCombos.all.map { it.combo }
        listOf("ctrl+c", "ctrl+v", "ctrl+x", "ctrl+z", "ctrl+a", "ctrl+s", "alt+tab", "alt+f4").forEach {
            assertTrue("missing $it", combos.contains(it))
        }
    }

    @Test
    fun theScreenshotKeyHasANeutralName() {
        assertEquals("PrtSc", PcCombos.all.single { it.combo == "printscreen" }.keys)
    }
}
