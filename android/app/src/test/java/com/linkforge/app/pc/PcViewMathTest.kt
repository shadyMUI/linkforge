package com.linkforge.app.pc

import org.junit.Assert.assertEquals
import org.junit.Assert.assertNotNull
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test

class PcViewMathTest {

    private fun assertClose(expected: Float, actual: Float, tolerance: Float = 0.01f) {
        assertEquals(expected, actual, tolerance)
    }

    @Test
    fun fitCentresThePictureWithLetterbox() {
        // A 16:9 picture in a taller view leaves bars above and below.
        val fit = PcViewMath.fit(1000f, 800f, 1920f, 1080f)
        assertClose(0f, fit.left)
        assertClose(118.75f, fit.top)
        assertClose(1000f, fit.width)
        assertClose(562.5f, fit.height)
        assertClose(1000f, fit.left + fit.width)
        assertClose(800f, fit.top + fit.height + fit.top)
        // A narrow view leaves bars left and right.
        val narrow = PcViewMath.fit(360f, 640f, 1280f, 720f)
        assertClose(0f, narrow.left)
        assertClose(360f, narrow.width)
        assertClose(202.5f, narrow.height)
        assertClose((640f - 202.5f) / 2f, narrow.top)
        // Invalid sizes give an empty rectangle instead of dividing by zero.
        assertEquals(PcViewMath.Fit(0f, 0f, 0f, 0f), PcViewMath.fit(0f, 500f, 1280f, 720f))
        assertEquals(PcViewMath.Fit(0f, 0f, 0f, 0f), PcViewMath.fit(500f, 500f, 0f, 720f))
    }

    @Test
    fun viewPointMapsToPicturePosition() {
        val fit = PcViewMath.fit(1000f, 800f, 1920f, 1080f)
        val atFit = PcViewMath.View()
        val centre = PcViewMath.toPicture(500f, fit.top + fit.height / 2f, fit, atFit)
        assertNotNull(centre)
        assertClose(0.5f, centre!!.first)
        assertClose(0.5f, centre.second)
        val topLeft = PcViewMath.toPicture(fit.left, fit.top, fit, atFit)!!
        assertClose(0f, topLeft.first)
        assertClose(0f, topLeft.second)
        val bottomRight = PcViewMath.toPicture(fit.left + fit.width, fit.top + fit.height, fit, atFit)!!
        assertClose(1f, bottomRight.first)
        assertClose(1f, bottomRight.second)
        // The letterbox bars are not part of the picture.
        assertNull(PcViewMath.toPicture(500f, 20f, fit, atFit))
        assertNull(PcViewMath.toPicture(500f, 790f, fit, atFit))
        assertNull(PcViewMath.toPicture(180f, 50f, PcViewMath.fit(360f, 640f, 1280f, 720f), atFit))
    }

    @Test
    fun zoomKeepsThePointUnderTheFocusStill() {
        val fit = PcViewMath.fit(1000f, 800f, 1920f, 1080f)
        val focusX = 300f
        val focusY = 350f
        val before = PcViewMath.toPicture(focusX, focusY, fit, PcViewMath.View())!!
        val zoomed = PcViewMath.zoom(PcViewMath.View(), fit, 2f, focusX, focusY)
        assertClose(2f, zoomed.scale)
        val after = PcViewMath.toPicture(focusX, focusY, fit, zoomed)!!
        assertClose(before.first, after.first, 0.001f)
        assertClose(before.second, after.second, 0.001f)
        // Zooming around the centre keeps the picture centred: equal bars on
        // both sides, so the offset is half of the added width and height.
        val centred = PcViewMath.zoom(PcViewMath.View(), fit, 3f, fit.left + fit.width / 2f, fit.top + fit.height / 2f)
        assertClose(3f, centred.scale)
        assertClose(-fit.width, centred.offsetX)
        assertClose(-fit.height, centred.offsetY)
        val middle = PcViewMath.toPicture(fit.left + fit.width / 2f, fit.top + fit.height / 2f, fit, centred)!!
        assertClose(0.5f, middle.first)
        assertClose(0.5f, middle.second)
    }

    @Test
    fun zoomStaysBetweenOneAndSix() {
        val fit = PcViewMath.fit(1000f, 800f, 1920f, 1080f)
        val tiny = PcViewMath.zoom(PcViewMath.View(2f), fit, 0.01f, 500f, 400f)
        assertClose(1f, tiny.scale)
        assertClose(0f, tiny.offsetX)
        assertClose(0f, tiny.offsetY)
        val huge = PcViewMath.zoom(PcViewMath.View(), fit, 100f, 500f, 400f)
        assertClose(PcViewMath.MAX_SCALE, huge.scale)
        assertTrue(huge.offsetX in fit.width * (1f - PcViewMath.MAX_SCALE)..0f)
        assertTrue(fit.top + huge.offsetY in 800f - fit.height * PcViewMath.MAX_SCALE..0f)
    }

    @Test
    fun panMovesOnlyInsideTheZoomedPicture() {
        val fit = PcViewMath.fit(1000f, 800f, 1920f, 1080f)
        val zoomed = PcViewMath.zoom(PcViewMath.View(), fit, 2f, 500f, 400f)
        val moved = PcViewMath.pan(zoomed, fit, 50f, -30f)
        assertClose(zoomed.offsetX + 50f, moved.offsetX)
        assertClose(zoomed.offsetY - 30f, moved.offsetY)
        // Dragging far right stops at the left edge of the picture, which then
        // touches the edge of the view: no bar is left inside a zoomed picture.
        val clamped = PcViewMath.destination(fit, PcViewMath.pan(zoomed, fit, 5000f, 5000f))
        assertClose(0f, clamped.left)
        assertClose(0f, clamped.top)
        // Dragging far left shows the right edge and no more.
        val far = PcViewMath.destination(fit, PcViewMath.pan(zoomed, fit, -5000f, -5000f))
        assertClose(1000f, far.left + far.width)
        assertClose(800f, far.top + far.height)
        // At scale 1 there is nothing to pan.
        val flat = PcViewMath.pan(PcViewMath.View(), fit, 100f, 100f)
        assertClose(0f, flat.offsetX)
        assertClose(0f, flat.offsetY)
    }

    @Test
    fun zoomedViewMapsTouchToTheRightPicturePoint() {
        val fit = PcViewMath.fit(1000f, 800f, 1920f, 1080f)
        val zoomed = PcViewMath.zoom(PcViewMath.View(), fit, 2f, fit.left + fit.width / 2f, fit.top + fit.height / 2f)
        val middle = PcViewMath.toPicture(fit.left + fit.width / 2f, fit.top + fit.height / 2f, fit, zoomed)!!
        assertClose(0.5f, middle.first)
        assertClose(0.5f, middle.second)
        // At 2x around the centre, the left edge of the view shows a quarter
        // of the picture; the right edge shows three quarters.
        val left = PcViewMath.toPicture(fit.left, fit.top + fit.height / 2f, fit, zoomed)!!
        assertClose(0.25f, left.first)
        val right = PcViewMath.toPicture(fit.left + fit.width, fit.top + fit.height / 2f, fit, zoomed)!!
        assertClose(0.75f, right.first)
    }

    @Test
    fun aSideShorterThanTheViewStaysCentred() {
        // A wide phone view: at 1.2x the picture is still narrower than it.
        val fit = PcViewMath.fit(2400f, 1080f, 1920f, 1080f)
        val view = PcViewMath.zoom(PcViewMath.View(), fit, 1.2f, 0f, 0f)
        val dest = PcViewMath.destination(fit, view)
        assertClose((2400f - 2304f) / 2f, dest.left)
        assertClose(0f, dest.top)
        assertNull(PcViewMath.toPicture(10f, 500f, fit, view))
    }

    private val open = PcViewMath.fit(2400f, 1080f, 1920f, 1080f)
    private val typing = PcViewMath.fit(2400f, 486f, 1920f, 1080f)

    @Test
    fun theKeyboardKeepsTheSamePartAtTheSameSize() {
        val view = PcViewMath.zoom(PcViewMath.View(), open, 3f, 1200f, 300f)
        val small = PcViewMath.refit(view, open, typing)
        val before = PcViewMath.camera(view, open)
        val after = PcViewMath.camera(small, typing)
        assertClose(before.pictureWidth, after.pictureWidth, 1f)
        assertClose(before.x, after.x, 0.001f)
        assertClose(before.y, after.y, 0.001f)
        val back = PcViewMath.camera(PcViewMath.refit(small, typing, open), open)
        assertClose(before.pictureWidth, back.pictureWidth, 1f)
        assertClose(before.y, back.y, 0.001f)
        // A picture that is not zoomed stays whole.
        assertEquals(PcViewMath.View(), PcViewMath.refit(PcViewMath.View(), open, typing))
    }

    private fun inView(spot: PcViewMath.Spot, view: PcViewMath.View, fit: PcViewMath.Fit): Boolean {
        val dest = PcViewMath.destination(fit, view)
        val x = dest.left + spot.x * dest.width
        val top = dest.top + spot.y * dest.height
        return x in 0f..fit.viewWidth && top >= 0f && top + spot.height * dest.height <= fit.viewHeight
    }

    @Test
    fun focusMakesTheLineReadableAnywhereOnTheScreen() {
        for (fit in listOf(open, typing, PcViewMath.fit(1080f, 900f, 1920f, 1080f))) {
            for (x in listOf(0f, 0.03f, 0.5f, 0.999f)) {
                for (y in listOf(0f, 0.12f, 0.5f, 0.975f)) {
                    val spot = PcViewMath.Spot(x, y, 0.02f)
                    val view = PcViewMath.focus(PcViewMath.View(), fit, spot, 46f)
                    assertTrue("$spot in $fit", inView(spot, view, fit))
                    val line = spot.height * fit.height * view.scale
                    assertTrue("line is $line px", line in 45f..47f)
                }
            }
        }
    }

    @Test
    fun focusKeepsAZoomThatIsAlreadyReadable() {
        val spot = PcViewMath.Spot(0.5f, 0.5f, 0.02f)
        val chosen = PcViewMath.zoom(PcViewMath.View(), open, 4f, 1200f, 540f)
        assertEquals(chosen, PcViewMath.focus(chosen, open, spot, 46f))
        // A height that cannot be a line of text does not decide the zoom.
        for (height in listOf(0f, 0.9f, Float.NaN)) {
            val view = PcViewMath.focus(PcViewMath.View(), open, PcViewMath.Spot(0.5f, 0.5f, height), 46f)
            assertTrue("scale ${view.scale}", view.scale in 1.5f..2.5f)
        }
    }

    @Test
    fun longTextStaysInSightWithFewMoves() {
        var view = PcViewMath.focus(PcViewMath.View(), typing, PcViewMath.Spot(0.1f, 0.2f, 0.02f), 46f)
        var moves = 0
        // Forty lines of a hundred letters, with a jump back at every line end.
        for (line in 0 until 40) {
            for (letter in 0 until 100) {
                val spot = PcViewMath.Spot(0.1f + letter * 0.008f, 0.1f + line * 0.02f, 0.02f)
                val next = PcViewMath.follow(view, typing, spot)
                if (next != view) {
                    moves++
                }
                view = next
                assertTrue("line $line letter $letter", inView(spot, view, typing))
                // Right after a move there is nothing left to do.
                assertEquals(view, PcViewMath.follow(view, typing, spot))
            }
        }
        assertTrue("$moves moves", moves < 40 * 6)
    }

    @Test
    fun aGlideStartsAndEndsWhereItShould() {
        val from = PcViewMath.zoom(PcViewMath.View(), open, 1.5f, 300f, 200f)
        val to = PcViewMath.zoom(PcViewMath.View(), open, 4f, 2000f, 900f)
        val start = PcViewMath.between(from, to, 0f, open)
        assertClose(from.scale, start.scale)
        assertClose(from.offsetX, start.offsetX, 1f)
        assertEquals(to, PcViewMath.between(from, to, 1f, open))
        var last = from.scale
        for (step in 1..10) {
            val view = PcViewMath.between(from, to, step / 10f, open)
            assertTrue(view.scale.isFinite() && view.scale >= last)
            last = view.scale
        }
        val same = PcViewMath.between(to, to, 0.5f, open)
        assertClose(to.offsetX, same.offsetX, 1f)
    }

    @Test
    fun wheelNotchesFollowTheFinger() {
        assertClose(2f, PcViewMath.wheelNotches(96f, 48f))
        assertClose(-1f, PcViewMath.wheelNotches(-48f, 48f))
        assertClose(0f, PcViewMath.wheelNotches(50f, 0f))
        assertClose(0f, PcViewMath.wheelNotches(Float.NaN, 48f))
    }
}
