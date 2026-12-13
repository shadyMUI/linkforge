package com.linkforge.shell.compat;

import android.hardware.display.DisplayManager;
import android.hardware.display.VirtualDisplay;
import android.view.Surface;

import com.linkforge.shell.VirtualDisplaySpec;

/** Virtual display creation on Android 11 through 13. */
public final class Api30 {
    private Api30() {
    }

    @SuppressWarnings("deprecation")
    public static VirtualDisplay create(DisplayManager manager, VirtualDisplaySpec spec,
                                        Surface surface) {
        return manager.createVirtualDisplay(
                spec.name, spec.width, spec.height, spec.dpi, surface, spec.flags);
    }
}
