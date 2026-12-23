package com.linkforge.app.pc

import kotlin.math.abs
import kotlin.math.pow

/**
 * Geometry for showing the PC picture with zoom and pan.
 *
 * All lengths are pixels. The picture is first fitted inside the view without
 * cropping; zoom and pan are then applied on top. A zoomed picture may use the
 * whole view, also the bars that the fitted picture leaves empty. The class has
 * no Android types, so it can be unit tested on the JVM.
 */
object PcViewMath {
    /** Where the PC picture is drawn inside the view at scale 1. */
    data class Fit(val left: Float, val top: Float, val width: Float, val height: Float) {
        // The fitted picture is centred, so the view is its size and both bars.
        val viewWidth: Float get() = width + 2f * left
        val viewHeight: Float get() = height + 2f * top
        val isEmpty: Boolean get() = width <= 0f || height <= 0f
    }

    /** Zoom and pan; offsets are relative to the fitted rectangle's corner. */
    data class View(val scale: Float = 1f, val offsetX: Float = 0f, val offsetY: Float = 0f)

    /**
     * What the view shows, apart from the size of the view: the picture point
     * (0..1) in its centre and the width of the whole picture in pixels.
     */
    data class Camera(val x: Float, val y: Float, val pictureWidth: Float)

    /** A text cursor or another place on the picture, all in 0..1. */
    data class Spot(val x: Float, val y: Float, val height: Float)

    const val MIN_SCALE = 1f

    /** Largest zoom, for a picture that is as wide as the view. */
    const val MAX_SCALE = 6f

    /** Up to this scale the picture counts as not zoomed. */
    const val FITTED = 1.01f

    /** Height of a line of text on a desktop when the PC does not tell it. */
    private const val USUAL_LINE = 0.022f

    /** Where a line of text goes in the view: a third from the left. */
    private const val ANCHOR_X = 0.35f
    private const val ANCHOR_Y = 0.45f

    /** Fit the picture inside the view, keeping its shape, centred. */
    fun fit(viewWidth: Float, viewHeight: Float, imageWidth: Float, imageHeight: Float): Fit {
        if (viewWidth <= 0f || viewHeight <= 0f || imageWidth <= 0f || imageHeight <= 0f) {
            return Fit(0f, 0f, 0f, 0f)
        }
        val scale = minOf(viewWidth / imageWidth, viewHeight / imageHeight)
        val width = imageWidth * scale
        val height = imageHeight * scale
        return Fit((viewWidth - width) / 2f, (viewHeight - height) / 2f, width, height)
    }

    /** Where the picture is drawn with [view] applied. */
    fun destination(fit: Fit, view: View): Fit = Fit(
        left = fit.left + view.offsetX,
        top = fit.top + view.offsetY,
        width = fit.width * view.scale,
        height = fit.height * view.scale,
    )

    /**
     * Largest zoom in this view. It depends on the width only, so opening the
     * keyboard, which takes height, never makes the text smaller.
     */
    fun maxScale(fit: Fit): Float =
        if (fit.isEmpty) MAX_SCALE else MAX_SCALE * (fit.viewWidth / fit.width).coerceAtLeast(1f)

    /**
     * Keep the zoom in range and the view full: a side of the picture that is
     * longer than the view covers it, a shorter one is centred.
     */
    fun clamp(view: View, fit: Fit): View {
        if (!view.scale.isFinite() || !view.offsetX.isFinite() || !view.offsetY.isFinite()) {
            return View()
        }
        val scale = view.scale.coerceIn(MIN_SCALE, maxScale(fit))
        if (scale <= 1f || fit.isEmpty) {
            return View(scale, 0f, 0f)
        }
        return View(
            scale,
            clampAxis(view.offsetX, fit.left, fit.width * scale, fit.viewWidth),
            clampAxis(view.offsetY, fit.top, fit.height * scale, fit.viewHeight),
        )
    }

    private fun clampAxis(offset: Float, bar: Float, picture: Float, view: Float): Float {
        val start = if (picture <= view) {
            (view - picture) / 2f
        } else {
            (bar + offset).coerceIn(view - picture, 0f)
        }
        return start - bar
    }

    /** Change the zoom by [factor], keeping the point under the focus still. */
    fun zoom(view: View, fit: Fit, factor: Float, focusX: Float, focusY: Float): View {
        if (fit.width <= 0f || fit.height <= 0f || !factor.isFinite() || factor <= 0f) {
            return view
        }
        val next = (view.scale * factor).coerceIn(MIN_SCALE, maxScale(fit))
        val imageX = (focusX - fit.left - view.offsetX) / view.scale
        val imageY = (focusY - fit.top - view.offsetY) / view.scale
        val offsetX = focusX - fit.left - imageX * next
        val offsetY = focusY - fit.top - imageY * next
        return clamp(View(next, offsetX, offsetY), fit)
    }

    /** Move the zoomed picture by a drag of ([dx], [dy]) pixels. */
    fun pan(view: View, fit: Fit, dx: Float, dy: Float): View =
        clamp(View(view.scale, view.offsetX + dx, view.offsetY + dy), fit)

    /**
     * Picture position (0..1, 0..1) under a point of the view, or null when
     * the point is outside the visible picture.
     */
    fun toPicture(viewX: Float, viewY: Float, fit: Fit, view: View): Pair<Float, Float>? {
        val dest = destination(fit, view)
        if (dest.width <= 0f || dest.height <= 0f) {
            return null
        }
        val nx = (viewX - dest.left) / dest.width
        val ny = (viewY - dest.top) / dest.height
        // Float rounding may put the exact picture edge a hair outside 0..1.
        if (nx < -0.001f || nx > 1.001f || ny < -0.001f || ny > 1.001f) {
            return null
        }
        return nx.coerceIn(0f, 1f) to ny.coerceIn(0f, 1f)
    }

    /** Wheel notches for a drag of [dy] pixels; positive when the finger moves down. */
    fun wheelNotches(dy: Float, stepPx: Float): Float {
        if (stepPx <= 0f || !dy.isFinite()) {
            return 0f
        }
        return dy / stepPx
    }

    fun camera(view: View, fit: Fit): Camera {
        val dest = destination(fit, view)
        if (dest.width <= 0f || dest.height <= 0f) {
            return Camera(0.5f, 0.5f, 0f)
        }
        return Camera(
            x = (fit.viewWidth / 2f - dest.left) / dest.width,
            y = (fit.viewHeight / 2f - dest.top) / dest.height,
            pictureWidth = dest.width,
        )
    }

    /** The view that shows [camera], as far as the size of the view allows. */
    fun view(camera: Camera, fit: Fit): View {
        if (fit.isEmpty || camera.pictureWidth <= 0f) {
            return View()
        }
        val scale = (camera.pictureWidth / fit.width).coerceIn(MIN_SCALE, maxScale(fit))
        return place(camera.x, camera.y, scale, 0.5f, 0.5f, fit)
    }

    /**
     * Keep the same part of the picture at the same size when the view changes
     * its size: the keyboard opens or the phone turns.
     */
    fun refit(view: View, from: Fit, to: Fit): View =
        if (view.scale <= FITTED || from.isEmpty) View() else view(camera(view, from), to)

    /** A view between two others; [t] goes from 0 to 1. */
    fun between(from: View, to: View, t: Float, fit: Fit): View {
        if (fit.isEmpty || t >= 1f) {
            return to
        }
        val a = camera(from, fit)
        val b = camera(to, fit)
        // Equal steps of the zoom factor look like an even movement.
        val width = a.pictureWidth * (b.pictureWidth / a.pictureWidth).pow(t)
        // The centre follows the size, or the target would swing sideways.
        val part = if (abs(b.pictureWidth - a.pictureWidth) < 1f) {
            t
        } else {
            (1f / a.pictureWidth - 1f / width) / (1f / a.pictureWidth - 1f / b.pictureWidth)
        }
        return view(Camera(a.x + (b.x - a.x) * part, a.y + (b.y - a.y) * part, width), fit)
    }

    /** Put a picture point at a part of the view (0..1 from its top left). */
    private fun place(x: Float, y: Float, scale: Float, atX: Float, atY: Float, fit: Fit): View =
        clamp(
            View(
                scale,
                fit.viewWidth * atX - fit.left - x * fit.width * scale,
                fit.viewHeight * atY - fit.top - y * fit.height * scale,
            ),
            fit,
        )

    /**
     * Zoom so that a line of text at [spot] is [linePx] pixels high, and show
     * it. A view that is already readable keeps its zoom, and does not move
     * while the spot is well inside it.
     */
    fun focus(view: View, fit: Fit, spot: Spot, linePx: Float): View {
        if (fit.isEmpty || !spot.x.isFinite() || !spot.y.isFinite()) {
            return view
        }
        val known = spot.height in 0.006f..0.12f
        val line = if (known) spot.height else USUAL_LINE
        val middle = if (known) spot.y + spot.height / 2f else spot.y
        val wanted = (linePx / (line * fit.height)).coerceIn(MIN_SCALE, maxScale(fit))
        if (view.scale >= wanted * 0.75f) {
            return follow(view, fit, if (known) spot else spot.copy(height = 0f))
        }
        return place(spot.x, middle, wanted, ANCHOR_X, ANCHOR_Y, fit)
    }

    /**
     * Move the view only when [spot] leaves its inner part, and then far enough
     * that the next letters do not move it again.
     */
    fun follow(view: View, fit: Fit, spot: Spot): View {
        if (fit.isEmpty || !spot.x.isFinite() || !spot.y.isFinite() || !spot.height.isFinite()) {
            return view
        }
        val dest = destination(fit, view)
        val middle = spot.y + spot.height / 2f
        val atX = (dest.left + spot.x * dest.width) / fit.viewWidth
        val atY = (dest.top + middle * dest.height) / fit.viewHeight
        val insideX = atX in 0.08f..0.85f
        val insideY = atY in 0.15f..0.80f
        if (insideX && insideY) {
            return view
        }
        return place(
            spot.x,
            middle,
            view.scale,
            if (insideX) atX else ANCHOR_X,
            if (insideY) atY else ANCHOR_Y,
            fit,
        )
    }
}
