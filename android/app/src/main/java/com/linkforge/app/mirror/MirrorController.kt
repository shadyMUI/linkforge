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
import android.os.SystemClock
import android.util.DisplayMetrics
import android.util.Log
import android.view.Display
import androidx.core.app.NotificationCompat
import androidx.core.app.NotificationManagerCompat
import com.linkforge.app.R
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.SupervisorJob
import kotlinx.coroutines.delay
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.asStateFlow
import kotlinx.coroutines.launch
import java.util.UUID
import java.util.concurrent.ConcurrentHashMap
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
 * phone answers the request and [ScreenEncoder] streams the screen. Only one
 * Base session runs at a time.
 *
 * Pro flow: the request carries the shell token → [ProMirror] connects to the
 * UID 2000 shell socket → the shell virtual display is encoded and forwarded
 * into a video stream of its own. Each Pro window has its own [ProMirror] and
 * display session, so the full screen and several apps can run together.
 */
class MirrorController(context: Context) {

    private val appContext = context.applicationContext
    private val scope = CoroutineScope(SupervisorJob() + Dispatchers.IO)

    /** A Base request waiting for Android's screen-capture consent. */
    private data class Pending(
        val session: SessionHandle,
        val msgId: UInt,
        val request: DisplayRequest,
        val receivedAtMs: Long = SystemClock.elapsedRealtime(),
    ) {
        /** Time until the desktop is about to give up; negative when late. */
        fun remainingMs(): Long =
            receivedAtMs + REQUEST_LIFETIME_MS - SystemClock.elapsedRealtime()
    }

    private val pending = RequestSlot<Pending>()

    @Volatile
    private var encoder: ScreenEncoder? = null

    @Volatile
    private var baseSessionId: String? = null

    @Volatile
    private var baseTag: Int? = null

    @Volatile
    private var baseScreenOff = false

    /** Open Pro windows by display session id. */
    private val proMirrors = ConcurrentHashMap<String, ProMirror>()

    /** Display session tag (`crc16(session_id)`) → Pro display session id. */
    private val proByTag = ConcurrentHashMap<Int, String>()

    /** Pro requests whose display reply has not been sent yet. */
    private val unreplied = ConcurrentHashMap<String, Pending>()

    @Volatile
    private var screenOff = false

    /** Restores the Base screen-off overlay when Base stops. */
    @Volatile
    private var baseOverlayReset: (() -> Unit)? = null

    /**
     * The Base session's encoder size and the live screen size. The virtual
     * display mirrors the screen scaled to fit the encoder frame and centred,
     * so a rotated screen shows with black bars. Pro windows receive input in
     * their own display pixels and need no mapping.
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

    /** Capture limits chosen for the Base session; they survive rotation. */
    private data class CapturePlan(val dpi: Int, val maxLongSide: Int)

    @Volatile
    private var plan: CapturePlan? = null

    private val displays = appContext.getSystemService(DisplayManager::class.java)

    /** Keeps the Base [mapping] in step with rotation while a session runs. */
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

    /** True while any screen is being captured. */
    val active: StateFlow<Boolean> = _active.asStateFlow()

    /** Register the callback that removes the Base screen-off overlay. */
    fun setBaseOverlayReset(block: () -> Unit) {
        baseOverlayReset = block
    }

    /** The desktop asked for a screen or an app window. */
    fun onDisplayRequested(session: SessionHandle, msgId: UInt, request: DisplayRequest) {
        // Only the Pro path can serve a single app or several displays.
        if (request.appPackage.isNotEmpty() && !(request.preferPromptFree && isShellToken(request.shellToken))) {
            scope.launch {
                try {
                    session.replyDisplay(
                        msgId,
                        DisplayReply("", 0u, 0u, 0u, "Pro Mode is needed for app windows on the phone."),
                    )
                } catch (error: Exception) {
                    Log.d(TAG, "refusal not sent", error)
                }
            }
            return
        }
        if (request.preferPromptFree && isShellToken(request.shellToken)) {
            startPro(session, msgId, request)
            return
        }
        // Base Mode runs one full-screen capture at a time; Pro windows stay.
        stopBase("a new display session replaced this one")
        Log.i(TAG, "display requested: ${request.maxFps} fps, ${request.bitrateKbps} kbit/s")
        askForConsent(Pending(session, msgId, request))
    }

    /** Ask the user to share the screen, until the desktop stops waiting. */
    private fun askForConsent(request: Pending) {
        pending.put(request)?.let { refuse(it, "a newer request replaced this one") }
        showConsentNotification()
        startConsentActivity()
        scope.launch {
            delay(request.remainingMs().coerceAtLeast(0L))
            if (pending.remove(request)) {
                Log.i(TAG, "display request expired without an answer")
                cancelConsentNotification()
                refuse(request, EXPIRED)
            }
        }
    }

    private fun startConsentActivity() {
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

    /** The user refused the Base consent, or the dialog was closed. */
    fun onConsentDenied() {
        cancelConsentNotification()
        val request = pending.take() ?: return
        refuse(request, "Screen capture was not allowed on the phone.")
    }

    /**
     * Called by the session service after it holds the `mediaProjection`
     * foreground type. Returns false if there is no request to serve.
     */
    fun startCapture(resultCode: Int, data: Intent): Boolean {
        cancelConsentNotification()
        val request = pending.take() ?: return false
        if (request.remainingMs() <= 0) {
            // The timer can be late while the phone sleeps. No window waits
            // for this capture any more.
            refuse(request, EXPIRED)
            return false
        }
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
        stopBase("a new display session replaced this one")
        encoder = created
        baseSessionId = sessionId
        baseTag = crc16(sessionId)
        baseScreenOff = false
        plan = CapturePlan(size.dpi, size.maxLongSide)
        mapping = Mapping(size.width, size.height, size.screenWidth, size.screenHeight)
        displays.registerDisplayListener(displayListener, Handler(Looper.getMainLooper()))
        updateActive()
        scope.launch {
            try {
                session.replyDisplay(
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

    /** Start one shell-backed window without Android's capture dialog. */
    private fun startPro(session: SessionHandle, msgId: UInt, request: DisplayRequest) {
        val sessionId = UUID.randomUUID().toString()
        val tag = crc16(sessionId)
        val requestPending = Pending(session, msgId, request)
        val mirror = ProMirror(
            session = session,
            request = request,
            sessionId = sessionId,
            onReady = { width, height, fps ->
                onProReady(requestPending, sessionId, width, height, fps)
            },
            onStats = { stats -> reportStats(session, sessionId, stats) },
            onStopped = { reason -> onProStopped(sessionId, reason) },
        )
        unreplied[sessionId] = requestPending
        proByTag[tag] = sessionId
        proMirrors[sessionId] = mirror
        updateActive()
        Log.i(TAG, "display requested: Pro path for '${request.appPackage.ifEmpty { "screen" }}'")
        mirror.start()
    }

    /** The shell created its display; answer the desktop and open the stream. */
    private fun onProReady(
        request: Pending,
        sessionId: String,
        width: Int,
        height: Int,
        fps: Int,
    ) {
        if (unreplied.remove(sessionId) == null) {
            // stop() already refused this request.
            return
        }
        val metrics = realMetrics()
        val encoderWidth = if (width > 0) width else metrics.widthPixels
        val encoderHeight = if (height > 0) height else metrics.heightPixels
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
                proMirrors[sessionId]?.stop("the display reply could not be sent")
            }
        }
    }

    private fun onProStopped(sessionId: String, reason: String) {
        Log.i(TAG, "Pro capture $sessionId stopped: $reason")
        proMirrors.remove(sessionId)
        val tag = crc16(sessionId)
        val mapped = proByTag[tag]
        if (mapped == sessionId) {
            proByTag.remove(tag)
        }
        val failed = unreplied.remove(sessionId)
        updateActive()
        if (failed != null) {
            if (failed.request.appPackage.isEmpty()) {
                // A full-screen Pro attempt that failed before the reply falls
                // back to Android's consent dialog. App windows never fall back.
                Log.i(TAG, "Pro path failed; falling back to Base Mode consent")
                askForConsent(failed)
            } else {
                refuse(failed, "The app window could not start: $reason")
            }
        }
    }

    private fun isShellToken(token: String): Boolean =
        token.length == 64 && token.all { it.isDigit() || it.lowercaseChar() in 'a'..'f' }

    /** The Pro window that receives input with this display tag, if any. */
    fun proMirrorFor(tag: Int): ProMirror? {
        val sessionId = proByTag[tag] ?: return null
        return proMirrors[sessionId]
    }

    /** True while any Base screen capture runs. */
    fun isAnyBaseActive(): Boolean = baseSessionId != null

    /** Any Pro window, for keys that are not tied to a display. */
    fun anyProMirror(): ProMirror? = proMirrors.values.firstOrNull()

    /** True while the Base session uses this display tag. */
    fun isBaseActive(tag: Int): Boolean = baseTag == tag && encoder != null

    /**
     * Screen pixels for a point in Base encoder pixels, or null when no Base
     * session runs. Input is only accepted while the screen is shared.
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

    /** Screen pixels per Base encoder pixel, or null when no Base session runs. */
    fun screenScale(): Float? = mapping?.let { 1f / it.scale }

    /** The desktop ended one display session. */
    fun onDisplayEnded(sessionId: String, reason: String) {
        val clean = reason.ifBlank { "the desktop ended the session" }
        if (sessionId.isEmpty()) {
            stop("the desktop ended the session")
            return
        }
        val pro = proMirrors[sessionId]
        if (pro != null) {
            pro.stop(clean)
            return
        }
        if (sessionId == baseSessionId) {
            stopBase(clean)
        }
    }

    /** The desktop asks one encoder for a keyframe or a new bitrate. */
    fun onVideoAdapt(sessionId: String, bitrateKbps: UInt, requestKeyframe: Boolean) {
        if (sessionId.isNotEmpty()) {
            val pro = proMirrors[sessionId]
            if (pro != null) {
                pro.adapt(
                    bitrateKbps.toInt().coerceIn(MIN_BITRATE_KBPS, MAX_BITRATE_KBPS),
                    requestKeyframe,
                )
                return
            }
            if (sessionId != baseSessionId) {
                return
            }
        }
        val current = encoder ?: return
        if (bitrateKbps > 0u) {
            current.setBitrate(bitrateKbps.toInt().coerceIn(MIN_BITRATE_KBPS, MAX_BITRATE_KBPS))
        }
        if (requestKeyframe) {
            current.requestKeyframe()
        }
    }

    /** True while at least one Pro window runs. */
    fun hasProWindows(): Boolean = proMirrors.isNotEmpty()

    /** Send a screen power change to every Pro window. Returns an error or "". */
    fun setProScreenPower(off: Boolean): String {
        screenOff = off
        var error = ""
        for (mirror in proMirrors.values) {
            val result = mirror.setScreenOff(off)
            if (error.isEmpty()) {
                error = result
            }
        }
        return error
    }

    /** True while the Base screen capture runs. */
    fun hasBaseWindow(): Boolean = encoder != null

    /** Mark the Base stream frames as sent with the display off. */
    fun setBaseScreenOff(off: Boolean) {
        baseScreenOff = off
        encoder?.setScreenOff(off)
    }

    /** Stop the Base session only. Safe to call when nothing runs. */
    private fun stopBase(reason: String) {
        val current = encoder ?: return
        val tag = baseTag
        encoder = null
        baseSessionId = null
        baseTag = null
        mapping = null
        plan = null
        baseScreenOff = false
        if (tag != null) {
            try {
                displays.unregisterDisplayListener(displayListener)
            } catch (error: IllegalArgumentException) {
                Log.d(TAG, "display listener was not registered", error)
            }
        }
        current.stop(reason)
        // A Pro window may keep the capture state active: the black overlay
        // belongs to Base and must go with it.
        baseOverlayReset?.invoke()
        updateActive()
    }

    /** Stop every capture. Safe to call when nothing runs. */
    fun stop(reason: String) {
        stopBase(reason)
        val pros = proMirrors.values.toList()
        proMirrors.clear()
        proByTag.clear()
        // The desktop waits for these answers and opens no other window
        // meanwhile.
        for (sessionId in unreplied.keys) {
            unreplied.remove(sessionId)?.let { refuse(it, reason) }
        }
        for (pro in pros) {
            pro.stop(reason)
        }
        pending.take()?.let {
            cancelConsentNotification()
            refuse(it, reason)
        }
        updateActive()
    }

    /** The control session closed: drop everything tied to it. */
    fun onSessionClosed() {
        pending.take()
        unreplied.clear()
        cancelConsentNotification()
        stop("the session ended")
    }

    private fun onEncoderStopped(sessionId: String, reason: String) {
        Log.i(TAG, "Base capture stopped: $reason")
        if (baseSessionId != sessionId) {
            return
        }
        try {
            displays.unregisterDisplayListener(displayListener)
        } catch (error: IllegalArgumentException) {
            Log.d(TAG, "display listener was not registered", error)
        }
        mapping = null
        plan = null
        encoder = null
        baseSessionId = null
        baseTag = null
        baseScreenOff = false
        baseOverlayReset?.invoke()
        updateActive()
    }

    private fun updateActive() {
        val running = encoder != null || baseSessionId != null || proMirrors.isNotEmpty()
        if (!running) {
            screenOff = false
            baseScreenOff = false
            baseOverlayReset?.invoke()
        }
        _active.value = running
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

        /** A little less than the 60 s that the desktop waits for an answer. */
        const val REQUEST_LIFETIME_MS = 50_000L
        const val EXPIRED = "Screen sharing was not allowed on the phone in time."
        const val MAX_LONG_SIDE = 1920
        const val ALIGN = 16
        const val MIN_FPS = 15
        const val MAX_FPS = 60
        const val MIN_BITRATE_KBPS = 1_000
        const val MAX_BITRATE_KBPS = 20_000
        const val DEFAULT_BITRATE_KBPS = 8_000
    }
}

/** CRC16-CCITT of the display session id; matches Rust `core_proto::dataplane::crc16`. */
private fun crc16(text: String): Int {
    var crc = 0xFFFF
    for (byte in text.toByteArray(Charsets.UTF_8)) {
        crc = crc xor ((byte.toInt() and 0xFF) shl 8)
        repeat(8) {
            crc = if (crc and 0x8000 != 0) {
                ((crc shl 1) xor 0x1021) and 0xFFFF
            } else {
                (crc shl 1) and 0xFFFF
            }
        }
    }
    return crc and 0xFFFF
}
