package com.linkforge.shell;

import android.view.KeyEvent;

import com.linkforge.shell.input.InputInjector;
import com.linkforge.shell.util.Logs;

/**
 * Global screen power state for Pro displays.
 *
 * The desktop's screen-off button asks the shell to put the real display to
 * sleep with KEYCODE_SLEEP and to wake it with KEYCODE_WAKEUP. The state is
 * shared by every display session in this process: when the last display
 * closes while the screen is off, the shell wakes it again so the phone is
 * never left dark after the desktop windows are gone.
 */
final class ScreenPower {
    private static final int DEFAULT_DISPLAY = 0;
    private static final Object LOCK = new Object();
    private static int activeDisplays = 0;
    private static boolean off = false;

    private ScreenPower() {
    }

    /** One more display session is running. */
    static void acquire() {
        synchronized (LOCK) {
            activeDisplays++;
        }
    }

    /** One display session closed; wake the screen if it was the last one. */
    static void release(InputInjector injector) {
        boolean wake = false;
        synchronized (LOCK) {
            if (activeDisplays > 0) {
                activeDisplays--;
            }
            if (activeDisplays == 0 && off) {
                off = false;
                wake = true;
            }
        }
        if (wake) {
            Logs.info("last display closed; waking the screen");
            inject(injector, KeyEvent.KEYCODE_WAKEUP);
        }
    }

    /** Turn the screen off or on. Returns an empty string on success. */
    static String set(InputInjector injector, boolean wantOff) {
        boolean changed = false;
        synchronized (LOCK) {
            if (off != wantOff) {
                off = wantOff;
                changed = true;
            }
        }
        if (!changed) {
            return "";
        }
        boolean sent = inject(injector, wantOff ? KeyEvent.KEYCODE_SLEEP : KeyEvent.KEYCODE_WAKEUP);
        if (!sent) {
            synchronized (LOCK) {
                off = !wantOff;
            }
            return "the phone refused to change the screen";
        }
        Logs.info(wantOff ? "screen off requested" : "screen wake requested");
        return "";
    }

    private static boolean inject(InputInjector injector, int keycode) {
        if (injector == null) {
            return false;
        }
        boolean down = injector.injectKey(keycode, true, 0, DEFAULT_DISPLAY);
        boolean up = injector.injectKey(keycode, false, 0, DEFAULT_DISPLAY);
        return down || up;
    }
}
