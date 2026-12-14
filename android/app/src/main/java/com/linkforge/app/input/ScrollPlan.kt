package com.linkforge.app.input

import kotlin.math.abs
import kotlin.math.hypot
import kotlin.math.sign

/**
 * Plans how one virtual finger follows a stream of wheel movements.
 *
 * A trackpad sends many tiny steps. One swipe per step does not work: Android
 * reads a swipe shorter than the touch slop as a tap. Here one finger goes
 * down, leaves the slop with its first movement, and then follows every step
 * until the wheel stops. It has no Android types, so it can be unit tested.
 *
 * Positions are screen pixels. [slop] is the distance Android ignores before a
 * drag starts. [margin] keeps the finger from starting at a screen edge, where
 * it would open a system gesture.
 */
internal class ScrollPlan(
    private val width: Float,
    private val height: Float,
    private val slop: Float,
    private val margin: Float,
) {
    sealed interface Step {
        /** Put the finger down at the start and move it to the end. */
        data class Begin(
            val fromX: Float,
            val fromY: Float,
            val toX: Float,
            val toY: Float,
        ) : Step

        /** Move the finger that is already down. */
        data class Move(
            val fromX: Float,
            val fromY: Float,
            val toX: Float,
            val toY: Float,
        ) : Step

        /** No room is left: lift the finger. The next step begins again. */
        data object Lift : Step
    }

    private var anchorX = 0f
    private var anchorY = 0f
    private var pendingX = 0f
    private var pendingY = 0f
    private var fingerX = 0f
    private var fingerY = 0f

    /** True while the finger is on the screen. */
    var down = false
        private set

    fun add(x: Float, y: Float, dx: Float, dy: Float) {
        anchorX = x
        anchorY = y
        pendingX += dx
        pendingY += dy
    }

    /** The next movement, or null when there is nothing worth moving. */
    fun next(): Step? {
        val vertical = abs(pendingY) >= abs(pendingX)
        if (abs(if (vertical) pendingY else pendingX) < MIN_MOVE) {
            return null
        }
        return if (down) follow(vertical) else begin(vertical)
    }

    /** The finger is up, and nothing is waiting. */
    fun reset() {
        down = false
        pendingX = 0f
        pendingY = 0f
    }

    private fun begin(vertical: Boolean): Step {
        val startX = start(anchorX, width, if (vertical) 0f else pendingX)
        val startY = start(anchorY, height, if (vertical) pendingY else 0f)
        fingerX = startX
        fingerY = startY
        // Android subtracts the slop from the first drag, so add it: the
        // content then moves by the distance that the wheel asked for.
        if (vertical) {
            val extra = sign(pendingY) * slop
            fingerY = (startY + pendingY + extra).coerceIn(0f, height - 1f)
            pendingY -= fingerY - startY - extra
            pendingX = 0f
        } else {
            val extra = sign(pendingX) * slop
            fingerX = (startX + pendingX + extra).coerceIn(0f, width - 1f)
            pendingX -= fingerX - startX - extra
            pendingY = 0f
        }
        down = true
        return Step.Begin(startX, startY, fingerX, fingerY)
    }

    private fun follow(vertical: Boolean): Step {
        val fromX = fingerX
        val fromY = fingerY
        fingerX = (fromX + pendingX).coerceIn(0f, width - 1f)
        fingerY = (fromY + pendingY).coerceIn(0f, height - 1f)
        val moved = if (vertical) fingerY - fromY else fingerX - fromX
        if (abs(moved) < MIN_MOVE) {
            fingerX = fromX
            fingerY = fromY
            down = false
            return Step.Lift
        }
        // The smaller axis may run into an edge. Drop what does not fit there,
        // so a slightly diagonal scroll does not lift the finger.
        pendingX = if (vertical) 0f else pendingX - moved
        pendingY = if (vertical) pendingY - moved else 0f
        return Step.Move(fromX, fromY, fingerX, fingerY)
    }

    /** Start at the cursor, but leave room to travel in the [delta] direction. */
    private fun start(anchor: Float, size: Float, delta: Float): Float {
        val room = maxOf(size * MIN_ROOM, margin)
        val low = if (delta < 0f) room else margin
        val high = size - if (delta > 0f) room else margin
        return anchor.coerceIn(low, maxOf(low, high))
    }

    companion object {
        /** Smaller movements wait until they add up. */
        const val MIN_MOVE = 1f

        /** Part of the screen that a new finger can always travel. */
        const val MIN_ROOM = 0.15f

        private const val PIXELS_PER_MS = 2.5f
        private const val MIN_MS = 16L
        private const val MAX_MS = 48L

        /** Trackpad steps stay short; a wheel notch becomes a small glide. */
        fun durationMs(fromX: Float, fromY: Float, toX: Float, toY: Float): Long =
            (hypot(toX - fromX, toY - fromY) / PIXELS_PER_MS).toLong().coerceIn(MIN_MS, MAX_MS)
    }
}
