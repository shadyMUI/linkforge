package com.linkforge.shell.input;

import android.view.InputEvent;

import com.linkforge.shell.util.Logs;

import java.lang.reflect.Method;

/**
 * Reaches a platform method that the public SDK does not expose.
 *
 * {@code InputEvent.setDisplayId} is public at runtime but marked
 * {@code @hide} in the SDK stubs. The shell process runs as UID 2000, which
 * the platform does not restrict, so the method is reached by reflection.
 * When it is missing, injection still runs and the event goes to the default
 * display.
 */
final class InputEvents {
    private InputEvents() {
    }

    private static final Method SET_DISPLAY_ID = findDisplayId();

    /** Route an event to {@code displayId}. */
    static void setDisplayId(InputEvent event, int displayId) {
        invoke(SET_DISPLAY_ID, event, displayId);
    }

    private static Method findDisplayId() {
        try {
            Method method = InputEvent.class.getMethod("setDisplayId", int.class);
            method.setAccessible(true);
            return method;
        } catch (ReflectiveOperationException | RuntimeException error) {
            Logs.warn("setDisplayId is not available: " + error.getMessage());
            return null;
        }
    }

    private static void invoke(Method method, Object target, Object... arguments) {
        if (method == null) {
            return;
        }
        try {
            method.invoke(target, arguments);
        } catch (ReflectiveOperationException | RuntimeException error) {
            Logs.warn("input event update failed: " + error.getMessage());
        }
    }
}
