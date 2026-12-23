package com.linkforge.app.pc

import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test

class PcFollowTest {
    private val follow = PcFollow()
    private val box = PcViewMath.Spot(0.3f, 0.1f, 0.02f)

    private fun caret(tap: Int = 0, spot: PcViewMath.Spot = box, visible: Boolean = true) =
        PcCaret(visible, spot, tap)

    @Test
    fun aTapOnATextFieldZoomsAndOpensTheKeyboard() {
        val tap = follow.tapped(0.3f, 0.1f, 0)
        assertEquals(PcFollow.Move.Focus(box, openKeyboard = true), follow.caretMoved(caret(tap), 200))
        assertTrue(follow.following)
    }

    @Test
    fun aTapOnAButtonDoesNothingEvenWithACursorElsewhere() {
        follow.caretMoved(caret(), 0)
        follow.tapped(0.9f, 0.9f, 100)
        assertNull(follow.caretMoved(caret(), 200))
        assertFalse(follow.following)
    }

    @Test
    fun theFirstHalfOfADoubleTapIsIgnored() {
        val first = follow.tapped(0.3f, 0.1f, 0)
        val second = follow.tapped(0.3f, 0.1f, 150)
        assertNull(follow.caretMoved(caret(first), 160))
        assertTrue(follow.caretMoved(caret(second), 300) is PcFollow.Move.Focus)
    }

    @Test
    fun typingFollowsTheCursorButSomebodyAtThePcDoesNot() {
        follow.caretMoved(caret(follow.tapped(0.3f, 0.1f, 0)), 200)
        val next = PcViewMath.Spot(0.5f, 0.1f, 0.02f)
        follow.typed(5_000)
        assertEquals(PcFollow.Move.Track(next), follow.caretMoved(caret(spot = next), 5_100))
        assertNull(follow.caretMoved(caret(spot = box), 5_000 + PcFollow.ACTIVE_MS))
    }

    @Test
    fun aGestureWinsUntilTheUserTypesAgain() {
        follow.caretMoved(caret(follow.tapped(0.3f, 0.1f, 0)), 200)
        follow.movedByHand(1_000)
        assertNull(follow.caretMoved(caret(), 1_100))
        assertNull(follow.typed(1_500))
        assertEquals(PcFollow.Move.Track(box), follow.typed(1_000 + PcFollow.HAND_PAUSE_MS))
        assertTrue(follow.following)
    }

    @Test
    fun theKeyboardButtonGoesToTheTextOrToTheLastTap() {
        assertNull(follow.keyboardOpened())
        follow.tapped(0.7f, 0.6f, 0)
        assertEquals(
            PcFollow.Move.Focus(PcViewMath.Spot(0.7f, 0.6f, 0f), openKeyboard = false),
            follow.keyboardOpened(),
        )
        assertTrue(follow.keyboardClosed())
        follow.caretMoved(caret(), 100)
        assertEquals(PcFollow.Move.Focus(box, openKeyboard = false), follow.keyboardOpened())
        // The zoom opened the keyboard itself: no second move.
        assertNull(follow.keyboardOpened())
    }

    @Test
    fun aZoomThatAFingerStoppedComesBackWithTheKeyboard() {
        follow.caretMoved(caret(follow.tapped(0.3f, 0.1f, 0)), 200)
        follow.zoomDropped()
        assertEquals(PcFollow.Move.Focus(box, openKeyboard = false), follow.keyboardOpened())
    }

    @Test
    fun aLatePasteIsFollowedButDoesNotUndoAGesture() {
        follow.caretMoved(caret(follow.tapped(0.3f, 0.1f, 0)), 200)
        val end = PcViewMath.Spot(0.6f, 0.4f, 0.02f)
        follow.active(20_000)
        assertEquals(PcFollow.Move.Track(end), follow.caretMoved(caret(spot = end), 20_200))
        follow.movedByHand(21_000)
        follow.active(30_000)
        assertNull(follow.caretMoved(caret(spot = box), 30_100))
    }

    @Test
    fun theOldViewComesBackOnlyWhenNoGestureChangedIt() {
        follow.caretMoved(caret(follow.tapped(0.3f, 0.1f, 0)), 200)
        follow.movedByHand(300)
        assertFalse(follow.keyboardClosed())
    }

    @Test
    fun switchedOffItNeverMovesTheView() {
        follow.enabled = false
        assertNull(follow.caretMoved(caret(follow.tapped(0.3f, 0.1f, 0)), 200))
        assertNull(follow.typed(5_000))
        assertNull(follow.keyboardOpened())
    }

    @Test
    fun aNewStreamStartsWithItsOwnCursor() {
        follow.caretMoved(caret(follow.tapped(0.3f, 0.1f, 0)), 200)
        // The new stream may report before the screen sees the end of the old one.
        val fresh = PcViewMath.Spot(0.7f, 0.5f, 0.02f)
        follow.caretMoved(caret(spot = fresh), 5_000)
        follow.streamEnded()
        assertFalse(follow.following)
        assertEquals(PcFollow.Move.Focus(fresh, openKeyboard = false), follow.keyboardOpened())
        // "No cursor" from the next stream, and the old click is forgotten too.
        follow.streamEnded()
        follow.caretMoved(caret(visible = false), 9_000)
        assertNull(follow.keyboardOpened())
        assertNull(follow.typed(20_000))
    }
}
