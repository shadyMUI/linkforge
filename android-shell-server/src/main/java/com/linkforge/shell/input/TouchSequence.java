package com.linkforge.shell.input;

import java.util.ArrayList;
import java.util.Collections;
import java.util.List;

/**
 * Turns touch packets of one display into a valid Android touch sequence.
 *
 * A packet describes the whole finger set: the desktop sends one DOWN and one
 * UP even for two fingers. Android wants DOWN for the first finger,
 * POINTER_DOWN for every further one, and the reverse at the end. The packet
 * times belong to the desktop's clock, so only {@code now} (the phone's
 * uptime) is used and the start of the gesture is kept here.
 *
 * Packets can be lost. A new DOWN first cancels a gesture that never ended,
 * and packets without a gesture are ignored.
 */
public final class TouchSequence {
    // The values of the MotionEvent.ACTION_* constants.
    static final int DOWN = 0;
    static final int UP = 1;
    static final int MOVE = 2;
    static final int CANCEL = 3;
    static final int POINTER_DOWN = 5;
    static final int POINTER_UP = 6;
    static final int POINTER_INDEX_SHIFT = 8;

    /** One MotionEvent to inject. */
    public static final class Step {
        public final int action;
        public final long downTimeMs;
        public final InputPacket.Pointer[] pointers;

        Step(int action, long downTimeMs, InputPacket.Pointer[] pointers) {
            this.action = action;
            this.downTimeMs = downTimeMs;
            this.pointers = pointers;
        }
    }

    /** Fingers that are down now, or null between two gestures. */
    private InputPacket.Pointer[] active;
    private long downTimeMs;

    /** Events for one packet, in order. */
    public List<Step> next(int action, InputPacket.Pointer[] pointers, long now) {
        if (pointers.length == 0) {
            return Collections.emptyList();
        }
        switch (action) {
            case DOWN:
                return down(pointers, now);
            case MOVE:
                if (!sameFingers(pointers)) {
                    return Collections.emptyList();
                }
                active = pointers;
                return Collections.singletonList(new Step(MOVE, downTimeMs, pointers));
            case UP:
                return up(pointers);
            case CANCEL:
                return cancel();
            default:
                return Collections.emptyList();
        }
    }

    private List<Step> down(InputPacket.Pointer[] pointers, long now) {
        List<Step> steps = new ArrayList<>(cancel());
        downTimeMs = now;
        active = pointers;
        for (int index = 0; index < pointers.length; index++) {
            int action = index == 0 ? DOWN : POINTER_DOWN | (index << POINTER_INDEX_SHIFT);
            steps.add(new Step(action, downTimeMs, first(pointers, index + 1)));
        }
        return steps;
    }

    private List<Step> up(InputPacket.Pointer[] pointers) {
        if (!sameFingers(pointers)) {
            // Another finger set: end the gesture instead of leaving it open.
            return cancel();
        }
        List<Step> steps = new ArrayList<>();
        for (int index = pointers.length - 1; index >= 0; index--) {
            int action = index == 0 ? UP : POINTER_UP | (index << POINTER_INDEX_SHIFT);
            steps.add(new Step(action, downTimeMs, first(pointers, index + 1)));
        }
        active = null;
        return steps;
    }

    private List<Step> cancel() {
        if (active == null) {
            return Collections.emptyList();
        }
        Step step = new Step(CANCEL, downTimeMs, active);
        active = null;
        return Collections.singletonList(step);
    }

    private boolean sameFingers(InputPacket.Pointer[] pointers) {
        if (active == null || active.length != pointers.length) {
            return false;
        }
        for (int index = 0; index < pointers.length; index++) {
            if (active[index].id != pointers[index].id) {
                return false;
            }
        }
        return true;
    }

    private static InputPacket.Pointer[] first(InputPacket.Pointer[] pointers, int count) {
        InputPacket.Pointer[] result = new InputPacket.Pointer[count];
        System.arraycopy(pointers, 0, result, 0, count);
        return result;
    }
}
