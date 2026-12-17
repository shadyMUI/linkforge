package com.linkforge.shell.input;

import android.hardware.input.InputManager;
import android.os.SystemClock;
import android.view.InputDevice;
import android.view.InputEvent;
import android.view.KeyEvent;
import android.view.MotionEvent;

import com.linkforge.shell.util.Logs;

import java.lang.reflect.InvocationTargetException;
import java.lang.reflect.Method;

/**
 * Injects touch, scroll and key events into a virtual display.
 *
 * {@code InputManager.injectInputEvent} is not part of the public SDK. The
 * shell process runs as UID 2000, which is exempt from the hidden API policy,
 * so the method is reached by reflection. The caller needs
 * {@code android.permission.INJECT_EVENTS}; the shell UID has it.
 */
public final class InputInjector {
    private static final int MODE_ASYNC = 0;

    private final InputManager inputManager;
    private final Method injectInputEvent;

    public InputInjector(InputManager inputManager) throws NoSuchMethodException {
        this.inputManager = inputManager;
        this.injectInputEvent = InputManager.class.getMethod(
                "injectInputEvent", InputEvent.class, int.class);
    }

    /** Inject one packet. Returns false when the platform refused it. */
    public boolean inject(InputPacket packet, int displayId) {
        switch (packet.kind) {
            case InputPacket.KIND_TOUCH:
                return injectTouch(packet, displayId);
            case InputPacket.KIND_SCROLL:
                return injectScroll(packet, displayId);
            case InputPacket.KIND_ROTATE:
                Logs.info("rotate request " + packet.action + " for display " + displayId);
                return false;
            default:
                return false;
        }
    }

    /** Inject a key press or release. */
    public boolean injectKey(int keycode, boolean pressed, int displayId) {
        KeyEvent event = KeyMap.toKeyEvent(keycode, pressed, displayId);
        return deliver(event);
    }

    /**
     * Type committed text into one display through key-character events.
     * Characters that a virtual keyboard cannot map are skipped.
     */
    public boolean injectText(String text, int displayId) {
        if (text == null || text.isEmpty()) {
            return false;
        }
        KeyEvent[] events = android.view.KeyCharacterMap
                .load(android.view.KeyCharacterMap.VIRTUAL_KEYBOARD)
                .getEvents(text.toCharArray());
        if (events == null) {
            return false;
        }
        boolean delivered = false;
        for (KeyEvent source : events) {
            KeyEvent event = new KeyEvent(
                    source.getDownTime(),
                    source.getEventTime(),
                    source.getAction(),
                    source.getKeyCode(),
                    source.getRepeatCount(),
                    source.getMetaState(),
                    source.getDeviceId(),
                    source.getScanCode(),
                    source.getFlags());
            InputEvents.setDisplayId(event, displayId);
            delivered |= deliver(event);
        }
        return delivered;
    }

    private boolean injectTouch(InputPacket packet, int displayId) {
        int count = packet.pointers.length;
        if (count == 0) {
            return false;
        }
        MotionEvent.PointerProperties[] properties = new MotionEvent.PointerProperties[count];
        MotionEvent.PointerCoords[] coordinates = new MotionEvent.PointerCoords[count];
        for (int index = 0; index < count; index++) {
            InputPacket.Pointer pointer = packet.pointers[index];
            MotionEvent.PointerProperties property = new MotionEvent.PointerProperties();
            property.id = pointer.id;
            property.toolType = MotionEvent.TOOL_TYPE_FINGER;
            properties[index] = property;
            MotionEvent.PointerCoords coordinate = new MotionEvent.PointerCoords();
            coordinate.x = pointer.x;
            coordinate.y = pointer.y;
            coordinate.pressure = pointer.a > 0.0f ? pointer.a : 1.0f;
            coordinate.size = pointer.b > 0.0f ? pointer.b : 1.0f;
            coordinates[index] = coordinate;
        }
        long downTime = packet.downTimeMs == 0 ? SystemClock.uptimeMillis() : packet.downTimeMs;
        long eventTime = packet.eventTimeMs == 0 ? downTime : packet.eventTimeMs;
        MotionEvent event = MotionEvent.obtain(
                downTime, eventTime, packet.action, count, properties, coordinates,
                0, 0, 1.0f, 1.0f, 0, 0, InputDevice.SOURCE_TOUCHSCREEN, 0);
        InputEvents.setDisplayId(event, displayId);
        boolean delivered = deliver(event);
        event.recycle();
        return delivered;
    }

    private boolean injectScroll(InputPacket packet, int displayId) {
        if (packet.pointers.length == 0) {
            return false;
        }
        InputPacket.Pointer pointer = packet.pointers[0];
        long now = SystemClock.uptimeMillis();
        MotionEvent event = MotionEvent.obtain(
                now, now, MotionEvent.ACTION_SCROLL, pointer.x, pointer.y, 0);
        InputEvents.setDisplayId(event, displayId);
        InputEvents.setAxisValue(event, MotionEvent.AXIS_HSCROLL, pointer.a);
        InputEvents.setAxisValue(event, MotionEvent.AXIS_VSCROLL, pointer.b);
        boolean delivered = deliver(event);
        event.recycle();
        return delivered;
    }

    private boolean deliver(InputEvent event) {
        try {
            Object result = injectInputEvent.invoke(inputManager, event, MODE_ASYNC);
            return Boolean.TRUE.equals(result);
        } catch (IllegalAccessException | InvocationTargetException error) {
            Logs.warn("input injection failed: " + error.getMessage());
            return false;
        }
    }
}
