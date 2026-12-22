package com.linkforge.app.pc

import kotlinx.coroutines.async
import kotlinx.coroutines.runBlocking
import kotlinx.coroutines.yield
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test

class PcInputQueueTest {

    private val queue = PcInputQueue<String>(3)

    private fun drain(): List<String> = generateSequence { queue.poll() }.toList()

    @Test
    fun aFullQueueDropsTheOldestMoveAndKeepsTheRelease() {
        queue.add("down", isMove = false)
        queue.add("move1", isMove = true)
        queue.add("move2", isMove = true)
        queue.add("move3", isMove = true)
        queue.add("up", isMove = false)
        assertEquals(listOf("down", "move3", "up"), drain())
    }

    @Test
    fun clicksAndReleasesAreKeptAboveTheLimit() {
        repeat(5) { queue.add("key$it", isMove = false) }
        queue.add("move", isMove = true)
        assertEquals(listOf("key0", "key1", "key2", "key3", "key4"), drain())
    }

    @Test
    fun droppingMovesKeepsTheOrderOfTheRest() {
        queue.add("down", isMove = false)
        queue.add("move", isMove = true)
        queue.add("up", isMove = false)
        queue.dropMoves()
        assertEquals(listOf("down", "up"), drain())
    }

    @Test
    fun aWaitingWorkerGetsTheNextEvent() = runBlocking {
        val next = async { listOf(queue.take(), queue.take()) }
        yield()
        queue.add("a", isMove = false)
        queue.add("b", isMove = true)
        assertEquals(listOf("a", "b"), next.await())
    }

    @Test
    fun everythingHeldIsReleasedOnceAtItsLastPlace() {
        val held = PcHeldInput()
        held.buttonDown(1, 0.1f, 0.2f)
        held.moved(0.5f, 0.6f)
        held.keyDown("shift", 0)
        held.keyDown("a", 2)
        assertTrue(held.keyUp("shift"))
        val (buttons, keys) = held.takeAll()
        assertEquals(listOf(PcHeldInput.Button(1, 0.5f, 0.6f)), buttons)
        assertEquals(listOf(PcHeldInput.Key("a", 2)), keys)
        // The finger lifts after the stop: the release was already sent.
        assertFalse(held.buttonUp(1))
        assertFalse(held.keyUp("a"))
    }
}
