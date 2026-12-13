package com.linkforge.shell.input;

import java.nio.ByteBuffer;
import java.nio.ByteOrder;

/** One `INPUT_PACKET` payload (ARCHITECTURE §7.4, without the 17-byte header). */
public final class InputPacket {
    public static final int KIND_TOUCH = 1;
    public static final int KIND_SCROLL = 2;
    public static final int KIND_ROTATE = 3;

    public final int seq;
    public final int sessionTag;
    public final int kind;
    public final int action;
    public final int flags;
    public final int downTimeMs;
    public final int eventTimeMs;
    public final Pointer[] pointers;

    public InputPacket(int seq, int sessionTag, int kind, int action, int flags,
                       int downTimeMs, int eventTimeMs, Pointer[] pointers) {
        this.seq = seq;
        this.sessionTag = sessionTag;
        this.kind = kind;
        this.action = action;
        this.flags = flags;
        this.downTimeMs = downTimeMs;
        this.eventTimeMs = eventTimeMs;
        this.pointers = pointers;
    }

    /** One pointer record. */
    public static final class Pointer {
        public final int id;
        public final float x;
        public final float y;
        public final float a;
        public final float b;

        Pointer(int id, float x, float y, float a, float b) {
            this.id = id;
            this.x = x;
            this.y = y;
            this.a = a;
            this.b = b;
        }
    }

    /** Decode a packet body. Returns {@code null} when the body is malformed. */
    public static InputPacket parse(byte[] body) {
        if (body.length < 16) {
            return null;
        }
        ByteBuffer buffer = ByteBuffer.wrap(body).order(ByteOrder.LITTLE_ENDIAN);
        int seq = buffer.getShort() & 0xFFFF;
        int sessionTag = buffer.getShort() & 0xFFFF;
        int kind = buffer.get() & 0xFF;
        int action = buffer.get() & 0xFF;
        int count = buffer.get() & 0xFF;
        int flags = buffer.get() & 0xFF;
        int downTime = buffer.getInt();
        int eventTime = buffer.getInt();
        if (count > 10 || body.length != 16 + count * 20) {
            return null;
        }
        Pointer[] pointers = new Pointer[count];
        for (int index = 0; index < count; index++) {
            pointers[index] = new Pointer(
                    buffer.getInt(),
                    buffer.getFloat(),
                    buffer.getFloat(),
                    buffer.getFloat(),
                    buffer.getFloat());
        }
        return new InputPacket(seq, sessionTag, kind, action, flags, downTime, eventTime, pointers);
    }
}
