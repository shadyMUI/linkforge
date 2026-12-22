package com.linkforge.app.pro

import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test

class StartGuardTest {

    private val guard = StartGuard()

    @Test
    fun aFailureStopsAutomaticStarts() {
        assertTrue(guard.mayAutoStart())
        guard.onFailed()
        assertFalse(guard.mayAutoStart())
        // Shizuku reports its binder again without having stopped.
        guard.onShizukuReady()
        assertFalse(guard.mayAutoStart())
    }

    @Test
    fun theUserMayTryAgain() {
        guard.onFailed()
        guard.reset()
        assertTrue(guard.mayAutoStart())
    }

    @Test
    fun aShizukuThatComesBackMayStartAgain() {
        guard.onFailed()
        guard.onShizukuLost()
        assertFalse(guard.mayAutoStart())
        guard.onShizukuReady()
        assertTrue(guard.mayAutoStart())
        // The return counts once.
        guard.onFailed()
        guard.onShizukuReady()
        assertFalse(guard.mayAutoStart())
    }
}
