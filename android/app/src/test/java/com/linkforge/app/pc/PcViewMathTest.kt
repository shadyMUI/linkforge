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
        assertTrue(huge.offsetY in fit.height * (1f - PcViewMath.MAX_SCALE)..0f)
    }

    @Test
    fun panMovesOnlyInsideTheZoomedPicture() {
        val fit = PcViewMath.fit(1000f, 800f, 1920f, 1080f)
        val zoomed = PcViewMath.zoom(PcViewMath.View(), fit, 2f, 500f, 400f)
        val moved = PcViewMath.pan(zoomed, fit, 50f, -30f)
        assertClose(zoomed.offsetX + 50f, moved.offsetX)
        assertClose(zoomed.offsetY - 30f, moved.offsetY)
        // Dragging far right cannot push the picture past its left edge.
        val clamped = PcViewMath.pan(zoomed, fit, 5000f, 5000f)
        assertClose(0f, clamped.offsetX)
        assertClose(0f, clamped.offsetY)
        // Dragging far left shows the right edge and no more.
        val far = PcViewMath.pan(zoomed, fit, -5000f, -5000f)
        assertClose(-fit.width, far.offsetX)
        assertClose(-fit.height, far.offsetY)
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
        // Zoomed at the top-left corner the picture starts at the fit corner,
        // and the letterbox is still outside the picture.
        val corner = PcViewMath.zoom(PcViewMath.View(), fit, 2f, fit.left, fit.top)
        assertClose(0f, corner.offsetX)
        assertClose(0f, corner.offsetY)
        assertNull(PcViewMath.toPicture(fit.left - 10f, fit.top + fit.height / 2f, fit, corner))
        assertNull(PcViewMath.toPicture(fit.left + fit.width / 2f, fit.top - 10f, fit, corner))
    }

    @Test
    fun wheelNotchesFollowTheFinger() {
        assertClose(2f, PcViewMath.wheelNotches(96f, 48f))
        assertClose(-1f, PcViewMath.wheelNotches(-48f, 48f))
        assertClose(0f, PcViewMath.wheelNotches(50f, 0f))
        assertClose(0f, PcViewMath.wheelNotches(Float.NaN, 48f))
    }
}
