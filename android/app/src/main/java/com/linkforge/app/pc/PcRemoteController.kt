package com.linkforge.app.pc

import android.content.Context
import android.graphics.BitmapFactory
import android.util.Log
import androidx.compose.ui.graphics.ImageBitmap
import androidx.compose.ui.graphics.asImageBitmap
import com.linkforge.app.R
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.CompletableDeferred
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.Job
import kotlinx.coroutines.SupervisorJob
import kotlinx.coroutines.channels.Channel
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.asStateFlow
import kotlinx.coroutines.isActive
import kotlinx.coroutines.launch
import kotlinx.coroutines.withTimeoutOrNull
import uniffi.linkforge_core.LinkException
import uniffi.linkforge_core.PcScreenInfo
import uniffi.linkforge_core.SessionHandle

/** Where the phone is with the PC screen. */
sealed interface PcRemoteState {
    data object Idle : PcRemoteState
    data object Starting : PcRemoteState
    data class Streaming(val info: PcScreenInfo) : PcRemoteState
    data class Failed(val message: String) : PcRemoteState
    data object Ended : PcRemoteState
}

/** One decoded picture of the PC screen. */
data class PcRemoteFrame(
    val seq: Int,
    val width: Int,
    val height: Int,
    val bitmap: ImageBitmap,
    val bytes: Int,
)

/**
 * Streams the PC screen to the phone and sends mouse and keyboard input back.
 *
 * Start and stop run one after the other on a single worker, so a quick stop
 * and start (screen rotation) never reaches the PC in the wrong order. Input
 * has its own queue, which keeps clicks and keys in order.
 */
class PcRemoteController(context: Context) {
    private val appContext = context.applicationContext
    private val scope = CoroutineScope(SupervisorJob() + Dispatchers.IO)

    private val _state = MutableStateFlow<PcRemoteState>(PcRemoteState.Idle)
    val state: StateFlow<PcRemoteState> = _state.asStateFlow()

    private val _frame = MutableStateFlow<PcRemoteFrame?>(null)
    val frame: StateFlow<PcRemoteFrame?> = _frame.asStateFlow()

    @Volatile
    private var session: SessionHandle? = null

    @Volatile
    private var supported = false

    /** True between start() and the next stop() or detach(). */
    @Volatile
    private var wanted = false

    /** Worker only: a screen stream is open on the PC. */
    private var streamOpen = false

    private var frameJob: Job? = null

    private sealed interface Command {
        data class Start(val handle: SessionHandle) : Command

        /** [sent] completes when the input queued before the stop went out. */
        data class Stop(
            val handle: SessionHandle,
            val restart: Boolean,
            val sent: CompletableDeferred<Unit>,
        ) : Command
    }

    private val commands = Channel<Command>(Channel.UNLIMITED)
    private val inputs = PcInputQueue<suspend (SessionHandle) -> Unit>(INPUT_QUEUE)
    private val held = PcHeldInput()

    init {
        scope.launch {
            for (command in commands) {
                try {
                    when (command) {
                        is Command.Start -> beginStream(command.handle)
                        is Command.Stop -> endStream(command)
                    }
                } catch (error: CancellationException) {
                    throw error
                } catch (error: Exception) {
                    Log.w(TAG, "PC control command failed", error)
                }
            }
        }
        scope.launch {
            while (isActive) {
                val action = inputs.take()
                val handle = session ?: continue
                try {
                    action(handle)
                } catch (error: CancellationException) {
                    throw error
                } catch (error: Exception) {
                    Log.d(TAG, "PC input not sent", error)
                }
            }
        }
    }

    /** The live session gained or lost its PC control stream. */
    fun attach(handle: SessionHandle, pcAvailable: Boolean) {
        session = handle
        supported = pcAvailable
    }

    /** The session closed: drop the stream without talking to the PC. */
    fun detach() {
        session = null
        supported = false
        wanted = false
        streamOpen = false
        held.clear()
        inputs.clear()
        frameJob?.cancel()
        frameJob = null
        _frame.value = null
        _state.value = PcRemoteState.Idle
    }

    /** Open the screen stream; does nothing when it already runs. */
    fun start() {
        val handle = session ?: return
        wanted = true
        val current = _state.value
        if (current is PcRemoteState.Starting || current is PcRemoteState.Streaming) {
            return
        }
        _state.value = PcRemoteState.Starting
        commands.trySend(Command.Start(handle))
    }

    /** Close the screen stream and tell the PC to stop capturing. */
    fun stop() {
        wanted = false
        _state.value = PcRemoteState.Idle
        val handle = session ?: return
        // Leave Streaming now, so a quick start() (for example a screen
        // rotation: stop then start) is queued after this stop and runs again.
        commands.trySend(Command.Stop(handle, restart = false, sent = releaseHeld()))
    }

    /** Close and open the stream again after an error. */
    fun restart() {
        val handle = session ?: return
        wanted = true
        _state.value = PcRemoteState.Starting
        commands.trySend(Command.Stop(handle, restart = true, sent = releaseHeld()))
    }

    fun pointerMove(x: Float, y: Float) {
        if (_state.value is PcRemoteState.Streaming) {
            held.moved(x, y)
            inputs.add({ it.sendPcPointerMove(x, y) }, isMove = true)
        }
    }

    fun pointerButton(x: Float, y: Float, button: Int, down: Boolean) {
        if (down) {
            if (_state.value is PcRemoteState.Streaming) {
                held.buttonDown(button, x, y)
                sendButton(x, y, button, true)
            }
        } else if (held.buttonUp(button)) {
            // The stream may have ended meanwhile; the PC still needs this.
            sendButton(x, y, button, false)
        }
    }

    private fun sendButton(x: Float, y: Float, button: Int, down: Boolean) =
        inputs.add({ it.sendPcPointerButton(x, y, button.toUInt(), down) }, isMove = false)

    fun wheel(x: Float, y: Float, notches: Float) = enqueue {
        it.sendPcWheel(x, y, notches)
    }

    fun key(name: String, down: Boolean, modifiers: Int = 0) {
        if (down) {
            if (_state.value is PcRemoteState.Streaming) {
                held.keyDown(name, modifiers)
                sendKey(name, true, modifiers)
            }
        } else if (held.keyUp(name)) {
            sendKey(name, false, modifiers)
        }
    }

    private fun sendKey(name: String, down: Boolean, modifiers: Int) =
        inputs.add({ it.sendPcKey(name, down, modifiers.toUInt()) }, isMove = false)

    /**
     * Release every button and key the phone still holds on the PC. The result
     * completes when all input queued until now was sent.
     */
    private fun releaseHeld(): CompletableDeferred<Unit> {
        inputs.dropMoves()
        val (buttons, keys) = held.takeAll()
        for (item in buttons) {
            sendButton(item.x, item.y, item.button, false)
        }
        for (item in keys) {
            sendKey(item.name, false, item.modifiers)
        }
        val sent = CompletableDeferred<Unit>()
        inputs.add({ sent.complete(Unit) }, isMove = false)
        return sent
    }

    fun text(value: String) = enqueue { it.sendPcText(value) }

    fun shortcut(combo: String) = enqueue { it.sendPcShortcut(combo) }

    private fun enqueue(action: suspend (SessionHandle) -> Unit) {
        if (_state.value !is PcRemoteState.Streaming) {
            return
        }
        inputs.add(action, isMove = false)
    }

    private suspend fun beginStream(handle: SessionHandle) {
        frameJob?.cancel()
        frameJob = null
        _frame.value = null
        if (session !== handle) {
            return
        }
        if (!supported) {
            _state.value = PcRemoteState.Failed(appContext.getString(R.string.pc_unsupported))
            return
        }
        _state.value = PcRemoteState.Starting
        val info = try {
            handle.startPcControl(MAX_WIDTH.toUInt(), QUALITY.toUInt(), MAX_FPS.toUInt())
        } catch (error: CancellationException) {
            throw error
        } catch (error: Exception) {
            if (session === handle) {
                _state.value = failureState(error)
            }
            return
        }
        if (session !== handle) {
            return
        }
        streamOpen = true
        _state.value = PcRemoteState.Streaming(info)
        frameJob = scope.launch { readFrames(handle) }
    }

    private suspend fun endStream(command: Command.Stop) {
        frameJob?.cancel()
        frameJob = null
        _frame.value = null
        if (session !== command.handle) {
            if (command.restart) {
                val current = session
                if (current != null) {
                    beginStream(current)
                }
            }
            return
        }
        // Releases must reach the PC before it closes the stream.
        withTimeoutOrNull(RELEASE_WAIT_MS) { command.sent.await() }
        if (command.restart) {
            beginStream(command.handle)
            return
        }
        // A start() that ran after this stop() has set Starting; keep it.
        if (!wanted) {
            _state.value = PcRemoteState.Idle
        }
        if (!streamOpen) {
            return
        }
        streamOpen = false
        try {
            command.handle.stopPcControl()
        } catch (error: Exception) {
            Log.d(TAG, "PC stop not sent", error)
        }
    }

    private suspend fun readFrames(handle: SessionHandle) {
        try {
            while (scope.isActive) {
                val next = handle.nextPcFrame(FRAME_WAIT_MS) ?: continue
                if (session !== handle) {
                    break
                }
                val bitmap = BitmapFactory.decodeByteArray(next.jpeg, 0, next.jpeg.size)
                if (bitmap == null) {
                    Log.d(TAG, "PC frame did not decode")
                    continue
                }
                _frame.value = PcRemoteFrame(
                    seq = next.seq.toInt(),
                    width = next.width.toInt(),
                    height = next.height.toInt(),
                    bitmap = bitmap.asImageBitmap(),
                    bytes = next.jpeg.size,
                )
            }
        } catch (error: CancellationException) {
            throw error
        } catch (error: Exception) {
            if (session !== handle) {
                return
            }
            Log.w(TAG, "PC screen stream ended", error)
            _frame.value = null
            _state.value = failureState(error)
        }
    }

    private fun failureState(error: Exception): PcRemoteState {
        val detail = error.message.orEmpty()
        if (error is LinkException.Closed) {
            return PcRemoteState.Ended
        }
        if (detail.contains("Windows", ignoreCase = true)) {
            return PcRemoteState.Failed(appContext.getString(R.string.pc_unsupported))
        }
        return PcRemoteState.Failed(detail.ifBlank { appContext.getString(R.string.pc_failed) })
    }

    private companion object {
        const val TAG = "LinkForgePc"
        const val MAX_WIDTH = 1280
        const val QUALITY = 65
        const val MAX_FPS = 12
        const val FRAME_WAIT_MS = 1000u
        const val INPUT_QUEUE = 128
        const val RELEASE_WAIT_MS = 1_000L
    }
}
