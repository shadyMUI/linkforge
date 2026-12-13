package com.linkforge.app.input

import android.accessibilityservice.AccessibilityService
import android.accessibilityservice.GestureDescription
import android.accessibilityservice.GestureDescription.StrokeDescription
import android.graphics.Path
import android.graphics.PointF
import android.os.Handler
import android.util.Log

/**
 * Turns desktop touch packets into accessibility gestures.
 *
 * One packet carries all fingers. A down starts one held stroke per finger,
 * each move continues every stroke in one gesture, and an up ends them
 * together. That is how a two-finger pinch and a two-finger drag reach
 * Android, which has no direct MotionEvent injection for an accessibility
 * service.
 *
 * Android cancels a gesture when a new one is dispatched before it completes,
 * so only one segment is in flight; moves that arrive meanwhile are batched
 * into the next segment. Segment durations follow the desktop event times, so
 * a fast flick stays a fling on the phone.
 *
 * Every method must run on [handler]'s thread.
 */
class GestureInjector(
    private val service: AccessibilityService,
    private val handler: Handler,
) {

    private class Held(
        val id: Int,
        var stroke: StrokeDescription,
        var last: PointF,
    )

    private val held = LinkedHashMap<Int, Held>()
    private val targets = HashMap<Int, PointF>()
    private var pendingNext: Map<Int, Held>? = null
    private var batchTimeMs = 0L
    private var lastTimeMs = 0L
    private var pendingTimeMs = 0L
    private var inFlight = false
    private var generation = 0
    private var upRequested = false

    private var scrollAnchor = PointF()
    private var scrollDx = 0f
    private var scrollDy = 0f

    /** Last reported position of each finger in a multi-finger pinch. */
    private val pinchLast = HashMap<Int, PointF>()

    /** Route one packet. [points] holds every finger in encoder pixels. */
    fun touch(action: Int, points: List<TouchPoint>, timeMs: Long) {
        Log.d(TAG, "inject action=$action fingers=${points.size}")
        if (points.size > 1) {
            pinchStep(action, points)
            return
        }
        when (action) {
            ACTION_DOWN -> down(points, timeMs)
            ACTION_MOVE -> move(points, timeMs)
            ACTION_UP -> up(points, timeMs)
            else -> cancel()
        }
    }

    /**
     * Two-finger pinch as one complete gesture per wheel step.
     *
     * Continued multi-stroke gestures were cancelled by Android on the test
     * phone, so each step presses both fingers, moves them to the new
     * distance, and lifts them. The next step starts where the last one ended.
     */
    private fun pinchStep(action: Int, points: List<TouchPoint>) {
        if (action == ACTION_DOWN) {
            pinchLast.clear()
            for (point in points) {
                pinchLast[point.id] = PointF(point.x, point.y)
            }
            return
        }
        if (action != ACTION_MOVE) {
            pinchLast.clear()
            return
        }
        if (inFlight) {
            return
        }
        if (pinchLast.isEmpty()) {
            for (point in points) {
                pinchLast[point.id] = PointF(point.x, point.y)
            }
            return
        }
        if (points.size >= 2) {
            val span = kotlin.math.hypot(
                (points[1].x - points[0].x).toDouble(),
                (points[1].y - points[0].y).toDouble(),
            )
            Log.d(
                TAG,
                "pinch step ${points[0].x},${points[0].y} -> ${points[1].x},${points[1].y} span=${span.toInt()}",
            )
        }
        val strokes = ArrayList<StrokeDescription>(points.size)
        val next = HashMap<Int, PointF>(points.size)
        for (point in points) {
            val start = pinchLast[point.id] ?: PointF(point.x, point.y)
            val path = Path().apply {
                moveTo(start.x, start.y)
                lineTo(point.x, point.y)
            }
            strokes.add(StrokeDescription(path, 0, PINCH_STEP_MS, false))
            next[point.id] = PointF(point.x, point.y)
        }
        pinchLast.clear()
        pinchLast.putAll(next)
        dispatch(strokes, emptyMap(), finishing = true)
    }

    private fun down(points: List<TouchPoint>, timeMs: Long) {
        reset()
        if (points.isEmpty()) {
            return
        }
        val started = LinkedHashMap<Int, Held>(points.size)
        val strokes = ArrayList<StrokeDescription>(points.size)
        for (point in points) {
            val path = Path().apply {
                moveTo(point.x, point.y)
                lineTo(point.x, point.y)
            }
            val stroke = StrokeDescription(path, 0, MIN_SEGMENT_MS, true)
            started[point.id] = Held(point.id, stroke, PointF(point.x, point.y))
            strokes.add(stroke)
        }
        lastTimeMs = timeMs
        batchTimeMs = timeMs
        if (!dispatch(strokes, started, finishing = false)) {
            return
        }
        held.clear()
        held.putAll(started)
    }

    private fun move(points: List<TouchPoint>, timeMs: Long) {
        if (held.isEmpty()) {
            return
        }
        for (point in points) {
            if (held.containsKey(point.id)) {
                targets[point.id] = PointF(point.x, point.y)
            }
        }
        pendingTimeMs = timeMs
        flush()
    }

    private fun up(points: List<TouchPoint>, timeMs: Long) {
        if (held.isEmpty()) {
            reset()
            return
        }
        for (point in points) {
            if (held.containsKey(point.id)) {
                targets[point.id] = PointF(point.x, point.y)
            }
        }
        pendingTimeMs = timeMs
        upRequested = true
        flush()
    }

    /** Lift every held finger where it is, and drop queued moves and scrolls. */
    fun cancel() {
        if (held.isEmpty()) {
            reset()
            return
        }
        targets.clear()
        pendingTimeMs = maxOf(pendingTimeMs, lastTimeMs)
        upRequested = true
        scrollDx = 0f
        scrollDy = 0f
        flush()
    }

    /**
     * Move the content by `dx`/`dy` screen pixels with a short swipe at
     * `(x, y)`. Wheel steps that arrive during a swipe are merged.
     */
    fun scroll(x: Float, y: Float, dx: Float, dy: Float) {
        if (held.isNotEmpty()) {
            return
        }
        scrollAnchor = PointF(x, y)
        scrollDx += dx
        scrollDy += dy
        flushScroll()
    }

    private fun flush() {
        if (inFlight || held.isEmpty()) {
            return
        }
        if (targets.isEmpty() && !upRequested) {
            return
        }
        val duration = (pendingTimeMs - lastTimeMs).coerceIn(MIN_SEGMENT_MS, MAX_SEGMENT_MS)
        val finishing = upRequested
        val next = LinkedHashMap<Int, Held>(held.size)
        val strokes = ArrayList<StrokeDescription>(held.size)
        for (item in held.values) {
            val target = targets[item.id] ?: item.last
            val path = Path().apply {
                moveTo(item.last.x, item.last.y)
                lineTo(target.x, target.y)
            }
            // continueStroke consumes the old stroke; every active finger must
            // continue in the same gesture or Android drops the gesture.
            val stroke = item.stroke.continueStroke(path, 0, duration, !finishing)
            next[item.id] = Held(item.id, stroke, target)
            strokes.add(stroke)
        }
        batchTimeMs = pendingTimeMs
        targets.clear()
        upRequested = false
        if (!dispatch(strokes, next, finishing)) {
            held.clear()
        }
    }

    private fun flushScroll() {
        if (held.isNotEmpty() || (scrollDx == 0f && scrollDy == 0f)) {
            return
        }
        val bounds = service.resources.displayMetrics
        val endX = (scrollAnchor.x + scrollDx).coerceIn(0f, bounds.widthPixels - 1f)
        val endY = (scrollAnchor.y + scrollDy).coerceIn(0f, bounds.heightPixels - 1f)
        scrollDx = 0f
        scrollDy = 0f
        val path = Path().apply {
            moveTo(scrollAnchor.x, scrollAnchor.y)
            lineTo(endX, endY)
        }
        dispatch(
            listOf(StrokeDescription(path, 0, SCROLL_SWIPE_MS, false)),
            emptyMap(),
            finishing = true,
        )
    }

    private fun dispatch(
        strokes: List<StrokeDescription>,
        next: Map<Int, Held>,
        finishing: Boolean,
    ): Boolean {
        val builder = GestureDescription.Builder()
        for (stroke in strokes) {
            builder.addStroke(stroke)
        }
        val gesture = builder.build()
        val owner = generation
        inFlight = true
        pendingNext = next
        val accepted = service.dispatchGesture(
            gesture,
            object : AccessibilityService.GestureResultCallback() {
                override fun onCompleted(gestureDescription: GestureDescription?) {
                    if (owner != generation) {
                        return
                    }
                    inFlight = false
                    val completed = pendingNext
                    pendingNext = null
                    lastTimeMs = batchTimeMs
                    if (finishing) {
                        held.clear()
                    } else if (completed != null) {
                        held.clear()
                        held.putAll(completed)
                    }
                    flush()
                    flushScroll()
                }

                override fun onCancelled(gestureDescription: GestureDescription?) {
                    if (owner != generation) {
                        return
                    }
                    // Another gesture (for example a real touch) broke the
                    // chain; a continued stroke cannot resume after that.
                    Log.d(TAG, "gesture cancelled")
                    inFlight = false
                    pendingNext = null
                    held.clear()
                    targets.clear()
                    upRequested = false
                }
            },
            handler,
        )
        if (!accepted) {
            Log.w(TAG, "gesture rejected")
            inFlight = false
            pendingNext = null
            return false
        }
        return true
    }

    private fun reset() {
        generation++
        inFlight = false
        pendingNext = null
        held.clear()
        targets.clear()
        pinchLast.clear()
        upRequested = false
        scrollDx = 0f
        scrollDy = 0f
    }

    private companion object {
        const val TAG = "LinkForgeGesture"
        const val ACTION_DOWN = 0
        const val ACTION_UP = 1
        const val ACTION_MOVE = 2
        const val MIN_SEGMENT_MS = 1L
        const val MAX_SEGMENT_MS = 200L
        const val SCROLL_SWIPE_MS = 120L
        const val PINCH_STEP_MS = 450L
    }
}
