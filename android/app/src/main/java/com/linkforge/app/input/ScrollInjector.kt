package com.linkforge.app.input

import android.accessibilityservice.AccessibilityService
import android.accessibilityservice.GestureDescription
import android.accessibilityservice.GestureDescription.StrokeDescription
import android.graphics.Path
import android.os.Handler
import android.util.Log
import android.view.ViewConfiguration

/**
 * Scrolls with one virtual finger that stays down while the wheel moves.
 *
 * Android cancels a gesture when another one starts, so one segment runs at a
 * time and the steps that arrive meanwhile go into the next one. When the wheel
 * stops, the finger is cancelled, not lifted: an app then never takes the
 * movement for a click and the content does not slide on by itself.
 *
 * Every method must run on [handler]'s thread.
 */
internal class ScrollInjector(
    private val service: AccessibilityService,
    private val handler: Handler,
) {
    private var plan: ScrollPlan? = null
    private var stroke: StrokeDescription? = null
    private var inFlight = false
    private var generation = 0
    private val idle = Runnable { onIdle() }

    /** Move the content by `dx`/`dy` screen pixels under `(x, y)`. */
    fun scroll(x: Float, y: Float, dx: Float, dy: Float) {
        // The plan ends with the scroll, so a rotated screen gets a new one.
        val current = plan ?: newPlan().also { plan = it }
        current.add(x, y, dx, dy)
        handler.removeCallbacks(idle)
        handler.postDelayed(idle, IDLE_MS)
        flush()
    }

    /** Stop now, for example because a real click starts. */
    fun stop() {
        handler.removeCallbacks(idle)
        val open = inFlight || plan?.down == true
        generation++
        inFlight = false
        plan = null
        if (open) {
            cancelFinger()
        }
        stroke = null
    }

    private fun newPlan(): ScrollPlan {
        val metrics = service.resources.displayMetrics
        return ScrollPlan(
            width = metrics.widthPixels.toFloat(),
            height = metrics.heightPixels.toFloat(),
            slop = ViewConfiguration.get(service).scaledTouchSlop + 1f,
            margin = EDGE_MARGIN_DP * metrics.density,
        )
    }

    private fun onIdle() {
        if (inFlight) {
            handler.postDelayed(idle, IDLE_MS)
            return
        }
        stop()
    }

    private fun flush() {
        if (inFlight) {
            return
        }
        val plan = plan ?: return
        when (val step = plan.next()) {
            null -> Unit
            is ScrollPlan.Step.Begin -> {
                Log.d(TAG, "scroll begins at ${step.fromX},${step.fromY}")
                val duration =
                    ScrollPlan.durationMs(step.fromX, step.fromY, step.toX, step.toY)
                val path = line(step.fromX, step.fromY, step.toX, step.toY)
                dispatch(StrokeDescription(path, 0, duration, true))
            }
            is ScrollPlan.Step.Move -> {
                val duration =
                    ScrollPlan.durationMs(step.fromX, step.fromY, step.toX, step.toY)
                val path = line(step.fromX, step.fromY, step.toX, step.toY)
                stroke?.let { dispatch(it.continueStroke(path, 0, duration, true)) }
            }
            ScrollPlan.Step.Lift -> {
                cancelFinger()
                flush()
            }
        }
    }

    private fun dispatch(next: StrokeDescription) {
        val owner = generation
        inFlight = true
        stroke = next
        val accepted = service.dispatchGesture(
            GestureDescription.Builder().addStroke(next).build(),
            object : AccessibilityService.GestureResultCallback() {
                override fun onCompleted(gestureDescription: GestureDescription?) {
                    if (owner == generation) {
                        inFlight = false
                        flush()
                    }
                }

                override fun onCancelled(gestureDescription: GestureDescription?) {
                    // A real touch on the phone took over.
                    if (owner == generation) {
                        Log.d(TAG, "scroll cancelled")
                        forget()
                    }
                }
            },
            handler,
        )
        if (!accepted) {
            Log.w(TAG, "scroll rejected")
            forget()
        }
    }

    private fun forget() {
        inFlight = false
        stroke = null
        plan?.reset()
    }

    /**
     * Cancel the finger on the screen.
     *
     * Android has no call for this. It does cancel the open gesture when a
     * segment claims to continue a stroke that was never sent, and it sends no
     * new touch for that segment.
     */
    private fun cancelFinger() {
        val path = line(0f, 0f, 0f, 0f)
        val unknown = StrokeDescription(path, 0, 1, true).continueStroke(path, 0, 1, false)
        service.dispatchGesture(
            GestureDescription.Builder().addStroke(unknown).build(),
            null,
            null,
        )
        stroke = null
    }

    private fun line(fromX: Float, fromY: Float, toX: Float, toY: Float) = Path().apply {
        moveTo(fromX, fromY)
        lineTo(toX, toY)
    }

    private companion object {
        const val TAG = "LinkForgeGesture"

        /** The wheel has stopped when no step arrives for this long. */
        const val IDLE_MS = 150L

        /** A finger that starts closer to an edge can open a system gesture. */
        const val EDGE_MARGIN_DP = 48f
    }
}
