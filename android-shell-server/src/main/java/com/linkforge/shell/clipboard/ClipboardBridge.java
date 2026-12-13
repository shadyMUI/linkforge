package com.linkforge.shell.clipboard;

import android.content.ClipData;
import android.content.ClipboardManager;
import android.content.Context;

import com.linkforge.shell.Proto;
import com.linkforge.shell.util.Logs;

/** Silent clipboard access for the shell UID. */
public final class ClipboardBridge {
    /** `ClipboardKind` values from the proto. */
    public static final int KIND_TEXT = 1;

    private final Context context;
    private final ClipboardManager manager;

    /**
     * Set once Android refuses the read. The shell UID cannot poll the
     * clipboard on every build; retrying only fills the log and burns CPU.
     * The phone app can still send the text while it is in the foreground.
     */
    private volatile boolean unavailable = false;

    public ClipboardBridge(Context context) {
        this.context = context;
        this.manager = (ClipboardManager) context.getSystemService(Context.CLIPBOARD_SERVICE);
    }

    /** True when Android denied clipboard reads to this process for good. */
    public boolean isUnavailable() {
        return unavailable;
    }

    /** Current clipboard text as a `ClipboardEvent` body, or null when empty. */
    public byte[] readEvent() {
        if (unavailable) {
            return null;
        }
        try {
            ClipData clip = manager.getPrimaryClip();
            if (clip == null || clip.getItemCount() == 0) {
                return null;
            }
            CharSequence text = clip.getItemAt(0).coerceToText(context);
            if (text == null || text.length() == 0) {
                return null;
            }
            Proto.Writer event = new Proto.Writer();
            event.varint(1, KIND_TEXT);
            event.string(2, text.toString());
            event.string(3, "text/plain");
            event.varint(4, 0);
            event.varint(5, System.currentTimeMillis());
            return event.toByteArray();
        } catch (SecurityException error) {
            unavailable = true;
            Logs.warn("clipboard read is not allowed for this uid; polling stops: "
                    + error.getMessage());
            return null;
        }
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
