package com.linkforge.app.mirror

/**
 * Holds the one request that waits for the user's answer.
 *
 * The user's answer, a newer request and the time limit can arrive on
 * different threads; each request leaves the slot exactly once.
 */
internal class RequestSlot<T : Any> {
    private var waiting: T? = null

    /** Store a request; returns the one it replaces. */
    @Synchronized
    fun put(request: T): T? = waiting.also { waiting = request }

    /** Take the waiting request, if any. */
    @Synchronized
    fun take(): T? = waiting.also { waiting = null }

    /** Remove this request when it still waits. */
    @Synchronized
    fun remove(request: T): Boolean {
        if (waiting !== request) {
            return false
        }
        waiting = null
        return true
    }
}
