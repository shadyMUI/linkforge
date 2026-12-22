package com.linkforge.shell.input;

import java.text.Normalizer;
import java.util.ArrayList;
import java.util.List;

/**
 * Splits text into characters that are typed one by one.
 *
 * {@code KeyCharacterMap.getEvents} refuses a whole array when one character
 * has no key, so every character is looked up alone. An accented letter such
 * as `è` has no key of its own, but the virtual keyboard has dead keys: the
 * accent followed by the letter types it.
 */
public final class TextKeys {
    private TextKeys() {
    }

    /**
     * One entry per character of {@code text}. Each entry holds the character
     * arrays to try, best first.
     */
    public static List<char[][]> split(String text) {
        List<char[][]> result = new ArrayList<>();
        int index = 0;
        while (index < text.length()) {
            int codePoint = text.codePointAt(index);
            char[] direct = Character.toChars(codePoint);
            char[] dead = deadKeySequence(direct);
            result.add(dead == null ? new char[][]{direct} : new char[][]{direct, dead});
            index += direct.length;
        }
        return result;
    }

    /** The accent and then the base letter, or null when there is no such pair. */
    private static char[] deadKeySequence(char[] character) {
        String parts = Normalizer.normalize(new String(character), Normalizer.Form.NFD);
        if (character.length != 1 || parts.length() != 2 || !isDeadKey(parts.charAt(1))) {
            return null;
        }
        return new char[]{parts.charAt(1), parts.charAt(0)};
    }

    /** Grave, acute, circumflex, tilde and diaeresis have a dead key. */
    private static boolean isDeadKey(char mark) {
        return mark == '\u0300' || mark == '\u0301' || mark == '\u0302'
                || mark == '\u0303' || mark == '\u0308';
    }
}
