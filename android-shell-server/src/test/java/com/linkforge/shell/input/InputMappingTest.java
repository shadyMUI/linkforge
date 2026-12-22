package com.linkforge.shell.input;

import static org.junit.Assert.assertArrayEquals;
import static org.junit.Assert.assertEquals;

import org.junit.Test;

import java.util.List;

public class InputMappingTest {
    @Test
    public void modifiersGetTheirLeftSide() {
        assertEquals(0, MetaState.withSides(0));
        assertEquals(0x3000, MetaState.withSides(0x1000));
        assertEquals(0x41, MetaState.withSides(0x1));
        assertEquals(0x12, MetaState.withSides(0x2));
        assertEquals(0x30000, MetaState.withSides(0x10000));
        assertEquals(0x3041, MetaState.withSides(0x1001));
    }

    @Test
    public void aGivenSideAndOtherBitsStay() {
        assertEquals(0x5000, MetaState.withSides(0x5000));
        assertEquals(0x100000, MetaState.withSides(0x100000));
    }

    @Test
    public void scrollPixelsBecomeNotches() {
        // 64 dp are 168 pixels at 420 dpi.
        assertEquals(1.0f, ScrollUnits.notches(168.0f, 420), 0.0001f);
        assertEquals(-0.5f, ScrollUnits.notches(-32.0f, 160), 0.0001f);
        assertEquals(0.0f, ScrollUnits.notches(0.0f, 420), 0.0f);
    }

    @Test
    public void badScrollValuesDoNotScroll() {
        assertEquals(0.0f, ScrollUnits.notches(100.0f, 0), 0.0f);
        assertEquals(0.0f, ScrollUnits.notches(Float.NaN, 420), 0.0f);
        assertEquals(0.0f, ScrollUnits.notches(Float.POSITIVE_INFINITY, 420), 0.0f);
    }

    @Test
    public void everyCharacterIsLookedUpAlone() {
        List<char[][]> parts = TextKeys.split("a\u00e8\uD83D\uDE00b");
        assertEquals(4, parts.size());
        assertArrayEquals(new char[][]{{'a'}}, parts.get(0));
        assertArrayEquals(new char[][]{{'\u00e8'}, {'\u0300', 'e'}}, parts.get(1));
        assertArrayEquals(new char[][]{{'\uD83D', '\uDE00'}}, parts.get(2));
        assertArrayEquals(new char[][]{{'b'}}, parts.get(3));
    }

    @Test
    public void lettersWithoutADeadKeyHaveOnePart() {
        // A cedilla and a letter with two accents.
        assertEquals(1, TextKeys.split("\u00e7").get(0).length);
        assertEquals(1, TextKeys.split("\u1ec7").get(0).length);
    }
}
