package com.linkforge.shell;

/**
 * Limits the loopback connections of the shell server.
 *
 * Any local app can connect, so only a few connections may wait for their
 * token at the same time. A connection with a valid token leaves that group
 * and counts against a separate, higher limit: open windows never block a new
 * connection from proving itself.
 */
final class ClientGate {
    private final int maxPending;
    private final int maxSessions;
    private int pending;
    private int sessions;

    ClientGate(int maxPending, int maxSessions) {
        this.maxPending = maxPending;
        this.maxSessions = maxSessions;
    }

    /** Let one new connection in, or return null when too many wait. */
    synchronized Ticket enter() {
        if (pending >= maxPending) {
            return null;
        }
        pending++;
        return new Ticket();
    }

    /** The place of one connection. */
    final class Ticket implements AutoCloseable {
        private boolean authenticated;
        private boolean closed;

        /** The token was valid. False when no more sessions are allowed. */
        boolean authenticate() {
            synchronized (ClientGate.this) {
                if (closed || authenticated) {
                    return authenticated;
                }
                if (sessions >= maxSessions) {
                    return false;
                }
                pending--;
                sessions++;
                authenticated = true;
                return true;
            }
        }

        /** Give the place back. Safe to call more than once. */
        @Override
        public void close() {
            synchronized (ClientGate.this) {
                if (closed) {
                    return;
                }
                closed = true;
                if (authenticated) {
                    sessions--;
                } else {
                    pending--;
                }
            }
        }
    }
}
