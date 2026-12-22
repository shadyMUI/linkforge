package com.linkforge.shell;

import java.io.ByteArrayOutputStream;
import java.nio.charset.StandardCharsets;

/**
 * Hand-written protobuf subset for the shell socket (ARCHITECTURE §6.8).
 *
 * Only the field numbers and wire types that the shell protocol uses are
 * implemented. Unknown fields are skipped safely so the companion can add
 * fields without breaking this server.
 */
public final class Proto {
    public static final int WIRE_VARINT = 0;
    public static final int WIRE_FIXED64 = 1;
    public static final int WIRE_LENGTH = 2;
    public static final int WIRE_FIXED32 = 5;

    private Proto() {
    }

    /** Protobuf writer. */
    public static final class Writer {
        private final ByteArrayOutputStream out = new ByteArrayOutputStream();

        public Writer varint(int field, long value) {
            tag(field, WIRE_VARINT);
            writeVarint(value);
            return this;
        }

        public Writer fixed32(int field, int value) {
            tag(field, WIRE_FIXED32);
            out.write(value & 0xFF);
            out.write((value >>> 8) & 0xFF);
            out.write((value >>> 16) & 0xFF);
            out.write((value >>> 24) & 0xFF);
            return this;
        }

        public Writer string(int field, String value) {
            if (value == null) {
                value = "";
            }
            return bytes(field, value.getBytes(StandardCharsets.UTF_8));
        }

        public Writer bytes(int field, byte[] value) {
            tag(field, WIRE_LENGTH);
            writeVarint(value.length);
            out.write(value, 0, value.length);
            return this;
        }

        public Writer message(int field, Writer message) {
            return bytes(field, message.toByteArray());
        }

        public Writer packed(int field, int[] values) {
            Writer packed = new Writer();
            for (int value : values) {
                packed.writeVarint(value);
            }
            return bytes(field, packed.toByteArray());
        }

        public byte[] toByteArray() {
            return out.toByteArray();
        }

        private void tag(int field, int wire) {
            writeVarint(((long) field << 3) | wire);
        }

        private void writeVarint(long value) {
            long remaining = value;
            while ((remaining & ~0x7FL) != 0L) {
                out.write((int) ((remaining & 0x7F) | 0x80));
                remaining >>>= 7;
            }
            out.write((int) remaining);
        }
    }

    /** Protobuf reader over one message body. */
    public static final class Reader {
        private final byte[] data;
        private int offset;

        public Reader(byte[] data) {
            this.data = data;
        }

        public boolean hasMore() {
            return offset < data.length;
        }

        /** Read the next tag, or 0 at the end. */
        public int nextTag() {
            if (!hasMore()) {
                return 0;
            }
            long tag = readVarint();
            lastField = (int) (tag >>> 3);
            lastWire = (int) (tag & 0x07);
            return lastField;
        }

        private int lastField;
        private int lastWire;

        public int field() {
            return lastField;
        }

        public int wire() {
            return lastWire;
        }

        public long readVarint() {
            long value = 0;
            int shift = 0;
            while (offset < data.length && shift < 64) {
                int b = data[offset++] & 0xFF;
                value |= (long) (b & 0x7F) << shift;
                if ((b & 0x80) == 0) {
                    return value;
                }
                shift += 7;
            }
            return value;
        }

        public int readFixed32() {
            if (offset + 4 > data.length) {
                offset = data.length;
                return 0;
            }
            int value = (data[offset] & 0xFF)
                    | ((data[offset + 1] & 0xFF) << 8)
                    | ((data[offset + 2] & 0xFF) << 16)
                    | ((data[offset + 3] & 0xFF) << 24);
            offset += 4;
            return value;
        }

        public byte[] readBytes() {
            int length = (int) readVarint();
            if (length < 0 || length > data.length - offset) {
                offset = data.length;
                return new byte[0];
            }
            byte[] value = new byte[length];
            System.arraycopy(data, offset, value, 0, length);
            offset += length;
            return value;
        }

        public String readString() {
            return new String(readBytes(), StandardCharsets.UTF_8);
        }

        /** Skip a field this build does not use. */
        public void skip() {
            switch (lastWire) {
                case WIRE_VARINT:
                    readVarint();
                    break;
                case WIRE_FIXED64:
                    offset = Math.min(data.length, offset + 8);
                    break;
                case WIRE_FIXED32:
                    offset = Math.min(data.length, offset + 4);
                    break;
                case WIRE_LENGTH:
                    int length = (int) readVarint();
                    if (length < 0 || length > data.length - offset) {
                        offset = data.length;
                    } else {
                        offset += length;
                    }
                    break;
                default:
                    offset = data.length;
                    break;
            }
        }
    }

    /** Field numbers of the frozen shell subset. */
    public static final class Fields {
        public static final int HELLO = 1;
        public static final int HELLO_ACK = 2;
        public static final int CREATE_DISPLAY = 3;
        public static final int CREATE_DISPLAY_RESPONSE = 4;
        public static final int SET_BITRATE = 5;
        public static final int DESTROY_DISPLAY = 6;
        public static final int CLIPBOARD = 7;
        public static final int PING = 8;
        public static final int PONG = 9;
        public static final int ERROR = 10;
        public static final int VIDEO_STATS = 11;
        public static final int KEY_INPUT = 12;
        public static final int TEXT_INPUT = 13;
        public static final int SCREEN_POWER = 14;

        private Fields() {
        }
    }

    /** Capability bits announced in {@code ShellHelloAck}. */
    public static final int[] PRO_CAPABILITIES = {
            65536,      // CAPABILITY_MIRROR_PRO
            131072,     // CAPABILITY_SINGLE_APP_STREAM
            262144,     // CAPABILITY_INJECT_EVENTS
            2097152,    // CAPABILITY_SHELL_ENCODER_TUNING
    };
}
