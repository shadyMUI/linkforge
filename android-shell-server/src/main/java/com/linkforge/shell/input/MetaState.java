package com.linkforge.shell.input;

/**
 * Modifier bits of a key event.
 *
 * The desktop sends only the general bits, for example Ctrl. Android expects
 * a left or right bit next to each of them, so the left side is added. The
 * values equal the {@code KeyEvent.META_*} constants; they are repeated here
 * so the class has no Android types and can be tested on the JVM.
 */
public final class MetaState {
    static final int SHIFT_ON = 0x1;
    static final int ALT_ON = 0x2;
    static final int ALT_LEFT_ON = 0x10;
    static final int ALT_RIGHT_ON = 0x20;
    static final int SHIFT_LEFT_ON = 0x40;
    static final int SHIFT_RIGHT_ON = 0x80;
    static final int CTRL_ON = 0x1000;
    static final int CTRL_LEFT_ON = 0x2000;
    static final int CTRL_RIGHT_ON = 0x4000;
    static final int META_ON = 0x10000;
    static final int META_LEFT_ON = 0x20000;
    static final int META_RIGHT_ON = 0x40000;

    private MetaState() {
    }

    /** Add the left-side bit of every modifier that has no side yet. */
    public static int withSides(int metaState) {
        int state = withSide(metaState, SHIFT_ON, SHIFT_LEFT_ON, SHIFT_RIGHT_ON);
        state = withSide(state, ALT_ON, ALT_LEFT_ON, ALT_RIGHT_ON);
        state = withSide(state, CTRL_ON, CTRL_LEFT_ON, CTRL_RIGHT_ON);
        return withSide(state, META_ON, META_LEFT_ON, META_RIGHT_ON);
    }

    private static int withSide(int state, int on, int left, int right) {
        boolean pressed = (state & on) != 0;
        boolean sided = (state & (left | right)) != 0;
        return pressed && !sided ? state | left : state;
    }
}
