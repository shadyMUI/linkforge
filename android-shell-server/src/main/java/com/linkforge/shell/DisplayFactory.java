package com.linkforge.shell;

import android.hardware.display.DisplayManager;
import android.hardware.display.VirtualDisplay;
import android.os.Build;
import android.view.Surface;

import com.linkforge.shell.compat.Api30;
import com.linkforge.shell.compat.Api34;
import com.linkforge.shell.util.Logs;

/** Version-aware virtual display creation. */
public final class DisplayFactory {
    private DisplayFactory() {
    }

    public static VirtualDisplay create(DisplayManager manager, VirtualDisplaySpec spec,
                                        Surface surface) {
        if (Build.VERSION.SDK_INT >= 34) {
            return Api34.create(manager, spec, surface);
        }
        if (Build.VERSION.SDK_INT >= 30) {
            return Api30.create(manager, spec, surface);
        }
        Logs.warn("virtual displays need Android 11 or later");
        return null;
    }
}
