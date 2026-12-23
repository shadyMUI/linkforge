package com.linkforge.app.pc

import androidx.compose.animation.core.FastOutSlowInEasing
import androidx.compose.animation.core.animate
import androidx.compose.animation.core.tween
import androidx.compose.runtime.Stable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue

/**
 * What the screen shows of the PC picture, now.
 *
 * It keeps the same part of the picture in sight when the keyboard opens or the
 * phone turns, and keeps the line of text visible while the view follows it.
 */
@Stable
class PcViewport {
    var fit by mutableStateOf(PcViewMath.Fit(0f, 0f, 0f, 0f))
        private set

    var view by mutableStateOf(PcViewMath.View())
        private set

    /** Line of text that must stay in sight, while the view follows it. */
    private var line: PcViewMath.Spot? = null

    /** Height in pixels that makes a line of text easy to read. */
    private var linePx = 0f

    private var width = 0f
    private var height = 0f
    private var pictureWidth = 0f
    private var pictureHeight = 0f
    private var gliding = false

    val zoomed: Boolean get() = view.scale > PcViewMath.FITTED

    /** The view got a new size. */
    fun resize(newWidth: Float, newHeight: Float) {
        width = newWidth
        height = newHeight
        refresh()
    }

    /** The pictures have a new size. */
    fun pictureSize(newWidth: Float, newHeight: Float) {
        pictureWidth = newWidth
        pictureHeight = newHeight
        refresh()
    }

    private fun refresh() {
        val next = PcViewMath.fit(width, height, pictureWidth, pictureHeight)
        if (next == fit || next.isEmpty) {
            return
        }
        val kept = PcViewMath.refit(view, fit, next)
        fit = next
        val shown = line
        // A running glide aims again with every step.
        view = if (shown != null && !gliding) PcViewMath.focus(kept, next, shown, linePx) else kept
    }

    /** A gesture or a button changed the view: it no longer follows the text. */
    fun show(next: PcViewMath.View) {
        line = null
        view = next
    }

    /** Forget the text, and leave the view where it is. */
    fun letGo() {
        line = null
    }

    fun camera(): PcViewMath.Camera? = if (zoomed) PcViewMath.camera(view, fit) else null

    /** Zoom to a line of text and keep it in sight. */
    suspend fun focusOn(spot: PcViewMath.Spot, readablePx: Float) {
        line = spot
        linePx = readablePx
        glide { from, now -> PcViewMath.focus(from, now, spot, readablePx) }
    }

    /** Keep a line of text in sight without changing the zoom. */
    suspend fun followTo(spot: PcViewMath.Spot) {
        if (line != null) {
            line = spot
        }
        if (PcViewMath.follow(view, fit, spot) != view) {
            glide { from, now -> PcViewMath.follow(from, now, spot) }
        }
    }

    /** Go back to an earlier view; null is the whole picture. */
    suspend fun returnTo(camera: PcViewMath.Camera?) {
        line = null
        glide { _, now -> if (camera == null) PcViewMath.View() else PcViewMath.view(camera, now) }
    }

    /**
     * Move to a goal in a moment. The keyboard slides in at the same time and
     * changes the size of the view, so both ends are worked out every step.
     */
    private suspend fun glide(goal: (PcViewMath.View, PcViewMath.Fit) -> PcViewMath.View) {
        if (fit.isEmpty) {
            return
        }
        val start = PcViewMath.camera(view, fit)
        gliding = true
        try {
            animate(0f, 1f, animationSpec = tween(GLIDE_MS, easing = FastOutSlowInEasing)) { t, _ ->
                val from = PcViewMath.view(start, fit)
                view = PcViewMath.between(from, goal(from, fit), t, fit)
            }
        } finally {
            gliding = false
        }
    }

    private companion object {
        const val GLIDE_MS = 240
    }
}
