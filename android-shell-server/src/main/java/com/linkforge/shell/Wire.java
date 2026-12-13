package com.linkforge.shell;

import java.io.Closeable;
import java.io.DataInputStream;
import java.io.DataOutputStream;
import java.io.EOFException;
import java.io.IOException;

/**
 * Shell socket framing (ARCHITECTURE §7.5).
 *
 * <pre>
 * u32 LE body_len | u8 frame_type | body[body_len - 1]
 * </pre>
 *
 * All data-plane numbers inside the body are little-endian.
 */
public final class Wire implements Closeable {
    public static final int SHELL_MESSAGE = 0x01;
    public static final int VIDEO_CONFIG = 0x02;
    public static final int VIDEO_NAL = 0x03;
    public static final int INPUT_PACKET = 0x04;
    public static final int STATS = 0x05;
    public static final int CLIPBOARD = 0x06;
    public static final int KEEPALIVE = 0x7F;

    /** Hard limit from ARCHITECTURE §11.2. */
    public static final int MAX_BODY = 4 * 1024 * 1024;

    private final DataInputStream in;
    private final DataOutputStream out;
    private final Object writeLock = new Object();

    public Wire(DataInputStream in, DataOutputStream out) {
        this.in = in;
        this.out = out;
    }

    /** One received frame. */
    public static final class Frame {
        public final int type;
        public final byte[] body;

        Frame(int type, byte[] body) {
            this.type = type;
            this.body = body;
        }
    }

    /** Read one frame. The length must be 1..4 MiB. */
    public Frame read() throws IOException {
        int length = readIntLe();
        if (length < 1 || length > MAX_BODY) {
            throw new IOException("invalid shell frame length " + length);
        }
        int type = in.readUnsignedByte();
        byte[] body = new byte[length - 1];
        in.readFully(body);
        return new Frame(type, body);
    }

    /** Write one frame. Writes are serialized because three threads produce. */
    public void write(int type, byte[] body) throws IOException {
        int length = body.length + 1;
        if (length > MAX_BODY) {
            throw new IOException("shell frame is too large: " + length);
        }
        synchronized (writeLock) {
            writeIntLe(length);
            out.writeByte(type);
            out.write(body, 0, body.length);
            out.flush();
        }
    }

    public void writeShellMessage(byte[] message) throws IOException {
        write(SHELL_MESSAGE, message);
    }

    public void writeVideoConfig(int codec, int profileIdc, int width, int height,
                                 int fps, int rotation, int bitrateKbps, byte[] csd)
            throws IOException {
        int size = 16 + csd.length;
        byte[] body = new byte[size];
        body[0] = (byte) codec;
        body[1] = (byte) profileIdc;
        putShortLe(body, 2, width);
        putShortLe(body, 4, height);
        body[6] = (byte) fps;
        body[7] = (byte) rotation;
        putIntLe(body, 8, bitrateKbps);
        putIntLe(body, 12, csd.length);
        System.arraycopy(csd, 0, body, 16, csd.length);
        write(VIDEO_CONFIG, body);
    }

    public void writeVideoNal(long ptsUs, int flags, byte[] nal) throws IOException {
        byte[] body = new byte[16 + nal.length];
        putLongLe(body, 0, ptsUs);
        putIntLe(body, 8, flags);
        putIntLe(body, 12, nal.length);
        System.arraycopy(nal, 0, body, 16, nal.length);
        write(VIDEO_NAL, body);
    }

    public void writeStats(int fps, int bitrateKbps, int dropped, int encodeMs)
            throws IOException {
        byte[] body = new byte[16];
        putIntLe(body, 0, fps);
        putIntLe(body, 4, bitrateKbps);
        putIntLe(body, 8, dropped);
        putIntLe(body, 12, encodeMs);
        write(STATS, body);
    }

    public void writeKeepalive() throws IOException {
        write(KEEPALIVE, new byte[0]);
    }

    public void writeClipboard(byte[] clipboardEvent) throws IOException {
        write(CLIPBOARD, clipboardEvent);
    }

    @Override
    public void close() throws IOException {
        synchronized (writeLock) {
            in.close();
            out.close();
        }
    }

    private int readIntLe() throws IOException {
        int b0 = in.read();
        int b1 = in.read();
        int b2 = in.read();
        int b3 = in.read();
        if ((b0 | b1 | b2 | b3) < 0) {
            throw new EOFException("shell socket closed");
        }
        return b0 | (b1 << 8) | (b2 << 16) | (b3 << 24);
    }

    private void writeIntLe(int value) throws IOException {
        out.write(value & 0xFF);
        out.write((value >>> 8) & 0xFF);
        out.write((value >>> 16) & 0xFF);
        out.write((value >>> 24) & 0xFF);
    }

    private static void putShortLe(byte[] target, int offset, int value) {
        target[offset] = (byte) value;
        target[offset + 1] = (byte) (value >>> 8);
    }

    private static void putIntLe(byte[] target, int offset, int value) {
        target[offset] = (byte) value;
        target[offset + 1] = (byte) (value >>> 8);
        target[offset + 2] = (byte) (value >>> 16);
        target[offset + 3] = (byte) (value >>> 24);
    }

    private static void putLongLe(byte[] target, int offset, long value) {
        for (int index = 0; index < 8; index++) {
            target[offset + index] = (byte) (value >>> (index * 8));
        }
    }
}
