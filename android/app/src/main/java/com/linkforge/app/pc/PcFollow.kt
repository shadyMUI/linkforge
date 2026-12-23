package com.linkforge.app.pc

/** The text cursor of the PC as the PC reported it; positions are 0..1. */
data class PcCaret(val visible: Boolean, val spot: PcViewMath.Spot, val tap: Int)

/**
 * Decides when the view goes to the place where the user types.
 *
 * The view moves only after the user clicks a text field, opens the keyboard
 * or types. The text cursor also moves when somebody uses the PC itself, and a
 * gesture on the phone always wins. Times are milliseconds of any steady clock.
 */
class PcFollow {
    /** What the screen should do now. */
    sealed interface Move {
        /** Zoom to a line of text. */
        data class Focus(val spot: PcViewMath.Spot, val openKeyboard: Boolean) : Move

        /** Keep the text cursor in sight without changing the zoom. */
        data class Track(val spot: PcViewMath.Spot) : Move
    }

    /** False when the user turned the automatic zoom off. */
    var enabled = true
        set(value) {
            field = value
            if (!value) {
                following = false
            }
        }

    /** True while the view belongs to the text cursor. */
    var following = false
        private set

    private var caret: PcCaret? = null
    private var tapId = 0
    private var tapSpot: PcViewMath.Spot? = null
    private var movedByHandAt = NEVER
    private var activeAt = NEVER

    /**
     * The stream ended. The text cursor stays: every stream starts with a report
     * of its own, which may even come before this call.
     */
    fun streamEnded() {
        following = false
        tapSpot = null
        movedByHandAt = NEVER
        activeAt = NEVER
    }

    /** The user clicked at a picture position. Returns the number of the click. */
    fun tapped(x: Float, y: Float, now: Long): Int {
        tapId = if (tapId == Int.MAX_VALUE) 1 else tapId + 1
        tapSpot = PcViewMath.Spot(x, y, 0f)
        activeAt = now
        return tapId
    }

    /** The user zoomed or moved the view. */
    fun movedByHand(now: Long) {
        following = false
        movedByHandAt = now
    }

    /** A finger stopped the zoom to the text before it began. */
    fun zoomDropped() {
        following = false
    }

    /** The user sent a shortcut, which may move the text cursor of the PC. */
    fun active(now: Long) {
        activeAt = now
    }

    /** The user typed; the view follows again some time after a gesture. */
    fun typed(now: Long): Move? {
        activeAt = now
        if (!enabled || following || now - movedByHandAt < HAND_PAUSE_MS) {
            return null
        }
        val known = caret?.takeIf { it.visible } ?: return null
        following = true
        return Move.Track(known.spot)
    }

    /** The PC reported its text cursor. */
    fun caretMoved(next: PcCaret, now: Long): Move? {
        caret = next
        if (!enabled || !next.visible) {
            return null
        }
        if (next.tap != 0) {
            // An older number belongs to the first half of a double click.
            if (next.tap != tapId) {
                return null
            }
            following = true
            return Move.Focus(next.spot, openKeyboard = true)
        }
        return if (following && now - activeAt < ACTIVE_MS) Move.Track(next.spot) else null
    }

    /** The user opened the keyboard: go to the text, or to the last click. */
    fun keyboardOpened(): Move? {
        if (!enabled || following) {
            return null
        }
        val spot = caret?.takeIf { it.visible }?.spot ?: tapSpot ?: return null
        following = true
        return Move.Focus(spot, openKeyboard = false)
    }

    /**
     * The keyboard went away. True when the view may go back to what the user
     * saw before, because no gesture changed it.
     */
    fun keyboardClosed(): Boolean {
        val untouched = following
        following = false
        return untouched
    }

    companion object {
        /** Typing takes the view back this long after a gesture. */
        const val HAND_PAUSE_MS = 1_000L

        /** A cursor that moves later than this was not moved by the phone. */
        const val ACTIVE_MS = 3_000L

        /** The second tap of a double click must find the picture in place. */
        const val DOUBLE_TAP_MS = 320L

        private const val NEVER = Long.MIN_VALUE / 2
    }
}
