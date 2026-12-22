package com.linkforge.app.pro

/**
 * Decides whether Pro Mode may start by itself.
 *
 * After a failed start the phone must not try again on its own: the failed
 * service ends, Shizuku reports that, and an automatic retry would start and
 * stop it forever. Only the user, or a Shizuku that stopped and came back,
 * opens the way again. The class has no Android types, so it can be unit
 * tested on the JVM.
 */
internal class StartGuard {
    private var failed = false
    private var shizukuLost = false

    @Synchronized
    fun mayAutoStart(): Boolean = !failed

    @Synchronized
    fun onFailed() {
        failed = true
    }

    /** The user asked for a start, or a start worked. */
    @Synchronized
    fun reset() {
        failed = false
    }

    @Synchronized
    fun onShizukuLost() {
        shizukuLost = true
    }

    /** Shizuku also reports its binder at app start; that is not a return. */
    @Synchronized
    fun onShizukuReady() {
        if (shizukuLost) {
            shizukuLost = false
            failed = false
        }
    }
}
