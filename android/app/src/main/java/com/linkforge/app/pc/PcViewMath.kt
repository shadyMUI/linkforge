package com.linkforge.app.pc

/**
 * Geometry for showing the PC picture with zoom and pan.
 *
 * All lengths are pixels. The picture is first fitted inside the view without
 * cropping; zoom and pan are then applied on top. The class has no Android
 * types, so it can be unit tested on the JVM.
 */
object PcViewMath {
    /** Where the PC picture is drawn inside the view at scale 1. */
    data class Fit(val left: Float, val top: Float, val width: Float, val height: Float)

    /** Zoom and pan; offsets are relative to the fitted rectangle's corner. */
    data class View(val scale: Float = 1f, val offsetX: Float = 0f, val offsetY: Float = 0f)

    const val MIN_SCALE = 1f
    const val MAX_SCALE = 6f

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

    /** Keep the zoom in range and the picture inside the fitted area. */
    fun clamp(view: View, fit: Fit): View {
        if (!view.scale.isFinite() || !view.offsetX.isFinite() || !view.offsetY.isFinite()) {
            return View()
        }
        val scale = view.scale.coerceIn(MIN_SCALE, MAX_SCALE)
        if (scale <= 1f || fit.width <= 0f || fit.height <= 0f) {
            return View(scale, 0f, 0f)
        }
        val minX = fit.width * (1f - scale)
        val minY = fit.height * (1f - scale)
        return View(
            scale,
            view.offsetX.coerceIn(minX, 0f),
            view.offsetY.coerceIn(minY, 0f),
        )
    }

    /** Change the zoom by [factor], keeping the point under the focus still. */
    fun zoom(view: View, fit: Fit, factor: Float, focusX: Float, focusY: Float): View {
        if (fit.width <= 0f || fit.height <= 0f || !factor.isFinite() || factor <= 0f) {
            return view
        }
        val next = (view.scale * factor).coerceIn(MIN_SCALE, MAX_SCALE)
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
}
