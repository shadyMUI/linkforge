package com.linkforge.app.mirror

import android.hardware.display.DisplayManager
import android.hardware.display.VirtualDisplay
import android.media.MediaCodec
import android.media.MediaCodecInfo
import android.media.MediaFormat
import android.media.projection.MediaProjection
import android.os.Bundle
import android.os.Handler
import android.os.Looper
import android.os.SystemClock
import android.util.Log
import android.view.Surface
import kotlinx.coroutines.runBlocking
import uniffi.linkforge_core.SessionHandle
import uniffi.linkforge_core.VideoStream
import uniffi.linkforge_core.VideoStreamConfig

/** One second of encoder measurements. */
data class EncoderStats(
    val fps: Int,
    val bitrateKbps: Int,
    val droppedFrames: Int,
    /** Mean time from screen composition to encoded output, in ms. */
    val encodeLatencyMs: Int,
)

/**
 * Captures the screen into a MediaCodec H.264 encoder and streams it.
 *
 * The virtual display renders straight into the encoder's input surface, so
 * no frame passes through Kotlin before it is encoded. One drain thread moves
 * the encoded access units into the Rust [VideoStream]; it never blocks on the
 * network. The thread owns the codec: [stop] and [resize] only post requests
 * that it carries out between two output buffers.
 *
 * On rotation the virtual display keeps running and only the encoder is
 * replaced at the new size; the stream then carries a new `VIDEO_CONFIG`.
 */
class ScreenEncoder(
    private val session: SessionHandle,
    private val projection: MediaProjection,
    width: Int,
    height: Int,
    private val dpi: Int,
    val fps: Int,
    private val bitrateKbps: Int,
    private val onStats: (EncoderStats) -> Unit,
    private val onStopped: (String) -> Unit,
) {

    private data class Size(val width: Int, val height: Int)

    @Volatile
    private var size = Size(width, height)

    @Volatile
    private var pendingSize: Size? = null

    private var codec: MediaCodec = MediaCodec.createEncoderByType(MediaFormat.MIMETYPE_VIDEO_AVC)
    private var surface: Surface? = null
    private var display: VirtualDisplay? = null
    private val thread = Thread(::drain, "linkforge-encoder")

    @Volatile
    private var running = false

    @Volatile
    private var stopReason = "stopped"

    @Volatile
    private var lastKeyframeRequest = 0L

    @Volatile
    private var currentBitrateKbps = bitrateKbps

    @Volatile
    private var streamRef: VideoStream? = null

    @Volatile
    private var screenOff = false

    private val projectionCallback = object : MediaProjection.Callback() {
        override fun onStop() {
            stop("screen capture stopped on the phone")
        }
    }

    /** Encoded width in pixels. */
    val width: Int
        get() = size.width

    /** Encoded height in pixels. */
    val height: Int
        get() = size.height

    /** Configure the encoder and the virtual display, then start draining. */
    fun start() {
        try {
            val input = configureCodec(codec, size)
            surface = input
            // Android 14 requires the callback before createVirtualDisplay.
            projection.registerCallback(projectionCallback, Handler(Looper.getMainLooper()))
            display = projection.createVirtualDisplay(
                "LinkForge mirror",
                size.width,
                size.height,
                dpi,
                DisplayManager.VIRTUAL_DISPLAY_FLAG_AUTO_MIRROR,
                input,
                null,
                null,
            )
            codec.start()
        } catch (error: Exception) {
            release()
            throw error
        }
        running = true
        thread.start()
    }

    /** Ask the drain thread to stop. Safe to call more than once. */
    fun stop(reason: String) {
        if (running) {
            stopReason = reason
            running = false
        }
    }

    /** Re-encode at a new size, for example after the screen rotated. */
    fun resize(width: Int, height: Int) {
        if (width != size.width || height != size.height) {
            pendingSize = Size(width, height)
        }
    }

    /** Ask the encoder for a sync frame, at most twice a second. */
    fun requestKeyframe() {
        val now = SystemClock.elapsedRealtime()
        if (now - lastKeyframeRequest < KEYFRAME_REQUEST_GAP_MS) {
            return
        }
        lastKeyframeRequest = now
        try {
            codec.setParameters(
                Bundle().apply { putInt(MediaCodec.PARAMETER_KEY_REQUEST_SYNC_FRAME, 0) },
            )
        } catch (error: IllegalStateException) {
            Log.d(TAG, "keyframe request ignored", error)
        }
    }

    /** Mark outgoing frames as sent with the phone display off. */
    fun setScreenOff(off: Boolean) {
        screenOff = off
        streamRef?.setScreenOff(off)
    }

    /** Change the target bitrate while running. */
    fun setBitrate(kbps: Int) {
        if (kbps <= 0) {
            return
        }
        currentBitrateKbps = kbps
        try {
            codec.setParameters(
                Bundle().apply { putInt(MediaCodec.PARAMETER_KEY_VIDEO_BITRATE, kbps * 1000) },
            )
        } catch (error: IllegalStateException) {
            Log.d(TAG, "bitrate change ignored", error)
        }
    }

    private fun configureCodec(target: MediaCodec, at: Size): Surface {
        val format = MediaFormat.createVideoFormat(MediaFormat.MIMETYPE_VIDEO_AVC, at.width, at.height)
            .apply {
                setInteger(
                    MediaFormat.KEY_COLOR_FORMAT,
                    MediaCodecInfo.CodecCapabilities.COLOR_FormatSurface,
                )
                setInteger(MediaFormat.KEY_BIT_RATE, currentBitrateKbps * 1000)
                setInteger(MediaFormat.KEY_FRAME_RATE, fps)
                setFloat(MediaFormat.KEY_MAX_FPS_TO_ENCODER, fps.toFloat())
                setInteger(MediaFormat.KEY_I_FRAME_INTERVAL, KEYFRAME_INTERVAL_S)
                // A still screen produces no new input; repeat the last frame so
                // the desktop decoder keeps getting data.
                setLong(MediaFormat.KEY_REPEAT_PREVIOUS_FRAME_AFTER, REPEAT_AFTER_US)
                // 0 = real-time priority.
                setInteger(MediaFormat.KEY_PRIORITY, 0)
            }
        target.configure(format, null, null, MediaCodec.CONFIGURE_FLAG_ENCODE)
        return target.createInputSurface()
    }

    /** Drain thread only: replace the codec with one at [next]. */
    private fun swapCodec(next: Size) {
        val virtualDisplay = display ?: return
        virtualDisplay.surface = null
        try {
            codec.stop()
        } catch (error: IllegalStateException) {
            Log.d(TAG, "old encoder already stopped", error)
        }
        codec.release()
        surface?.release()
        codec = MediaCodec.createEncoderByType(MediaFormat.MIMETYPE_VIDEO_AVC)
        size = next
        val input = configureCodec(codec, next)
        surface = input
        virtualDisplay.resize(next.width, next.height, dpi)
        virtualDisplay.surface = input
        codec.start()
        Log.i(TAG, "encoder resized to ${next.width}x${next.height}")
    }

    private fun drain() {
        val info = MediaCodec.BufferInfo()
        var stream: VideoStream? = null
        var configPending = false
        var windowStart = SystemClock.elapsedRealtime()
        var frames = 0
        var bytes = 0L
        var dropped = 0
        var latencySumUs = 0L
        var latencyCount = 0
        try {
            while (running) {
                pendingSize?.let { next ->
                    pendingSize = null
                    swapCodec(next)
                    configPending = stream != null
                }
                val index = codec.dequeueOutputBuffer(info, DEQUEUE_TIMEOUT_US)
                val now = SystemClock.elapsedRealtime()
                if (now - windowStart >= STATS_WINDOW_MS && stream != null) {
                    onStats(
                        EncoderStats(
                            fps = (frames * 1000 / (now - windowStart)).toInt(),
                            bitrateKbps = (bytes * 8 / (now - windowStart)).toInt(),
                            droppedFrames = dropped,
                            encodeLatencyMs = if (latencyCount > 0) {
                                (latencySumUs / latencyCount / 1000).toInt()
                            } else {
                                0
                            },
                        ),
                    )
                    windowStart = now
                    frames = 0
                    bytes = 0
                    dropped = 0
                    latencySumUs = 0
                    latencyCount = 0
                }
                if (index < 0) {
                    continue
                }
                val buffer = codec.getOutputBuffer(index)
                val data = ByteArray(info.size)
                if (buffer != null && info.size > 0) {
                    buffer.position(info.offset)
                    buffer.limit(info.offset + info.size)
                    buffer.get(data)
                }
                val flags = info.flags
                val ptsUs = info.presentationTimeUs
                codec.releaseOutputBuffer(index, false)

                if (flags and MediaCodec.BUFFER_FLAG_END_OF_STREAM != 0) {
                    break
                }
                if (flags and MediaCodec.BUFFER_FLAG_CODEC_CONFIG != 0) {
                    val current = stream
                    if (current == null) {
                        stream = openStream(data)
                    } else if (configPending) {
                        configPending = false
                        runBlocking { current.reconfigure(streamConfig(data)) }
                    }
                    continue
                }
                val open = stream ?: continue
                if (!open.isOpen()) {
                    stopReason = "the desktop closed the video stream"
                    break
                }
                if (data.isEmpty()) {
                    continue
                }
                // Surface input frames carry the composition time on the
                // System.nanoTime clock.
                val latencyUs = System.nanoTime() / 1000 - ptsUs
                val keyframe = flags and MediaCodec.BUFFER_FLAG_KEY_FRAME != 0
                if (open.pushFrame(ptsUs.coerceAtLeast(0).toULong(), keyframe, data)) {
                    frames++
                    bytes += data.size
                    if (latencyUs in 0..MAX_PLAUSIBLE_LATENCY_US) {
                        latencySumUs += latencyUs
                        latencyCount++
                    }
                } else {
                    dropped++
                    requestKeyframe()
                }
            }
        } catch (error: Exception) {
            Log.e(TAG, "encoder stopped", error)
            stopReason = error.message ?: "encoder failed"
        } finally {
            running = false
            streamRef = null
            stream?.let {
                it.finish()
                it.close()
            }
            release()
            onStopped(stopReason)
        }
    }

    private fun streamConfig(csd: ByteArray): VideoStreamConfig = VideoStreamConfig(
        size.width.toUInt(),
        size.height.toUInt(),
        fps.toUInt(),
        0u,
        currentBitrateKbps.toUInt(),
        csd,
    )

    private fun openStream(csd: ByteArray): VideoStream {
        val stream = runBlocking { session.openVideo(streamConfig(csd)) }
        if (screenOff) {
            stream.setScreenOff(true)
        }
        streamRef = stream
        Log.i(TAG, "video stream open ${size.width}x${size.height} @ $fps fps, $currentBitrateKbps kbit/s")
        return stream
    }

    private fun release() {
        try {
            display?.release()
        } catch (error: Exception) {
            Log.d(TAG, "virtual display release failed", error)
        }
        display = null
        try {
            codec.stop()
        } catch (error: IllegalStateException) {
            // Not started yet.
        }
        codec.release()
        surface?.release()
        surface = null
        projection.unregisterCallback(projectionCallback)
        projection.stop()
    }

    private companion object {
        const val TAG = "LinkForgeEncoder"
        const val KEYFRAME_INTERVAL_S = 10
        const val REPEAT_AFTER_US = 100_000L
        const val DEQUEUE_TIMEOUT_US = 100_000L
        const val KEYFRAME_REQUEST_GAP_MS = 500L
        const val STATS_WINDOW_MS = 1_000L

        /** Repeated frames keep an old timestamp; leave them out of the mean. */
        const val MAX_PLAUSIBLE_LATENCY_US = 500_000L
    }
}
