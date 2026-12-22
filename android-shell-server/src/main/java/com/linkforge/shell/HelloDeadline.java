package com.linkforge.shell;

import java.io.FilterInputStream;
import java.io.IOException;
import java.net.Socket;
import java.net.SocketTimeoutException;

/**
 * Socket input with one total time limit for the hello.
 *
 * A read timeout alone restarts with every byte, so a slow sender could hold
 * its connection forever. Here every read gets only the time that is left.
 */
final class HelloDeadline extends FilterInputStream {
    private final Socket socket;
    private final long deadlineNanos;
    private boolean active = true;

    HelloDeadline(Socket socket, int limitMs) throws IOException {
        super(socket.getInputStream());
        this.socket = socket;
        this.deadlineNanos = System.nanoTime() + limitMs * 1_000_000L;
    }

    /** The token was valid: quiet pauses between inputs are normal now. */
    void lift() throws IOException {
        active = false;
        socket.setSoTimeout(0);
    }

    @Override
    public int read() throws IOException {
        limit();
        return super.read();
    }

    @Override
    public int read(byte[] target, int offset, int length) throws IOException {
        limit();
        return super.read(target, offset, length);
    }

    private void limit() throws IOException {
        if (!active) {
            return;
        }
        long leftMs = (deadlineNanos - System.nanoTime()) / 1_000_000L;
        if (leftMs <= 0) {
            throw new SocketTimeoutException("no ShellHello in time");
        }
        socket.setSoTimeout((int) leftMs);
    }
}
