package com.linkforge.shell;

import android.hardware.display.DisplayManager;

/** Size, density and flags for one virtual display. */
public final class VirtualDisplaySpec {
    public final String name;
    public final int width;
    public final int height;
    public final int dpi;
    public final int flags;

    public VirtualDisplaySpec(String name, int width, int height, int dpi, boolean singleApp) {
        this.name = name;
        this.width = Math.max(2, width);
        this.height = Math.max(2, height);
        this.dpi = dpi <= 0 ? 420 : dpi;
        int value = DisplayManager.VIRTUAL_DISPLAY_FLAG_PUBLIC
                | DisplayManager.VIRTUAL_DISPLAY_FLAG_PRESENTATION;
        if (singleApp) {
            value |= DisplayManager.VIRTUAL_DISPLAY_FLAG_OWN_CONTENT_ONLY
                    | ownDisplayGroupFlag();
        } else {
            // AUTO_MIRROR and OWN_CONTENT_ONLY are mutually exclusive.
            value |= DisplayManager.VIRTUAL_DISPLAY_FLAG_AUTO_MIRROR;
        }
        this.flags = value;
    }

    /**
     * {@code VIRTUAL_DISPLAY_FLAG_OWN_DISPLAY_GROUP} is hidden in the SDK.
     * Read it from the platform so the value cannot drift; zero means the
     * flag is unavailable and the display joins the default group.
     */
    private static int ownDisplayGroupFlag() {
        try {
            return DisplayManager.class
                    .getField("VIRTUAL_DISPLAY_FLAG_OWN_DISPLAY_GROUP")
                    .getInt(null);
        } catch (ReflectiveOperationException | RuntimeException error) {
            return 0;
        }
    }
}
