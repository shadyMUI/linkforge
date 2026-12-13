package com.linkforge.shell.input;

import android.os.SystemClock;
import android.view.KeyEvent;

/** Builds Android key events for the mirrored display. */
public final class KeyMap {
    private KeyMap() {
    }

    /** Build a press or release on {@code displayId}. */
    public static KeyEvent toKeyEvent(int keycode, boolean pressed, int displayId) {
        long now = SystemClock.uptimeMillis();
        int action = pressed ? KeyEvent.ACTION_DOWN : KeyEvent.ACTION_UP;
        KeyEvent event = new KeyEvent(now, now, action, keycode, 0);
        InputEvents.setDisplayId(event, displayId);
        return event;
    }
}
