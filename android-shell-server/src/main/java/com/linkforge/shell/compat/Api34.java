package com.linkforge.shell.compat;

import android.hardware.display.DisplayManager;
import android.hardware.display.VirtualDisplay;
import android.view.Surface;

import com.linkforge.shell.VirtualDisplaySpec;

/**
 * Virtual display creation on Android 14 and later.
 *
 * The {@link android.hardware.display.VirtualDisplayConfig} overload that
 * accepts a {@code Surface} is not public. The long-standing six-argument
 * method is deprecated but still present, and it accepts the surface
 * directly, so both paths use it.
 */
public final class Api34 {
    private Api34() {
    }

    @SuppressWarnings("deprecation")
    public static VirtualDisplay create(DisplayManager manager, VirtualDisplaySpec spec,
                                        Surface surface) {
        return manager.createVirtualDisplay(
                spec.name, spec.width, spec.height, spec.dpi, surface, spec.flags);
    }
}
