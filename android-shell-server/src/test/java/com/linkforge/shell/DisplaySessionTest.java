package com.linkforge.shell;

import static org.junit.Assert.assertEquals;

import org.junit.Test;

public class DisplaySessionTest {
    @Test
    public void keysGoToTheFocusedDisplay() {
        assertEquals(0, DisplaySession.keyDisplayId("", 103));
        assertEquals(103, DisplaySession.keyDisplayId("com.example.app", 103));
    }
}
