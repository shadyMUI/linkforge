package com.linkforge.app.mirror

import android.app.NotificationChannel
import android.app.NotificationManager
import android.app.PendingIntent
import android.content.Context
import android.content.Intent
import android.graphics.PointF
import android.hardware.display.DisplayManager
import android.media.projection.MediaProjectionManager
import android.os.Handler
import android.os.Looper
import android.util.DisplayMetrics
import android.util.Log
import android.view.Display
import androidx.core.app.NotificationCompat
import androidx.core.app.NotificationManagerCompat
import com.linkforge.app.R
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.SupervisorJob
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.asStateFlow
import kotlinx.coroutines.launch
import java.util.UUID
import uniffi.linkforge_core.DisplayReply
import uniffi.linkforge_core.DisplayRequest
import uniffi.linkforge_core.EncoderStatsReport
import uniffi.linkforge_core.SessionHandle

/**
 * Base and Pro Mode screen mirroring.
 *
 * Base flow: the desktop sends `DisplaySessionRequest` → [onDisplayRequested]
 * shows Android's screen-capture dialog through [ProjectionConsentActivity] →
 * the activity starts the session service with the consent → the service
 * promotes itself to the `mediaProjection` type and calls [startCapture] → the
 * phone answers the request and [ScreenEncoder] streams the screen.
 *
 * Pro flow: the request carries the shell token → [ProMirror] connects to the
 * UID 2000 shell socket → the shell virtual display is encoded and forwarded
 * into the same video stream. Android asks for consent only in Base Mode.
 */
class MirrorController(context: Context) {

    private val appContext = context.applicationContext
    private val scope = CoroutineScope(SupervisorJob() + Dispatchers.IO)

    private data class Pending(
        val session: SessionHandle,
        val msgId: UInt,
        val request: DisplayRequest,
    )

    @Volatile
    private var pending: Pending? = null

    @Volatile
    private var encoder: ScreenEncoder? = null

    @Volatile
    private var pro: ProMirror? = null

    /** Invalidates callbacks from an older Pro session. */
    private var proGeneration = 0

    @Volatile
    private var displaySessionId: String? = null

    /**
     * The running session's encoder size and the live screen size. The
     * virtual display mirrors the screen scaled to fit the encoder frame and
     * centred, so a rotated screen shows with black bars.
     */
    private data class Mapping(
        val encoderWidth: Int,
        val encoderHeight: Int,
        val screenWidth: Int,
        val screenHeight: Int,
    ) {
        val scale: Float
            get() = minOf(
                encoderWidth.toFloat() / screenWidth,
                encoderHeight.toFloat() / screenHeight,
            )
    }

    @Volatile
    private var mapping: Mapping? = null

    /** Capture limits chosen for this session; they survive rotation. */
    private data class CapturePlan(val dpi: Int, val maxLongSide: Int)

    @Volatile
    private var plan: CapturePlan? = null

    private val displays = appContext.getSystemService(DisplayManager::class.java)

    /** Keeps [mapping] in step with rotation while a session runs. */
    private val displayListener = object : DisplayManager.DisplayListener {
        override fun onDisplayChanged(displayId: Int) {
            if (displayId != Display.DEFAULT_DISPLAY) {
                return
            }
            val limits = plan ?: return
            val metrics = realMetrics()
            val size = captureSizeFor(
                metrics.widthPixels,
                metrics.heightPixels,
                limits.dpi,
                limits.maxLongSide,
            )
            // Resize the encoder to the new orientation; the stream then sends
            // a fresh VIDEO_CONFIG and the desktop window reshapes.
            mapping = Mapping(size.width, size.height, size.screenWidth, size.screenHeight)
            encoder?.resize(size.width, size.height)
            Log.i(TAG, "screen rotated: encoder ${size.width}x${size.height}")
        }

        override fun onDisplayAdded(displayId: Int) = Unit

        override fun onDisplayRemoved(displayId: Int) = Unit
    }

    private val _active = MutableStateFlow(false)

    /** True while the screen is being captured. */
    val active: StateFlow<Boolean> = _active.asStateFlow()

    /** The desktop asked for the screen. Ask the user for consent. */
    fun onDisplayRequested(session: SessionHandle, msgId: UInt, request: DisplayRequest) {
        stop("a new display session replaced this one")
        pending?.let { refuse(it, "a newer request replaced this one") }
        pending = Pending(session, msgId, request)
        Log.i(TAG, "display requested: ${request.maxFps} fps, ${request.bitrateKbps} kbit/s")
        if (request.preferPromptFree && isShellToken(request.shellToken)) {
            startPro(session, msgId, request)
            return
        }
        showConsentNotification()
        val intent = Intent(appContext, ProjectionConsentActivity::class.java)
            .addFlags(Intent.FLAG_ACTIVITY_NEW_TASK or Intent.FLAG_ACTIVITY_NO_ANIMATION)
        try {
            // Works while the app is on screen. From the background Android
            // may block it; the notification is the fallback.
            appContext.startActivity(intent)
        } catch (error: RuntimeException) {
            Log.i(TAG, "consent activity not started; waiting for the notification", error)
        }
    }

    /** The user refused, or the dialog was closed. */
    fun onConsentDenied() {
        cancelConsentNotification()
        val request = pending ?: return
        pending = null
        refuse(request, "Screen capture was not allowed on the phone.")
    }

    /**
     * Called by the session service after it holds the `mediaProjection`
     * foreground type. Returns false if there is no request to serve.
     */
    fun startCapture(resultCode: Int, data: Intent): Boolean {
        cancelConsentNotification()
        val request = pending ?: return false
        pending = null
        val manager = appContext.getSystemService(MediaProjectionManager::class.java)
        val projection = manager.getMediaProjection(resultCode, data)
        if (projection == null) {
            refuse(request, "Android did not start screen capture.")
            return false
        }
        val size = captureSize(request.request)
        val fps = request.request.maxFps.toInt().takeIf { it > 0 }?.coerceIn(MIN_FPS, MAX_FPS)
            ?: MAX_FPS
        val bitrate = request.request.bitrateKbps.toInt().takeIf { it > 0 }
            ?.coerceIn(MIN_BITRATE_KBPS, MAX_BITRATE_KBPS)
            ?: DEFAULT_BITRATE_KBPS
        val sessionId = UUID.randomUUID().toString()
        val session = request.session
        val created = try {
            ScreenEncoder(
                session,
                projection,
                size.width,
                size.height,
                size.dpi,
                fps,
                bitrate,
                onStats = { stats -> reportStats(session, sessionId, stats) },
                onStopped = { reason -> onEncoderStopped(sessionId, reason) },
            ).also { it.start() }
        } catch (error: Exception) {
            Log.e(TAG, "encoder start failed", error)
            projection.stop()
            refuse(request, "The phone could not start the video encoder: ${error.message}")
            return false
        }
        encoder = created
        displaySessionId = sessionId
        plan = CapturePlan(size.dpi, size.maxLongSide)
        mapping = Mapping(size.width, size.height, size.screenWidth, size.screenHeight)
        displays.registerDisplayListener(displayListener, Handler(Looper.getMainLooper()))
        _active.value = true
        scope.launch {
            try {
                request.session.replyDisplay(
                    request.msgId,
                    DisplayReply(
                        sessionId,
                        size.width.toUInt(),
                        size.height.toUInt(),
                        fps.toUInt(),
                        null,
                    ),
                )
            } catch (error: Exception) {
                Log.e(TAG, "display reply failed", error)
                created.stop("the reply could not be sent")
            }
        }
        return true
    }

    /** Start the shell-backed path without Android's screen-capture dialog. */
    private fun startPro(session: SessionHandle, msgId: UInt, request: DisplayRequest) {
        val sessionId = UUID.randomUUID().toString()
        val generation = ++proGeneration
        val mirror = ProMirror(
            session = session,
            request = request,
            sessionId = sessionId,
            onReady = { width, height, fps -> onProReady(sessionId, width, height, fps) },
            onStats = { stats -> reportStats(session, sessionId, stats) },
            onStopped = { reason -> onProStopped(generation, reason) },
        )
        pro = mirror
        Log.i(TAG, "display requested: Pro path with the shell token")
        mirror.start()
    }

    /** The shell created its display; answer the desktop and open the stream. */
    private fun onProReady(sessionId: String, width: Int, height: Int, fps: Int) {
        val request = pending ?: return
        pending = null
        plan = null
        val metrics = realMetrics()
        val encoderWidth = if (width > 0) width else metrics.widthPixels
        val encoderHeight = if (height > 0) height else metrics.heightPixels
        mapping = Mapping(
            encoderWidth,
            encoderHeight,
            metrics.widthPixels,
            metrics.heightPixels,
        )
        displaySessionId = sessionId
        _active.value = true
        scope.launch {
            try {
                request.session.replyDisplay(
                    request.msgId,
                    DisplayReply(
                        sessionId,
                        encoderWidth.toUInt(),
                        encoderHeight.toUInt(),
                        (if (fps > 0) fps else MAX_FPS).toUInt(),
                        null,
                    ),
                )
            } catch (error: Exception) {
                Log.e(TAG, "Pro display reply failed", error)
                stop("the display reply could not be sent")
            }
        }
    }

    private fun onProStopped(generation: Int, reason: String) {
        if (generation != proGeneration) {
            return
        }
        Log.i(TAG, "Pro capture stopped: $reason")
        proGeneration++
        pro = null
        mapping = null
        displaySessionId = null
        _active.value = false
        if (pending == null) {
            return
        }
        // The shell path failed (stale token, no USB server). Do not refuse:
        // ask the user for Android's screen-capture consent instead.
        Log.i(TAG, "Pro path failed; falling back to Base Mode consent")
        showConsentNotification()
        try {
            appContext.startActivity(
                Intent(appContext, ProjectionConsentActivity::class.java)
                    .addFlags(Intent.FLAG_ACTIVITY_NEW_TASK or Intent.FLAG_ACTIVITY_NO_ANIMATION),
            )
        } catch (error: RuntimeException) {
            Log.i(TAG, "consent activity not started; waiting for the notification", error)
        }
    }

    private fun isShellToken(token: String): Boolean =
        token.length == 64 && token.all { it.isDigit() || it.lowercaseChar() in 'a'..'f' }

    /**
     * Screen pixels for a point in encoder pixels, or null when no session
     * runs. Input is only accepted while the screen is shared.
     *
     * A point outside the phone screen gives null too, unless [clamp] is set:
     * a finger that is already down may leave the picture, and the phone still
     * needs its moves and its release.
     */
    fun toScreen(x: Float, y: Float, clamp: Boolean = false): PointF? {
        val current = mapping ?: return null
        val scale = current.scale
        val offsetX = (current.encoderWidth - current.screenWidth * scale) / 2f
        val offsetY = (current.encoderHeight - current.screenHeight * scale) / 2f
        val screenX = (x - offsetX) / scale
        val screenY = (y - offsetY) / scale
        if (clamp) {
            return PointF(
                screenX.coerceIn(0f, current.screenWidth - 1f),
                screenY.coerceIn(0f, current.screenHeight - 1f),
            )
        }
        // A point on the black bars is outside the phone screen.
        if (screenX < 0f || screenY < 0f ||
            screenX >= current.screenWidth || screenY >= current.screenHeight
        ) {
            return null
        }
        return PointF(screenX, screenY)
    }

    /** Screen pixels per encoder pixel, or null when no session runs. */
    fun screenScale(): Float? = mapping?.let { 1f / it.scale }

    /** The desktop ended the display session. */
    fun onDisplayEnded(sessionId: String, reason: String) {
        if (sessionId.isEmpty() || sessionId == displaySessionId) {
            stop(reason.ifBlank { "the desktop ended the session" })
        }
    }

    /** The desktop asks for a keyframe or a new bitrate. */
    fun onVideoAdapt(bitrateKbps: UInt, requestKeyframe: Boolean) {
        val proMirror = pro
        if (proMirror != null) {
            proMirror.adapt(
                bitrateKbps.toInt().coerceIn(MIN_BITRATE_KBPS, MAX_BITRATE_KBPS),
                requestKeyframe,
            )
            return
        }
        val current = encoder ?: return
        if (bitrateKbps > 0u) {
            current.setBitrate(bitrateKbps.toInt().coerceIn(MIN_BITRATE_KBPS, MAX_BITRATE_KBPS))
        }
        if (requestKeyframe) {
            current.requestKeyframe()
        }
    }

    /** Stop capturing. Safe to call when nothing runs. */
    fun stop(reason: String) {
        encoder?.stop(reason)
        val current = pro
        if (current == null) {
            return
        }
        proGeneration++
        pro = null
        current.stop(reason)
        mapping = null
        plan = null
        displaySessionId = null
        _active.value = false
        val request = pending
        pending = null
        if (request != null) {
            refuse(request, reason)
        }
    }

    /** The control session closed: drop everything tied to it. */
    fun onSessionClosed() {
        pending = null
        cancelConsentNotification()
        stop("the session ended")
    }

    private fun onEncoderStopped(sessionId: String, reason: String) {
        Log.i(TAG, "capture stopped: $reason")
        if (displaySessionId == sessionId) {
            displays.unregisterDisplayListener(displayListener)
            mapping = null
            plan = null
            encoder = null
            displaySessionId = null
            _active.value = false
        }
    }

    /** Send one second of encoder measurements to the desktop. */
    private fun reportStats(session: SessionHandle, sessionId: String, stats: EncoderStats) {
        scope.launch {
            try {
                session.sendVideoStats(
                    EncoderStatsReport(
                        sessionId,
                        stats.fps.toUInt(),
                        stats.bitrateKbps.toUInt(),
                        stats.droppedFrames.toUInt(),
                        stats.encodeLatencyMs.toUInt(),
                    ),
                )
            } catch (error: Exception) {
                Log.d(TAG, "video stats not sent", error)
            }
        }
    }

    private fun refuse(request: Pending, message: String) {
        scope.launch {
            try {
                request.session.replyDisplay(
                    request.msgId,
                    DisplayReply("", 0u, 0u, 0u, message),
                )
            } catch (error: Exception) {
                Log.d(TAG, "refusal not sent", error)
            }
        }
    }

    private data class CaptureSize(
        val width: Int,
        val height: Int,
        val dpi: Int,
        val screenWidth: Int,
        val screenHeight: Int,
        val maxLongSide: Int,
    )

    /** The real screen size, scaled so the long side fits [MAX_LONG_SIDE]. */
    private fun captureSize(request: DisplayRequest): CaptureSize {
        val metrics = realMetrics()
        val limit = maxOf(request.width.toInt(), request.height.toInt())
            .takeIf { it > 0 }
            ?.coerceAtMost(MAX_LONG_SIDE)
            ?: MAX_LONG_SIDE
        val dpi = request.dpi.toInt().takeIf { it > 0 } ?: metrics.densityDpi
        return captureSizeFor(metrics.widthPixels, metrics.heightPixels, dpi, limit)
    }

    private fun captureSizeFor(
        screenWidth: Int,
        screenHeight: Int,
        dpi: Int,
        maxLongSide: Int,
    ): CaptureSize {
        val longSide = maxOf(screenWidth, screenHeight)
        val scale = if (longSide > maxLongSide) maxLongSide.toDouble() / longSide else 1.0
        // Many hardware encoders need sizes that are a multiple of 16.
        val width = alignDown((screenWidth * scale).toInt())
        val height = alignDown((screenHeight * scale).toInt())
        return CaptureSize(width, height, dpi, screenWidth, screenHeight, maxLongSide)
    }

    private fun realMetrics(): DisplayMetrics {
        val metrics = DisplayMetrics()
        @Suppress("DEPRECATION")
        displays.getDisplay(Display.DEFAULT_DISPLAY).getRealMetrics(metrics)
        return metrics
    }

    private fun alignDown(value: Int): Int = maxOf(ALIGN, value / ALIGN * ALIGN)

    private fun showConsentNotification() {
        val manager = appContext.getSystemService(NotificationManager::class.java)
        manager.createNotificationChannel(
            NotificationChannel(
                CHANNEL_ID,
                appContext.getString(R.string.mirror_channel),
                NotificationManager.IMPORTANCE_HIGH,
            ),
        )
        val open = PendingIntent.getActivity(
            appContext,
            0,
            Intent(appContext, ProjectionConsentActivity::class.java)
                .addFlags(Intent.FLAG_ACTIVITY_NEW_TASK),
            PendingIntent.FLAG_UPDATE_CURRENT or PendingIntent.FLAG_IMMUTABLE,
        )
        val notification = NotificationCompat.Builder(appContext, CHANNEL_ID)
            .setSmallIcon(R.drawable.ic_notification)
            .setContentTitle(appContext.getString(R.string.mirror_request_title))
            .setContentText(appContext.getString(R.string.mirror_request_body))
            .setContentIntent(open)
            .setAutoCancel(true)
            .setPriority(NotificationCompat.PRIORITY_HIGH)
            .build()
        try {
            NotificationManagerCompat.from(appContext).notify(NOTIFICATION_ID, notification)
        } catch (error: SecurityException) {
            Log.i(TAG, "notification permission missing", error)
        }
    }

    private fun cancelConsentNotification() {
        NotificationManagerCompat.from(appContext).cancel(NOTIFICATION_ID)
    }

    private companion object {
        const val TAG = "LinkForgeMirror"
        const val CHANNEL_ID = "linkforge_mirror_request"
        const val NOTIFICATION_ID = 42
        const val MAX_LONG_SIDE = 1920
        const val ALIGN = 16
        const val MIN_FPS = 15
        const val MAX_FPS = 60
        const val MIN_BITRATE_KBPS = 1_000
        const val MAX_BITRATE_KBPS = 20_000
        const val DEFAULT_BITRATE_KBPS = 8_000
    }
}
