package com.linkforge.shell.apps;

import static org.junit.Assert.assertFalse;
import static org.junit.Assert.assertTrue;

import org.junit.Test;

public class AppLauncherTest {
    @Test
    public void aRefusedStartIsNotReportedAsLaunched() {
        assertTrue(AppLauncher.isStarted(0));
        assertTrue("brought to the front", AppLauncher.isStarted(2));
        assertFalse("permission denied", AppLauncher.isStarted(-94));
        assertFalse("not found", AppLauncher.isStarted(-92));
        assertFalse("switches cancelled", AppLauncher.isStarted(100));
    }
}
