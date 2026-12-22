package com.linkforge.shell.clipboard;

import android.content.ClipData;
import android.content.ClipboardManager;
import android.content.Context;

import com.linkforge.shell.util.Logs;

/** Writes the phone clipboard with the shell UID. */
public final class ClipboardBridge {
    private final ClipboardManager manager;

    public ClipboardBridge(Context context) {
        this.manager = (ClipboardManager) context.getSystemService(Context.CLIPBOARD_SERVICE);
    }

    /** Write a PC clipboard text onto the phone. */
    public boolean writeText(String text, boolean sensitive) {
        try {
            if (sensitive) {
                Logs.info("writing a sensitive clipboard value");
            }
            ClipData clip = ClipData.newPlainText("LinkForge", text);
            manager.setPrimaryClip(clip);
            return true;
        } catch (SecurityException error) {
            Logs.warn("clipboard write: " + error.getMessage());
            return false;
        }
    }
}
