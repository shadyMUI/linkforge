package com.linkforge.app.pro

import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test

class DirectShellTest {

    @Test
    fun theServerStartsFromTheApkWithTheTokenFromStandardInput() {
        assertEquals(
            "IFS= read -r token && CLASSPATH='/data/app/~~a==/base.apk' exec app_process " +
                "/system/bin com.linkforge.shell.Main --token \"\$token\" --exit-with-stdin >/dev/null 2>&1",
            DirectShell.script("/data/app/~~a==/base.apk"),
        )
    }

    @Test
    fun aPathCannotEndTheQuotes() {
        val script = DirectShell.script("/x';id;'")
        assertTrue(script.contains("CLASSPATH='/x'\\'';id;'\\''' exec"))
        assertFalse(script.contains("'/x';id"))
    }
}
