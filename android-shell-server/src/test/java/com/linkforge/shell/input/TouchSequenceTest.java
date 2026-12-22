package com.linkforge.shell.input;

import static org.junit.Assert.assertEquals;
import static org.junit.Assert.assertTrue;

import org.junit.Test;

import java.util.ArrayList;
import java.util.List;

public class TouchSequenceTest {
    private final TouchSequence touches = new TouchSequence();

    @Test
    public void oneFingerKeepsTheDownTimeOfThePhone() {
        assertEquals(List.of("0x1@100"), steps(TouchSequence.DOWN, 100, 7));
        assertEquals(List.of("2x1@100"), steps(TouchSequence.MOVE, 150, 7));
        assertEquals(List.of("1x1@100"), steps(TouchSequence.UP, 200, 7));
        assertEquals(List.of("0x1@300"), steps(TouchSequence.DOWN, 300, 7));
    }

    @Test
    public void twoFingersGoDownAndUpOneAfterTheOther() {
        assertEquals(List.of("0x1@10", (5 | 1 << 8) + "x2@10"),
                steps(TouchSequence.DOWN, 10, 0, 1));
        assertEquals(List.of("2x2@10"), steps(TouchSequence.MOVE, 20, 0, 1));
        assertEquals(List.of((6 | 1 << 8) + "x2@10", "1x1@10"),
                steps(TouchSequence.UP, 30, 0, 1));
    }

    @Test
    public void threeFingersUseRisingPointerIndexes() {
        assertEquals(List.of("0x1@1", "261x2@1", "517x3@1"),
                steps(TouchSequence.DOWN, 1, 4, 5, 6));
        assertEquals(List.of("518x3@1", "262x2@1", "1x1@1"),
                steps(TouchSequence.UP, 2, 4, 5, 6));
    }

    @Test
    public void aLostReleaseIsCancelledBeforeTheNextPress() {
        steps(TouchSequence.DOWN, 10, 0, 1);
        assertEquals(List.of("3x2@10", "0x1@50"), steps(TouchSequence.DOWN, 50, 0));
    }

    @Test
    public void packetsWithoutAGestureAreIgnored() {
        assertTrue(steps(TouchSequence.MOVE, 1, 0).isEmpty());
        assertTrue(steps(TouchSequence.UP, 2, 0).isEmpty());
        assertTrue(steps(TouchSequence.CANCEL, 3, 0).isEmpty());
        assertTrue(steps(TouchSequence.DOWN, 4).isEmpty());
        assertTrue(steps(9, 5, 0).isEmpty());
    }

    @Test
    public void anUpWithOtherFingersStillEndsTheGesture() {
        steps(TouchSequence.DOWN, 10, 0, 1);
        assertTrue(steps(TouchSequence.MOVE, 11, 0).isEmpty());
        assertEquals(List.of("3x2@10"), steps(TouchSequence.UP, 12, 0));
        assertTrue(steps(TouchSequence.UP, 13, 0, 1).isEmpty());
    }

    /** Every step as `action x fingers @ down time`. */
    private List<String> steps(int action, long now, int... ids) {
        InputPacket.Pointer[] pointers = new InputPacket.Pointer[ids.length];
        for (int index = 0; index < ids.length; index++) {
            pointers[index] = new InputPacket.Pointer(ids[index], 1.0f, 2.0f, 0.0f, 0.0f);
        }
        List<String> result = new ArrayList<>();
        for (TouchSequence.Step step : touches.next(action, pointers, now)) {
            result.add(step.action + "x" + step.pointers.length + "@" + step.downTimeMs);
        }
        return result;
    }
}
