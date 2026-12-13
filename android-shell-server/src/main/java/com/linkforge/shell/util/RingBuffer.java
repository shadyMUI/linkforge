package com.linkforge.shell.util;

import java.util.ArrayDeque;

/**
 * Bounded queue that drops the oldest element when full.
 *
 * The encoder must never block on the socket: when the companion reads slower
 * than the phone encodes, the newest frames win and the old ones are counted
 * as dropped (ARCHITECTURE §7.5).
 */
public final class RingBuffer<T> {
    private final ArrayDeque<T> queue;
    private final int capacity;
    private long dropped;

    public RingBuffer(int capacity) {
        this.capacity = Math.max(1, capacity);
        this.queue = new ArrayDeque<>(this.capacity);
    }

    /** Add an element, dropping the oldest one when the ring is full. */
    public synchronized void offer(T value) {
        while (queue.size() >= capacity) {
            queue.pollFirst();
            dropped++;
        }
        queue.addLast(value);
    }

    /** Remove and return the oldest element, or {@code null} when empty. */
    public synchronized T poll() {
        return queue.pollFirst();
    }

    /** Number of elements dropped since the last call. */
    public synchronized long takeDropped() {
        long value = dropped;
        dropped = 0;
        return value;
    }

    /** Wake every waiter and forget the content. */
    public synchronized void clear() {
        queue.clear();
        notifyAll();
    }
}
