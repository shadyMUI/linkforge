package com.linkforge.shell.input;

/** Converts the desktop's scroll distance to Android wheel notches. */
public final class ScrollUnits {
    /** Android views scroll 64 dp for one wheel notch. */
    private static final float NOTCH_DP = 64.0f;
    private static final float BASE_DPI = 160.0f;

    private ScrollUnits() {
    }

    /**
     * Wheel notches that move the content by {@code pixels} on a display with
     * {@code dpi}. The packet carries encoder pixels, which equal the pixels
     * of the virtual display, so the picture follows the wheel or trackpad by
     * the distance the desktop asked for.
     */
    public static float notches(float pixels, int dpi) {
        if (dpi <= 0 || Float.isNaN(pixels) || Float.isInfinite(pixels)) {
            return 0.0f;
        }
        return pixels / (NOTCH_DP * dpi / BASE_DPI);
    }
}
