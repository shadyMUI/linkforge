package com.linkforge.app.pc

import kotlinx.coroutines.channels.Channel

/**
 * Input waiting to be sent to the PC, in order.
 *
 * A slow link may skip pointer moves, because a later one replaces them. A
 * click, a key or a release is never dropped: a lost release would leave the
 * button or key pressed on the PC.
 */
internal class PcInputQueue<T>(private val limit: Int) {
    private class Entry<T>(val item: T, val isMove: Boolean)

    private val entries = ArrayDeque<Entry<T>>()
    private val signal = Channel<Unit>(Channel.CONFLATED)

    /** Add one event. When the queue is full, the oldest move makes room. */
    fun add(item: T, isMove: Boolean) {
        synchronized(entries) {
            if (entries.size >= limit) {
                val oldest = entries.indexOfFirst { it.isMove }
                if (oldest >= 0) {
                    entries.removeAt(oldest)
                } else if (isMove) {
                    return
                }
            }
            entries.addLast(Entry(item, isMove))
        }
        signal.trySend(Unit)
    }

    /** Forget the moves; everything else stays in order. */
    fun dropMoves() {
        synchronized(entries) { entries.removeAll { it.isMove } }
    }

    fun clear() {
        synchronized(entries) { entries.clear() }
    }

    /** The next event, or null when nothing waits. */
    fun poll(): T? = synchronized(entries) { entries.removeFirstOrNull()?.item }

    /** Wait for the next event. Only one worker may call this. */
    suspend fun take(): T {
        while (true) {
            poll()?.let { return it }
            signal.receive()
        }
    }
}
