package com.linkforge.shell.input;

import android.hardware.input.InputManager;
import android.os.SystemClock;
import android.view.InputDevice;
import android.view.InputEvent;
import android.view.KeyCharacterMap;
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
    private TouchSequence touches = new TouchSequence();
    private int touchDisplayId = -1;

    public InputInjector(InputManager inputManager) throws NoSuchMethodException {
        this.inputManager = inputManager;
        this.injectInputEvent = InputManager.class.getMethod(
                "injectInputEvent", InputEvent.class, int.class);
    }

    /**
     * Inject one packet into a display with {@code dpi}. Returns false when
     * the platform refused it.
     */
    public boolean inject(InputPacket packet, int displayId, int dpi) {
        switch (packet.kind) {
            case InputPacket.KIND_TOUCH:
                return injectTouch(packet, displayId);
            case InputPacket.KIND_SCROLL:
                return injectScroll(packet, displayId, dpi);
            case InputPacket.KIND_ROTATE:
                Logs.info("rotate request " + packet.action + " for display " + displayId);
                return false;
            default:
                return false;
        }
    }

    /** Inject a key press or release with the modifiers held on the desktop. */
    public boolean injectKey(int keycode, boolean pressed, int metaState, int displayId) {
        KeyEvent event = KeyMap.toKeyEvent(keycode, pressed, metaState, displayId);
        return deliver(event);
    }

    /**
     * Type committed text into one display through key-character events.
     *
     * Characters that the virtual keyboard cannot type, such as emoji, are
     * skipped and the rest still arrives. Pasting them would replace the
     * phone's clipboard, and the shell cannot tell when the app has read it,
     * so the old content could not be put back safely.
     */
    public boolean injectText(String text, int displayId) {
        if (text == null || text.isEmpty()) {
            return false;
        }
        KeyCharacterMap keyboard = KeyCharacterMap.load(KeyCharacterMap.VIRTUAL_KEYBOARD);
        boolean delivered = false;
        int skipped = 0;
        for (char[][] candidates : TextKeys.split(text)) {
            KeyEvent[] events = null;
            for (int index = 0; index < candidates.length && events == null; index++) {
                events = keyboard.getEvents(candidates[index]);
            }
            if (events == null) {
                skipped++;
                continue;
            }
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
                        source.getFlags(),
                        InputDevice.SOURCE_KEYBOARD);
                InputEvents.setDisplayId(event, displayId);
                delivered |= deliver(event);
            }
        }
        if (skipped > 0) {
            // Only the number: the text itself is private.
            Logs.warn(skipped + " typed characters have no key on the virtual keyboard");
        }
        return delivered;
    }

    private boolean injectTouch(InputPacket packet, int displayId) {
        if (displayId != touchDisplayId) {
            // A new display starts without fingers on it.
            touchDisplayId = displayId;
            touches = new TouchSequence();
        }
        long now = SystemClock.uptimeMillis();
        boolean delivered = false;
        for (TouchSequence.Step step : touches.next(packet.action, packet.pointers, now)) {
            delivered |= injectStep(step, now, displayId);
        }
        return delivered;
    }

    private boolean injectStep(TouchSequence.Step step, long now, int displayId) {
        int count = step.pointers.length;
        MotionEvent.PointerProperties[] properties = new MotionEvent.PointerProperties[count];
        MotionEvent.PointerCoords[] coordinates = new MotionEvent.PointerCoords[count];
        for (int index = 0; index < count; index++) {
            InputPacket.Pointer pointer = step.pointers[index];
            properties[index] = properties(pointer.id, MotionEvent.TOOL_TYPE_FINGER);
            MotionEvent.PointerCoords coordinate = new MotionEvent.PointerCoords();
            coordinate.x = pointer.x;
            coordinate.y = pointer.y;
            coordinate.pressure = pointer.a > 0.0f ? pointer.a : 1.0f;
            coordinate.size = pointer.b > 0.0f ? pointer.b : 1.0f;
            coordinates[index] = coordinate;
        }
        return deliverMotion(step.downTimeMs, now, step.action, properties, coordinates,
                InputDevice.SOURCE_TOUCHSCREEN, displayId);
    }

    private boolean injectScroll(InputPacket packet, int displayId, int dpi) {
        if (packet.pointers.length == 0) {
            return false;
        }
        InputPacket.Pointer pointer = packet.pointers[0];
        MotionEvent.PointerCoords coordinate = new MotionEvent.PointerCoords();
        coordinate.x = pointer.x;
        coordinate.y = pointer.y;
        // The packet says how far the content moves. A positive HSCROLL means
        // "scroll to the right", which moves the content to the left.
        coordinate.setAxisValue(MotionEvent.AXIS_HSCROLL, -ScrollUnits.notches(pointer.a, dpi));
        coordinate.setAxisValue(MotionEvent.AXIS_VSCROLL, ScrollUnits.notches(pointer.b, dpi));
        long now = SystemClock.uptimeMillis();
        return deliverMotion(now, now, MotionEvent.ACTION_SCROLL,
                new MotionEvent.PointerProperties[]{
                        properties(0, MotionEvent.TOOL_TYPE_MOUSE)},
                new MotionEvent.PointerCoords[]{coordinate},
                InputDevice.SOURCE_MOUSE, displayId);
    }

    private static MotionEvent.PointerProperties properties(int id, int toolType) {
        MotionEvent.PointerProperties property = new MotionEvent.PointerProperties();
        property.id = id;
        property.toolType = toolType;
        return property;
    }

    private boolean deliverMotion(long downTime, long eventTime, int action,
                                  MotionEvent.PointerProperties[] properties,
                                  MotionEvent.PointerCoords[] coordinates,
                                  int source, int displayId) {
        MotionEvent event = MotionEvent.obtain(
                downTime, eventTime, action, properties.length, properties, coordinates,
                0, 0, 1.0f, 1.0f, 0, 0, source, 0);
        InputEvents.setDisplayId(event, displayId);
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
