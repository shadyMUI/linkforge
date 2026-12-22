package com.linkforge.app.mirror

import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test

class RequestSlotTest {

    /** Equal by value, like two requests with the same content. */
    private data class Request(val fps: Int)

    private val slot = RequestSlot<Request>()

    @Test
    fun anExpiredRequestCannotBeAccepted() {
        val request = Request(60)
        assertNull(slot.put(request))
        assertTrue(slot.remove(request))
        assertNull(slot.take())
    }

    @Test
    fun anAcceptedRequestDoesNotExpire() {
        val request = Request(60)
        slot.put(request)
        assertEquals(request, slot.take())
        assertFalse(slot.remove(request))
    }

    @Test
    fun theTimerOfAnOldRequestLeavesTheNewOne() {
        val old = Request(60)
        val new = Request(60)
        slot.put(old)
        assertTrue(slot.put(new) === old)
        assertFalse(slot.remove(old))
        assertTrue(slot.take() === new)
    }
}
