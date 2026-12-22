package com.linkforge.app.mirror

import android.os.SystemClock
import android.util.Log
import com.linkforge.app.input.TouchPoint
import kotlinx.coroutines.runBlocking
import uniffi.linkforge_core.DisplayRequest
import uniffi.linkforge_core.SessionHandle
import uniffi.linkforge_core.VideoStream
import uniffi.linkforge_core.VideoStreamConfig
import java.io.ByteArrayOutputStream
import java.io.DataInputStream
import java.io.DataOutputStream
import java.io.EOFException
import java.net.InetSocketAddress
import java.net.Socket
import java.nio.ByteBuffer
import java.nio.ByteOrder
import java.util.concurrent.atomic.AtomicInteger

/**
 * Pro Mode screen mirroring over the UID 2000 shell socket.
 *
 * The shell server renders one display (the screen or a single app) into a
 * virtual display and encodes it with MediaCodec. This client sends
 * `ShellHello` and `CreateDisplay`, then forwards `VIDEO_CONFIG`/`VIDEO_NAL`
 * frames into the session's Rust video stream. Android's screen-capture
 * dialog never appears.
 *
 * Each Pro window opens its own connection to the shell server. The
 * connection uses loopback TCP: SELinux denies an app's connect to the
 * shell-created abstract socket. The 256-bit token authenticates the client.
 *
 * One reader thread owns the socket. It must not block on the network: the
 * Rust stream drops frames instead of waiting for the desktop.
 */
class ProMirror(
    private val session: SessionHandle,
    private val request: DisplayRequest,
    private val sessionId: String,
    private val onReady: (Int, Int, Int) -> Unit,
    private val onStats: (EncoderStats) -> Unit,
    private val onStopped: (String) -> Unit,
) {
    private val thread = Thread(::run, "linkforge-pro")
    private val writeLock = Any()
    private val seqCounter = AtomicInteger(0)

    @Volatile
    private var running = true

    /** Reason passed to [stop], handed to `onStopped` when the loop ends. */
    @Volatile
    private var stopReason: String? = null

    @Volatile
    private var socket: Socket? = null

    @Volatile
    private var output: DataOutputStream? = null

    @Volatile
    private var stream: VideoStream? = null

    @Volatile
    private var screenOff = false

    private var downTimeMs = 0
    private var frameCount = 0
    private var lastPtsUs = 0L
    private var bitrateKbps = 0
    private var lastKeyframeRequest = 0L

    /** Connect and serve until the socket closes. */
    fun start() {
        thread.start()
    }

    /** Stop the session. Safe to call more than once. */
    fun stop(reason: String) {
        if (!running) {
            return
        }
        stopReason = reason
        running = false
        stream?.finish()
        try {
            socket?.close()
        } catch (error: Exception) {
            Log.d(TAG, "pro socket close failed", error)
        }
    }

    /** Ask the shell encoder for a new bitrate or a sync frame. */
    fun adapt(bitrateKbps: Int, requestKeyframe: Boolean) {
        val out = output ?: return
        if (bitrateKbps <= 0) {
            return
        }
        val body = ByteArrayOutputStream().apply {
            write(stringField(1, sessionId))
            write(varintField(2, bitrateKbps.toLong()))
            write(varintField(3, request.maxFps.toLong()))
            write(varintField(4, if (requestKeyframe) 1 else 0))
        }
        try {
            send(out, TYPE_MESSAGE, bytesField(5, body.toByteArray()))
        } catch (error: Exception) {
            Log.d(TAG, "pro bitrate request failed", error)
        }
    }

    /** Ask the shell to turn the real display off or on for this window. */
    fun setScreenOff(off: Boolean): String {
        screenOff = off
        stream?.setScreenOff(off)
        val out = output ?: return "The Pro window is not connected."
        return try {
            send(out, TYPE_MESSAGE, bytesField(FIELD_SCREEN_POWER, varintField(1, if (off) 1 else 0)))
            ""
        } catch (error: Exception) {
            Log.d(TAG, "pro screen power request failed", error)
            "The phone could not reach the Pro window: ${error.message ?: "socket error"}"
        }
    }

    /**
     * Send one touch gesture in encoder pixels.
     *
     * The desktop's event time runs on another clock, so the packet carries
     * the phone's uptime. The shell server keeps its own times.
     */
    fun touch(tag: Int, action: Int, points: List<TouchPoint>) {
        val out = output ?: return
        if (points.isEmpty() || points.size > MAX_POINTERS) {
            return
        }
        val now = SystemClock.uptimeMillis().toInt()
        if (action == ACTION_DOWN) {
            downTimeMs = now
        }
        val down = if (downTimeMs == 0) now else downTimeMs
        val buffer = ByteBuffer
            .allocate(PACKET_HEADER + points.size * POINTER_SIZE)
            .order(ByteOrder.LITTLE_ENDIAN)
        buffer.putShort((seqCounter.incrementAndGet() and 0xFFFF).toShort())
        buffer.putShort(tag.toShort())
        buffer.put(InputPacket.KIND_TOUCH.toByte())
        buffer.put(action.toByte())
        buffer.put(points.size.toByte())
        buffer.put(0.toByte())
        buffer.putInt(down)
        buffer.putInt(now)
        for (point in points) {
            buffer.putInt(point.id)
            buffer.putFloat(point.x)
            buffer.putFloat(point.y)
            buffer.putFloat(1f)
            buffer.putFloat(1f)
        }
        try {
            send(out, TYPE_INPUT_PACKET, buffer.array())
        } catch (error: Exception) {
            Log.d(TAG, "pro touch failed", error)
        }
        if (action == ACTION_UP || action == ACTION_CANCEL) {
            downTimeMs = 0
        }
    }

    /** Send one wheel step in encoder pixels. */
    fun scroll(tag: Int, x: Float, y: Float, dx: Float, dy: Float) {
        val out = output ?: return
        val now = SystemClock.uptimeMillis().toInt()
        val down = if (downTimeMs == 0) now else downTimeMs
        val buffer = ByteBuffer.allocate(PACKET_HEADER + POINTER_SIZE).order(ByteOrder.LITTLE_ENDIAN)
        buffer.putShort((seqCounter.incrementAndGet() and 0xFFFF).toShort())
        buffer.putShort(tag.toShort())
        buffer.put(InputPacket.KIND_SCROLL.toByte())
        buffer.put(ACTION_MOVE.toByte())
        buffer.put(1.toByte())
        buffer.put(0.toByte())
        buffer.putInt(down)
        buffer.putInt(now)
        buffer.putInt(0)
        buffer.putFloat(x)
        buffer.putFloat(y)
        buffer.putFloat(dx)
        buffer.putFloat(dy)
        try {
            send(out, TYPE_INPUT_PACKET, buffer.array())
        } catch (error: Exception) {
            Log.d(TAG, "pro scroll failed", error)
        }
    }

    /** Send one key press or release. */
    fun key(keycode: Int, down: Boolean, metaState: Int) {
        val out = output ?: return
        val inner = ByteArrayOutputStream().apply {
            write(varintField(1, keycode.toLong()))
            write(varintField(2, if (down) 1 else 2))
            write(varintField(3, metaState.toLong()))
        }
        try {
            send(out, TYPE_MESSAGE, bytesField(FIELD_KEY_INPUT, inner.toByteArray()))
        } catch (error: Exception) {
            Log.d(TAG, "pro key failed", error)
        }
    }

    /** Send committed text to the display. */
    fun text(text: String) {
        val out = output ?: return
        if (text.isEmpty()) {
            return
        }
        try {
            send(out, TYPE_MESSAGE, bytesField(FIELD_TEXT_INPUT, stringField(1, text)))
        } catch (error: Exception) {
            Log.d(TAG, "pro text failed", error)
        }
    }

    private fun run() {
        var reason = "Pro mode stopped"
        try {
            val local = Socket()
            local.connect(InetSocketAddress("127.0.0.1", SHELL_PORT), CONNECT_TIMEOUT_MS)
            socket = local
            val input = DataInputStream(local.getInputStream())
            val out = DataOutputStream(local.getOutputStream())
            output = out
            Log.i(TAG, "pro shell connected on 127.0.0.1:$SHELL_PORT")
            send(out, TYPE_MESSAGE, hello())
            if (screenOff) {
                send(out, TYPE_MESSAGE, bytesField(FIELD_SCREEN_POWER, varintField(1, 1)))
            }

            var video: VideoStream? = null
            var replied = false
            var width = 0
            var height = 0
            var fps = request.maxFps.toInt().takeIf { it > 0 } ?: DEFAULT_FPS

            while (running) {
                val length = readIntLe(input)
                if (length < 1 || length > MAX_BODY) {
                    throw IllegalStateException("invalid shell frame length $length")
                }
                val type = input.readUnsignedByte()
                val body = ByteArray(length - 1)
                input.readFully(body)
                when (type) {
                    TYPE_MESSAGE -> {
                        val outer = Reader(body)
                        val field = outer.nextTag()
                        when (field) {
                            FIELD_HELLO_ACK -> {
                                if (!ackOk(outer)) {
                                    throw IllegalStateException("the shell server rejected the token")
                                }
                                send(out, TYPE_MESSAGE, createDisplay())
                            }
                            FIELD_CREATE_DISPLAY_RESPONSE -> {
                                val response = parseDisplayResponse(outer)
                                if (response.error != null) {
                                    throw IllegalStateException(response.error)
                                }
                                if (response.width > 0) {
                                    width = response.width
                                    height = response.height
                                }
                                if (!replied) {
                                    replied = true
                                    onReady(width, height, fps)
                                }
                            }
                            FIELD_ERROR -> throw IllegalStateException(parseError(outer))
                        }
                    }
                    TYPE_VIDEO_CONFIG -> {
                        if (video == null) {
                            val config = parseVideoConfig(body)
                            width = config.width
                            height = config.height
                            fps = config.fps
                            bitrateKbps = config.bitrateKbps
                            video = runBlocking {
                                session.openVideo(
                                    VideoStreamConfig(
                                        width = config.width.toUInt(),
                                        height = config.height.toUInt(),
                                        fps = config.fps.toUInt(),
                                        rotationQuarterTurns = config.rotation.toUInt(),
                                        bitrateKbps = config.bitrateKbps.toUInt(),
                                        csdAnnexB = annexB(config.csd),
                                    ),
                                )
                            }
                            stream = video
                            if (screenOff) {
                                video.setScreenOff(true)
                            }
                            if (!replied) {
                                replied = true
                                onReady(width, height, fps)
                            }
                            Log.i(TAG, "pro video ${config.width}x${config.height} @$fps")
                        }
                    }
                    TYPE_VIDEO_NAL -> {
                        val current = video ?: continue
                        val nal = parseVideoNal(body)
                        if (frameCount < 5) {
                            Log.i(
                                TAG,
                                "pro frame pts=${nal.ptsUs} key=${nal.keyframe} bytes=${nal.data.size}",
                            )
                            frameCount++
                        }
                        // The virtual display can repeat a timestamp; the
                        // desktop accepts strictly newer PTS only.
                        var pts = nal.ptsUs
                        if (pts <= lastPtsUs) {
                            pts = lastPtsUs + FRAME_STEP_US
                        }
                        lastPtsUs = pts
                        if (!current.pushFrame(pts.toULong(), nal.keyframe, nal.data)) {
                            // The desktop queue was full: frames after the gap
                            // are dropped until the next sync frame, so ask for
                            // one instead of waiting for the encoder's timer.
                            requestKeyframe()
                        }
                    }
                    TYPE_STATS -> {
                        val stats = parseStats(body)
                        onStats(
                            EncoderStats(
                                stats.fps,
                                stats.bitrateKbps,
                                stats.dropped,
                                stats.encodeMs,
                            ),
                        )
                    }
                    TYPE_KEEPALIVE -> Unit
                }
            }
        } catch (error: EOFException) {
            if (running) {
                reason = "the shell server closed the connection"
            }
        } catch (error: Exception) {
            if (running) {
                reason = error.message ?: "Pro mode stopped"
            }
            Log.i(TAG, "pro mirror failed: $reason")
        } finally {
            running = false
            stream?.finish()
            try {
                socket?.close()
            } catch (error: Exception) {
                Log.d(TAG, "pro socket close failed", error)
            }
            onStopped(stopReason ?: reason)
        }
    }

    /** Ask the shell encoder for a sync frame, at most twice a second. */
    private fun requestKeyframe() {
        val now = System.currentTimeMillis()
        if (now - lastKeyframeRequest < KEYFRAME_REQUEST_MS) {
            return
        }
        lastKeyframeRequest = now
        adapt(bitrateKbps, true)
    }

    private fun hello(): ByteArray {
        Log.i(TAG, "hello token length ${request.shellToken.length}")
        val body = ByteArrayOutputStream().apply {
            write(stringField(1, request.shellToken))
            write(stringField(2, ""))
            write(stringField(3, "tcp"))
            write(varintField(4, 1))
        }
        return bytesField(FIELD_HELLO, body.toByteArray())
    }

    private fun createDisplay(): ByteArray {
        val app = request.appPackage
        val body = ByteArrayOutputStream().apply {
            write(stringField(1, sessionId))
            if (app.isNotEmpty()) {
                write(stringField(2, app))
            }
            write(varintField(3, request.width.toLong()))
            write(varintField(4, request.height.toLong()))
            write(varintField(5, request.dpi.toLong()))
            write(varintField(6, 1))
            write(varintField(7, request.bitrateKbps.toLong()))
            write(varintField(8, request.maxFps.toLong()))
            if (app.isNotEmpty()) {
                write(varintField(9, 1))
            }
        }
        return bytesField(FIELD_CREATE_DISPLAY, body.toByteArray())
    }

    private fun send(out: DataOutputStream, type: Int, body: ByteArray) {
        synchronized(writeLock) {
            val length = body.size + 1
            out.writeByte(length and 0xFF)
            out.writeByte((length ushr 8) and 0xFF)
            out.writeByte((length ushr 16) and 0xFF)
            out.writeByte((length ushr 24) and 0xFF)
            out.writeByte(type)
            out.write(body)
            out.flush()
        }
    }

    private fun ackOk(outer: Reader): Boolean {
        if (!outer.hasMore()) {
            return false
        }
        val inner = Reader(outer.readBytes())
        var ok = false
        while (inner.hasMore()) {
            when (inner.nextTag()) {
                1 -> ok = inner.readVarint() != 0L
                else -> inner.skip()
            }
        }
        return ok
    }

    private fun parseDisplayResponse(outer: Reader): DisplayResponse {
        if (!outer.hasMore()) {
            return DisplayResponse(0, 0, "empty display reply")
        }
        val inner = Reader(outer.readBytes())
        var width = 0
        var height = 0
        var error: String? = null
        while (inner.hasMore()) {
            when (inner.nextTag()) {
                3 -> width = inner.readVarint().toInt()
                4 -> height = inner.readVarint().toInt()
                6 -> {
                    val status = Reader(inner.readBytes())
                    while (status.hasMore()) {
                        when (status.nextTag()) {
                            1 -> if (status.readVarint() != 1L) {
                                error = "the shell server refused the display"
                            }
                            2 -> error = status.readString()
                            else -> status.skip()
                        }
                    }
                }
                else -> inner.skip()
            }
        }
        return DisplayResponse(width, height, error)
    }

    private fun parseError(outer: Reader): String {
        if (!outer.hasMore()) {
            return "shell error"
        }
        val inner = Reader(outer.readBytes())
        var message = "shell error"
        while (inner.hasMore()) {
            when (inner.nextTag()) {
                1 -> {
                    val status = Reader(inner.readBytes())
                    while (status.hasMore()) {
                        when (status.nextTag()) {
                            2 -> message = status.readString()
                            else -> status.skip()
                        }
                    }
                }
                2 -> {
                    val context = inner.readString()
                    if (context.isNotEmpty()) {
                        message = "$context: $message"
                    }
                }
                else -> inner.skip()
            }
        }
        return message
    }

    private fun parseVideoConfig(body: ByteArray): ShellVideoConfig {
        if (body.size < 16) {
            throw IllegalStateException("truncated video config")
        }
        // A shell server older than this app may announce a size that is not a
        // multiple of 16, but the decoder of the desktop must get the coded one.
        val width = alignUp(u16Le(body, 2))
        val height = alignUp(u16Le(body, 4))
        val fps = body[6].toInt() and 0xFF
        val rotation = body[7].toInt() and 0xFF
        val bitrate = i32Le(body, 8)
        val csdLength = i32Le(body, 12)
        if (csdLength < 0 || 16 + csdLength > body.size) {
            throw IllegalStateException("truncated video config CSD")
        }
        val csd = body.copyOfRange(16, 16 + csdLength)
        return ShellVideoConfig(width, height, fps, rotation, bitrate, csd)
    }

    private fun parseVideoNal(body: ByteArray): ShellVideoNal {
        if (body.size < 16) {
            throw IllegalStateException("truncated video frame")
        }
        val ptsUs = longLe(body, 0)
        val flags = i32Le(body, 8)
        val length = i32Le(body, 12)
        if (length < 0 || 16 + length > body.size) {
            throw IllegalStateException("truncated video payload")
        }
        return ShellVideoNal(
            ptsUs,
            flags and 1 != 0,
            body.copyOfRange(16, 16 + length),
        )
    }

    private fun parseStats(body: ByteArray): ShellStats {
        if (body.size < 16) {
            throw IllegalStateException("truncated stats")
        }
        return ShellStats(
            i32Le(body, 0),
            i32Le(body, 4),
            i32Le(body, 8),
            i32Le(body, 12),
        )
    }

    /**
     * The shell sends CSD as `u16 LE length | NAL` parts; the Rust stream
     * wants Annex-B with start codes.
     */
    private fun annexB(csd: ByteArray): ByteArray {
        val out = ByteArrayOutputStream()
        var offset = 0
        while (offset + 2 <= csd.size) {
            val length = (csd[offset].toInt() and 0xFF) or
                ((csd[offset + 1].toInt() and 0xFF) shl 8)
            offset += 2
            if (length <= 0 || offset + length > csd.size) {
                break
            }
            out.write(byteArrayOf(0, 0, 0, 1))
            out.write(csd, offset, length)
            offset += length
        }
        return out.toByteArray()
    }

    private fun readIntLe(input: DataInputStream): Int {
        val b0 = input.readUnsignedByte()
        val b1 = input.readUnsignedByte()
        val b2 = input.readUnsignedByte()
        val b3 = input.readUnsignedByte()
        return b0 or (b1 shl 8) or (b2 shl 16) or (b3 shl 24)
    }

    private fun u16Le(data: ByteArray, offset: Int): Int =
        (data[offset].toInt() and 0xFF) or ((data[offset + 1].toInt() and 0xFF) shl 8)

    private fun alignUp(value: Int): Int = (value + 15) / 16 * 16

    private fun i32Le(data: ByteArray, offset: Int): Int =
        (data[offset].toInt() and 0xFF) or
            ((data[offset + 1].toInt() and 0xFF) shl 8) or
            ((data[offset + 2].toInt() and 0xFF) shl 16) or
            ((data[offset + 3].toInt() and 0xFF) shl 24)

    private fun longLe(data: ByteArray, offset: Int): Long {
        var value = 0L
        for (index in 0 until 8) {
            value = value or ((data[offset + index].toLong() and 0xFF) shl (8 * index))
        }
        return value
    }

    private fun bytesField(field: Int, value: ByteArray): ByteArray {
        val out = ByteArrayOutputStream()
        writeVarint(out, ((field shl 3) or 2).toLong())
        writeVarint(out, value.size.toLong())
        out.write(value)
        return out.toByteArray()
    }

    private fun stringField(field: Int, value: String): ByteArray =
        bytesField(field, value.toByteArray(Charsets.UTF_8))

    private fun varintField(field: Int, value: Long): ByteArray {
        val out = ByteArrayOutputStream()
        writeVarint(out, (field shl 3).toLong())
        writeVarint(out, value)
        return out.toByteArray()
    }

    private fun writeVarint(out: ByteArrayOutputStream, value: Long) {
        var remaining = value
        while (remaining and 0x7FL.inv() != 0L) {
            out.write(((remaining and 0x7F) or 0x80).toInt())
            remaining = remaining ushr 7
        }
        out.write(remaining.toInt())
    }

    private data class DisplayResponse(val width: Int, val height: Int, val error: String?)

    private data class ShellVideoConfig(
        val width: Int,
        val height: Int,
        val fps: Int,
        val rotation: Int,
        val bitrateKbps: Int,
        val csd: ByteArray,
    )

    private data class ShellVideoNal(
        val ptsUs: Long,
        val keyframe: Boolean,
        val data: ByteArray,
    )

    private data class ShellStats(
        val fps: Int,
        val bitrateKbps: Int,
        val dropped: Int,
        val encodeMs: Int,
    )

    /** Minimal protobuf reader for the frozen shell subset. */
    private class Reader(private val data: ByteArray) {
        private var offset = 0
        private var wire = 0

        fun hasMore(): Boolean = offset < data.size

        fun nextTag(): Int {
            val tag = readVarint()
            if (tag == 0L) {
                return 0
            }
            wire = (tag and 7L).toInt()
            return (tag ushr 3).toInt()
        }

        fun skip() {
            when (wire) {
                0 -> readVarint()
                1 -> offset += 8
                5 -> offset += 4
                2 -> {
                    val length = readVarint().toInt()
                    offset = if (length < 0) data.size else minOf(data.size, offset + length)
                }
                else -> offset = data.size
            }
        }

        fun readVarint(): Long {
            var result = 0L
            var shift = 0
            while (offset < data.size && shift < 64) {
                val byte = data[offset++].toInt() and 0xFF
                result = result or ((byte and 0x7F).toLong() shl shift)
                if (byte and 0x80 == 0) {
                    return result
                }
                shift += 7
            }
            return result
        }

        fun readBytes(): ByteArray {
            val length = readVarint().toInt()
            if (length <= 0 || offset + length > data.size) {
                offset = data.size
                return ByteArray(0)
            }
            val value = data.copyOfRange(offset, offset + length)
            offset += length
            return value
        }

        fun readString(): String = String(readBytes(), Charsets.UTF_8)
    }

    private companion object {
        const val TAG = "LinkForgePro"
        const val SHELL_PORT = 27183
        const val CONNECT_TIMEOUT_MS = 3_000
        const val MAX_BODY = 4 * 1024 * 1024
        const val TYPE_MESSAGE = 0x01
        const val TYPE_VIDEO_CONFIG = 0x02
        const val TYPE_VIDEO_NAL = 0x03
        const val TYPE_INPUT_PACKET = 0x04
        const val TYPE_STATS = 0x05
        const val TYPE_KEEPALIVE = 0x7F
        const val FIELD_HELLO = 1
        const val FIELD_HELLO_ACK = 2
        const val FIELD_CREATE_DISPLAY = 3
        const val FIELD_CREATE_DISPLAY_RESPONSE = 4
        const val FIELD_KEY_INPUT = 12
        const val FIELD_TEXT_INPUT = 13
        const val FIELD_SCREEN_POWER = 14
        const val FIELD_ERROR = 10
        const val DEFAULT_FPS = 60
        const val FRAME_STEP_US = 16_666L
        const val KEYFRAME_REQUEST_MS = 500L
        const val PACKET_HEADER = 16
        const val POINTER_SIZE = 20
        const val MAX_POINTERS = 10
        const val ACTION_DOWN = 0
        const val ACTION_MOVE = 2
        const val ACTION_UP = 1
        const val ACTION_CANCEL = 3
    }

    private object InputPacket {
        const val KIND_TOUCH = 1
        const val KIND_SCROLL = 2
    }
}
