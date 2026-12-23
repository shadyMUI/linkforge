package com.linkforge.app.session

import android.content.Context
import android.os.Build
import android.os.PowerManager
import android.os.SystemClock
import android.provider.Settings
import android.util.Log as AndroidLog
import androidx.core.content.edit
import com.linkforge.app.R
import com.linkforge.app.BuildConfig
import com.linkforge.app.clipboard.ClipboardBridge
import com.linkforge.app.data.DiscoveryController
import com.linkforge.app.data.IdentityStore
import com.linkforge.app.data.Pin
import com.linkforge.app.data.PinStore
import com.linkforge.app.data.toPin
import com.linkforge.app.input.RemoteControl
import com.linkforge.app.input.TouchPoint
import com.linkforge.app.mirror.MirrorController
import com.linkforge.app.notifications.NotificationRelay
import com.linkforge.app.files.FileStore
import com.linkforge.app.pc.PcCaret
import com.linkforge.app.pc.PcRemoteController
import com.linkforge.app.pc.PcViewMath
import com.linkforge.app.phone.PhoneFeatures
import com.linkforge.app.photo.PhotoStore
import com.linkforge.app.pro.ProManager
import com.linkforge.app.service.LinkForgeService
import com.linkforge.app.sms.SmsStore
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.Job
import kotlinx.coroutines.NonCancellable
import kotlinx.coroutines.SupervisorJob
import kotlinx.coroutines.channels.Channel
import kotlinx.coroutines.currentCoroutineContext
import kotlinx.coroutines.delay
import kotlinx.coroutines.ensureActive
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.asStateFlow
import kotlinx.coroutines.isActive
import kotlinx.coroutines.launch
import kotlinx.coroutines.sync.Mutex
import kotlinx.coroutines.sync.withLock
import kotlinx.coroutines.withContext
import kotlinx.coroutines.withTimeoutOrNull
import uniffi.linkforge_core.LinkException
import uniffi.linkforge_core.LinkForgeCore
import uniffi.linkforge_core.SessionEvent
import uniffi.linkforge_core.SessionHandle
import uniffi.linkforge_core.SessionInfo
import uniffi.linkforge_core.RemoteNotification
import uniffi.linkforge_core.SessionListener
import uniffi.linkforge_core.parsePairingUri

/** What the UI shows about the current session. */
sealed interface ConnectionState {
    data object Idle : ConnectionState
    data class Connecting(val label: String) : ConnectionState
    /** The desktop does not answer; the phone returns to it by itself. */
    data class Waiting(val label: String) : ConnectionState
    data class Connected(val info: SessionInfo, val rttMs: Long) : ConnectionState
    data class Failed(val message: String) : ConnectionState
}

/**
 * Owns the Rust core and the single live session.
 *
 * All core calls run on [Dispatchers.IO]; the UI observes [state] and never
 * touches UniFFI objects directly.
 */
class SessionController(
    context: Context,
    private val identityStore: IdentityStore,
    private val pinStore: PinStore,
    private val mirror: MirrorController,
    private val remote: RemoteControl,
    private val clipboard: ClipboardBridge,
    private val phone: PhoneFeatures,
    private val pro: ProManager,
    private val pcRemote: PcRemoteController,
) {

    private val appContext = context.applicationContext
    private val scope = CoroutineScope(SupervisorJob() + Dispatchers.IO)
    private val coreMutex = Mutex()
    private val lostMutex = Mutex()

    @Volatile
    private var coreInstance: LinkForgeCore? = null

    @Volatile
    private var handle: SessionHandle? = null

    @Volatile
    private var probeJob: Job? = null

    @Volatile
    private var reconnectJob: Job? = null

    /** Desktop of the live session; a lost link returns to it. */
    @Volatile
    private var currentPin: Pin? = null

    private val prefs = appContext.getSharedPreferences("linkforge_session", Context.MODE_PRIVATE)
    private val waker = LinkWaker(appContext)
    private val power = appContext.getSystemService(PowerManager::class.java)

    /**
     * True after a wanted disconnect, until the user connects again. It is kept
     * on disk: a restart of the phone must not undo the choice.
     */
    private var stayDisconnected: Boolean
        get() = prefs.getBoolean(KEY_STAY_DISCONNECTED, false)
        set(value) = prefs.edit { putBoolean(KEY_STAY_DISCONNECTED, value) }

    /** The desktop ended the session on purpose. */
    @Volatile
    private var closedByPeer = false

    private val _state = MutableStateFlow<ConnectionState>(ConnectionState.Idle)
    val state: StateFlow<ConnectionState> = _state.asStateFlow()

    /** An image announced by the desktop; its bytes follow on a stream. */
    private class IncomingImage(
        val session: SessionHandle,
        val event: SessionEvent.ClipboardImage,
    )

    private val incomingImages = Channel<IncomingImage>(Channel.UNLIMITED)

    init {
        // The streams carry no name of their image, so take them one at a
        // time and in the order of the announcements.
        scope.launch {
            for (image in incomingImages) {
                receiveImage(image)
            }
        }
        // A phone-started Pro Mode server shares its token with the desktop.
        pro.onTokenChanged = { token -> sendProToken(token) }
    }

    /** Connect with a scanned QR URI. The secret is used once. */
    fun connectWithPairing(uri: String) {
        AndroidLog.i(TAG, "pairing requested")
        // Set this first: a Disconnect tapped now must have the last word.
        _state.value = ConnectionState.Connecting("")
        reconnectJob?.cancel()
        reconnectJob = scope.launch {
            try {
                AndroidLog.i(TAG, "starting the session service")
                LinkForgeService.start(appContext)
                AndroidLog.i(TAG, "parsing the pairing code")
                val pairing = parsePairingUri(uri)
                AndroidLog.i(TAG, "connecting to ${pairing.ip}:${pairing.port}")
                val session = ensureCore().connect(pairing.ip, pairing.port, null, uri)
                AndroidLog.i(TAG, "connected")
                adopt(session, pairing.ip, pairing.port.toInt())
            } catch (error: CancellationException) {
                AndroidLog.i(TAG, "pairing cancelled")
                throw error
            } catch (error: Throwable) {
                // The user may have tapped Disconnect while this failed.
                ensureActive()
                AndroidLog.e(TAG, "pairing failed", error)
                fail(failureText(error))
            }
        }
    }

    /** Connect to a desktop that is already pinned, and keep trying. */
    fun connectPinned(pin: Pin) {
        stayDisconnected = false
        begin(pin)
        LinkForgeService.start(appContext)
    }

    /**
     * Return to the last desktop, unless the user disconnected. The app, the
     * service and [com.linkforge.app.service.StartReceiver] all call this.
     */
    fun connectLast(startService: Boolean = true) {
        when (_state.value) {
            is ConnectionState.Connected -> return
            is ConnectionState.Connecting, is ConnectionState.Waiting -> {
                waker.wake()
                return
            }
            is ConnectionState.Idle, is ConnectionState.Failed -> Unit
        }
        val pin = pinStore.all().maxByOrNull { it.pairedAtEpochMs }
        if (pin == null || stayDisconnected) {
            return
        }
        begin(pin)
        if (startService) {
            try {
                LinkForgeService.start(appContext)
            } catch (error: IllegalStateException) {
                // Android can refuse a start from the background. The link
                // still works until the system needs the memory.
                AndroidLog.w(TAG, "service start refused", error)
            }
        }
    }

    /** Try again now instead of at the next interval. */
    fun retryNow() = waker.wake()

    private fun begin(pin: Pin) {
        // Set this first: the service stops itself while nothing happens.
        _state.value = ConnectionState.Connecting(pin.name)
        reconnectJob?.cancel()
        reconnectJob = scope.launch {
            closeCurrent()
            reconnect(pin)
        }
    }

    /** Measure one round trip now. */
    fun pingNow() {
        val session = handle ?: return
        scope.launch {
            try {
                val started = SystemClock.elapsedRealtime()
                session.ping(System.currentTimeMillis().toULong())
                val rtt = SystemClock.elapsedRealtime() - started
                updateRtt(rtt)
            } catch (error: Exception) {
                lost(session, error.message ?: "connection lost")
            }
        }
    }

    /**
     * Read this phone's clipboard and send it to the desktop: an image when
     * one is copied, otherwise text. The user started this from the foreground
     * app, which is the only moment Android lets an app read the clipboard
     * without being the default input method.
     */
    fun sendClipboard() {
        val session = handle ?: return
        scope.launch {
            try {
                val sensitive = clipboard.isSensitive()
                val image = clipboard.readImage()
                if (image != null) {
                    session.sendClipboardImage(image.mime, image.bytes, sensitive)
                } else {
                    val text = clipboard.readText() ?: return@launch
                    session.sendClipboardContent(text, sensitive)
                }
            } catch (error: Exception) {
                AndroidLog.w(TAG, "clipboard send failed", error)
            }
        }
    }

    fun disconnect() {
        reconnectJob?.cancel()
        currentPin = null
        stayDisconnected = true
        // A new connect cancels this job too.
        reconnectJob = scope.launch {
            // A connect that is just finishing holds this lock: close its
            // session after it, and take back what it stored.
            lostMutex.withLock {
                currentPin = null
                stayDisconnected = true
                closeCurrent()
                ensureActive()
                _state.value = ConnectionState.Idle
                LinkForgeService.stop(appContext)
            }
        }
    }

    /**
     * Make [session] the live one, unless the job that connected it was
     * cancelled meanwhile: then close the session.
     */
    private suspend fun adopt(session: SessionHandle, address: String, port: Int) {
        try {
            lostMutex.withLock {
                currentCoroutineContext().ensureActive()
                attach(session, address, port)
            }
        } catch (error: CancellationException) {
            if (handle !== session) {
                discard(session)
            }
            throw error
        }
    }

    /** Close a session that never became the live one. */
    private suspend fun discard(session: SessionHandle) = withContext(NonCancellable) {
        try {
            session.close("cancelled")
        } catch (error: Exception) {
            AndroidLog.d(TAG, "cancelled session not closed cleanly", error)
        }
        session.close()
    }

    private suspend fun attach(session: SessionHandle, address: String, port: Int) {
        closeCurrent()
        val info = session.info()
        val pin = info.toPin(address, port, System.currentTimeMillis())
        pinStore.upsert(pin)
        currentPin = pin
        stayDisconnected = false
        closedByPeer = false
        handle = session
        pcRemote.attach(session, info.pcRemoteAvailable)
        session.listen(object : SessionListener {
            override fun onEvent(event: SessionEvent) {
                handleEvent(session, event)
            }
        })
        // The phone sends the full list on connect and after each change.
        NotificationRelay.setSink { items -> sendNotifications(session, items) }
        SmsStore.attach(appContext)
        SmsStore.setSink { items -> sendConversations(session, items) }
        PhotoStore.attach(appContext)
        phone.start(session, scope)
        _state.value = ConnectionState.Connected(info, session.rttMs().toLong())
        startProbes(session)
        scope.launch { syncProToken(session) }
    }

    /** Tell the desktop which shell token the phone holds, or that none runs. */
    private fun sendProToken(token: String?) {
        val session = handle ?: return
        scope.launch {
            try {
                session.sendProShellToken(token ?: "")
            } catch (error: Exception) {
                AndroidLog.d(TAG, "pro token not sent", error)
            }
        }
    }

    private suspend fun syncProToken(session: SessionHandle) {
        try {
            session.sendProShellToken(pro.currentToken() ?: "")
        } catch (error: Exception) {
            AndroidLog.d(TAG, "pro token not synced", error)
        }
    }

    private fun handleEvent(session: SessionHandle, event: SessionEvent) {
        if (handle !== session || phone.handle(session, scope, event)) {
            return
        }
        when (event) {
            is SessionEvent.Connected -> {
                _state.value = ConnectionState.Connected(event.info, currentRtt())
                scope.launch { syncProToken(session) }
            }
            is SessionEvent.Disconnected -> {
                scope.launch { lost(session, event.reason.ifBlank { "session ended" }) }
            }
            is SessionEvent.PeerClosed -> {
                // A desktop that restarts comes back; a user who pressed
                // "Disconnect" there does not want the phone to return.
                closedByPeer = event.reason != REASON_RESTART
                scope.launch { lost(session, "The desktop ended the session.") }
            }
            is SessionEvent.DisplayRequested -> {
                mirror.onDisplayRequested(session, event.msgId, event.request)
            }
            is SessionEvent.DisplayEnded -> mirror.onDisplayEnded(event.sessionId, event.reason)
            is SessionEvent.VideoAdapt -> {
                mirror.onVideoAdapt(event.sessionId, event.bitrateKbps, event.requestKeyframe)
            }
            is SessionEvent.ScreenPowerRequested -> {
                scope.launch {
                    val error = when {
                        // Pro writes to the shell socket: keep it off the main thread.
                        mirror.hasProWindows() -> mirror.setProScreenPower(event.off)
                        // Base adds or removes an accessibility overlay on the main thread.
                        mirror.hasBaseWindow() -> withContext(Dispatchers.Main) {
                            val overlay = remote.setScreenOff(event.off)
                            if (overlay.isEmpty()) {
                                mirror.setBaseScreenOff(event.off)
                            }
                            overlay
                        }
                        event.off -> "No screen is being shared."
                        else -> ""
                    }
                    try {
                        session.replyScreenPower(event.msgId, error)
                    } catch (failure: Exception) {
                        AndroidLog.d(TAG, "screen power reply failed", failure)
                    }
                }
            }
            is SessionEvent.PcCaret -> pcRemote.onCaret(
                event.streamId,
                PcCaret(
                    visible = event.visible,
                    spot = PcViewMath.Spot(event.x, event.y, event.height),
                    tap = event.tap.toInt(),
                ),
            )
            is SessionEvent.Touch -> remote.onTouch(
                event.sessionTag.toInt(),
                event.action.toInt(),
                event.pointers.map { pointer ->
                    TouchPoint(pointer.id.toInt(), pointer.x, pointer.y)
                },
                event.eventTimeMs.toLong(),
            )
            is SessionEvent.Scroll -> remote.onScroll(
                event.sessionTag.toInt(),
                event.x,
                event.y,
                event.dx,
                event.dy,
            )
            is SessionEvent.Key -> remote.onKey(
                event.sessionTag.toInt(),
                event.keycode.toInt(),
                event.down,
                event.metaState.toInt(),
            )
            is SessionEvent.Text -> remote.onText(event.sessionTag.toInt(), event.text)
            is SessionEvent.Clipboard -> clipboard.setText(event.text, event.sensitive)
            is SessionEvent.ClipboardImage -> {
                incomingImages.trySend(IncomingImage(session, event))
            }
            is SessionEvent.NotificationDismiss -> {
                for (key in event.keys) {
                    val dismissed = NotificationRelay.dismiss(key)
                    AndroidLog.i(TAG, "dismiss key=$key ok=$dismissed")
                }
            }
            is SessionEvent.NotificationReply -> {
                val sent = NotificationRelay.reply(
                    event.key,
                    event.actionIndex.toInt(),
                    event.text,
                )
                if (!sent) {
                    // The event has no message id, so the desktop cannot be told.
                    AndroidLog.w(TAG, "notification reply not sent key=${event.key}")
                }
            }
            is SessionEvent.SmsListRequest -> {
                scope.launch {
                    sendConversations(
                        session,
                        SmsStore.conversations(event.limit.toInt()),
                    )
                }
            }
            is SessionEvent.SmsThreadRequest -> {
                scope.launch {
                    try {
                        session.sendSmsThread(
                            event.threadId,
                            SmsStore.thread(event.threadId, event.pageSize.toInt()),
                            false,
                        )
                    } catch (error: Exception) {
                        AndroidLog.w(TAG, "thread send failed", error)
                    }
                }
            }
            is SessionEvent.SmsSendRequest -> {
                scope.launch {
                    val error = SmsStore.send(event.recipients, event.body)
                    AndroidLog.i(
                        TAG,
                        "sms send token=${event.clientToken} ok=${error.isEmpty()}",
                    )
                    try {
                        session.sendSmsResult(event.clientToken, 0L, event.threadId, error)
                    } catch (failure: Exception) {
                        AndroidLog.w(TAG, "send result failed", failure)
                    }
                }
            }
            is SessionEvent.MediaPageRequested -> {
                scope.launch {
                    val (photos, next) = PhotoStore.page(
                        event.limit.toInt(),
                        event.pageToken,
                    )
                    try {
                        session.sendMediaPage(event.msgId, photos, next)
                    } catch (error: Exception) {
                        AndroidLog.w(TAG, "photo page send failed", error)
                    }
                }
            }
            is SessionEvent.ThumbnailRequested -> {
                scope.launch {
                    val thumb = PhotoStore.thumbnail(event.mediaId, event.maxDim.toInt())
                    try {
                        if (thumb == null) {
                            session.sendThumbnail(
                                event.msgId,
                                event.mediaId,
                                "",
                                0u,
                                0u,
                                ByteArray(0),
                            )
                        } else {
                            session.sendThumbnail(
                                event.msgId,
                                event.mediaId,
                                thumb.mime,
                                thumb.width.toUInt(),
                                thumb.height.toUInt(),
                                thumb.bytes,
                            )
                        }
                    } catch (error: Exception) {
                        AndroidLog.w(TAG, "thumbnail send failed", error)
                    }
                }
            }
            is SessionEvent.MediaChunkRequested -> {
                scope.launch {
                    val chunk = PhotoStore.readChunk(
                        event.mediaId,
                        event.offset.toLong(),
                        event.maxBytes.toInt(),
                    )
                    try {
                        if (chunk == null) {
                            session.sendMediaChunk(
                                event.msgId,
                                event.transferId,
                                event.offset,
                                "",
                                ByteArray(0),
                                true,
                                0uL,
                                0uL,
                                "Cannot read this photo.",
                            )
                        } else {
                            session.sendMediaChunk(
                                event.msgId,
                                event.transferId,
                                event.offset,
                                chunk.mime,
                                chunk.bytes,
                                chunk.last,
                                chunk.totalBytes.toULong(),
                                chunk.mtimeUnixMs.toULong(),
                                "",
                            )
                        }
                    } catch (error: Exception) {
                        AndroidLog.w(TAG, "photo chunk send failed", error)
                    }
                }
            }
            is SessionEvent.MediaDeleteRequested -> {
                scope.launch {
                    val error = PhotoStore.delete(event.mediaId)
                    try {
                        session.sendMediaDelete(event.msgId, event.mediaId, error)
                    } catch (failure: Exception) {
                        AndroidLog.w(TAG, "photo delete reply failed", failure)
                    }
                }
            }
            is SessionEvent.FileListRequested -> {
                scope.launch {
                    val listing = if (FileStore.hasAccess(appContext)) {
                        FileStore.list(event.path)
                    } else {
                        null
                    }
                    try {
                        if (listing == null) {
                            val reason = if (FileStore.hasAccess(appContext)) {
                                "This folder is not available."
                            } else {
                                "Allow all files access on the phone to browse folders."
                            }
                            session.sendFileList(
                                event.msgId,
                                event.path,
                                emptyList(),
                                0uL,
                                false,
                                reason,
                            )
                        } else {
                            session.sendFileList(
                                event.msgId,
                                listing.path,
                                listing.entries,
                                listing.freeBytes.coerceAtLeast(0).toULong(),
                                listing.writable,
                                "",
                            )
                        }
                    } catch (error: Exception) {
                        AndroidLog.w(TAG, "file list send failed", error)
                    }
                }
            }
            is SessionEvent.FileChunkRequested -> {
                scope.launch {
                    val chunk = FileStore.readChunk(
                        event.path,
                        event.offset.toLong(),
                        event.maxBytes.toInt(),
                    )
                    try {
                        if (chunk == null) {
                            session.sendFileChunk(
                                event.msgId,
                                event.transferId,
                                0u,
                                event.offset,
                                ByteArray(0),
                                true,
                                0uL,
                                0uL,
                                "Cannot read this file.",
                            )
                        } else {
                            session.sendFileChunk(
                                event.msgId,
                                event.transferId,
                                0u,
                                event.offset,
                                chunk.bytes,
                                chunk.last,
                                chunk.totalBytes.toULong(),
                                chunk.mtimeUnixMs.toULong(),
                                "",
                            )
                        }
                    } catch (error: Exception) {
                        AndroidLog.w(TAG, "file chunk send failed", error)
                    }
                }
            }
            is SessionEvent.FileRenameRequested -> {
                scope.launch {
                    try {
                        val newPath = FileStore.rename(event.path, event.newName)
                        session.sendFileOpResult(event.msgId, event.opId, newPath, "")
                    } catch (error: Exception) {
                        AndroidLog.w(TAG, "file rename failed", error)
                        try {
                            session.sendFileOpResult(
                                event.msgId,
                                event.opId,
                                event.path,
                                error.message ?: "Cannot rename this file.",
                            )
                        } catch (failure: Exception) {
                            AndroidLog.w(TAG, "file rename reply failed", failure)
                        }
                    }
                }
            }
            is SessionEvent.FileDeleteRequested -> {
                scope.launch {
                    try {
                        FileStore.delete(event.path, event.recursive)
                        session.sendFileOpResult(event.msgId, event.opId, event.path, "")
                    } catch (error: Exception) {
                        AndroidLog.w(TAG, "file delete failed", error)
                        try {
                            session.sendFileOpResult(
                                event.msgId,
                                event.opId,
                                event.path,
                                error.message ?: "Cannot delete this file.",
                            )
                        } catch (failure: Exception) {
                            AndroidLog.w(TAG, "file delete reply failed", failure)
                        }
                    }
                }
            }
            is SessionEvent.FileChunkReceived -> {
                scope.launch {
                    val written = try {
                        FileStore.writeChunk(
                            event.transferId,
                            event.targetDir,
                            event.fileName,
                            event.offset.toLong(),
                            event.data,
                            event.last,
                        )
                    } catch (error: Exception) {
                        AndroidLog.w(TAG, "file write failed", error)
                        try {
                            session.sendFileAck(
                                event.msgId,
                                event.transferId,
                                event.seq,
                                0uL,
                                error.message ?: "Cannot write the file.",
                            )
                        } catch (failure: Exception) {
                            AndroidLog.w(TAG, "file ack failed", failure)
                        }
                        return@launch
                    }
                    try {
                        session.sendFileAck(
                            event.msgId,
                            event.transferId,
                            event.seq,
                            written.toULong(),
                            "",
                        )
                    } catch (error: Exception) {
                        AndroidLog.w(TAG, "file ack failed", error)
                    }
                }
            }
            else -> Unit
        }
    }

    private suspend fun receiveImage(image: IncomingImage) {
        val event = image.event
        if (handle !== image.session) {
            return
        }
        try {
            val bytes = image.session.acceptClipboardImage(event.byteLength, event.blobHash)
            clipboard.setImage(event.mime, bytes, event.sensitive)
        } catch (error: CancellationException) {
            throw error
        } catch (error: Exception) {
            AndroidLog.w(TAG, "clipboard image receive failed", error)
        }
    }

    private fun sendConversations(
        session: SessionHandle,
        items: List<uniffi.linkforge_core.RemoteConversation>,
    ) {
        if (handle !== session) {
            return
        }
        scope.launch {
            try {
                session.sendSmsConversations(
                    items.map { it.copy(displayName = phone.nameOf(it.address)) },
                )
            } catch (error: Exception) {
                AndroidLog.w(TAG, "conversation send failed", error)
            }
        }
    }

    private fun sendNotifications(session: SessionHandle, items: List<RemoteNotification>) {
        if (handle !== session) {
            return
        }
        scope.launch {
            try {
                session.sendNotifications(items)
            } catch (error: Exception) {
                AndroidLog.w(TAG, "notification send failed", error)
            }
        }
    }

    private fun startProbes(session: SessionHandle) {
        probeJob?.cancel()
        probeJob = scope.launch {
            while (isActive) {
                delay(if (power.isInteractive) PROBE_INTERVAL_MS else PROBE_ASLEEP_MS)
                try {
                    val started = SystemClock.elapsedRealtime()
                    session.ping(System.currentTimeMillis().toULong())
                    updateRtt(SystemClock.elapsedRealtime() - started)
                } catch (error: CancellationException) {
                    throw error
                } catch (error: Exception) {
                    // A new job: this one is cancelled while the link closes.
                    scope.launch { lost(session, error.message ?: "connection lost") }
                    return@launch
                }
            }
        }
    }

    private fun updateRtt(rttMs: Long) {
        val current = _state.value
        if (current is ConnectionState.Connected) {
            _state.value = current.copy(rttMs = rttMs)
        }
    }

    private fun currentRtt(): Long = handle?.let {
        try {
            it.rttMs().toLong()
        } catch (error: Exception) {
            0L
        }
    } ?: 0L

    /** The live link ended. Return to the same desktop unless it said goodbye. */
    private suspend fun lost(session: SessionHandle, message: String) = lostMutex.withLock {
        // A failed probe and the end of the session both report one lost link.
        if (handle !== session) {
            return@withLock
        }
        val pin = currentPin
        if (pin == null || closedByPeer) {
            // Somebody pressed "Disconnect" on the desktop: not an error.
            currentPin = null
            stayDisconnected = true
            closeCurrent()
            _state.value = ConnectionState.Idle
            LinkForgeService.stop(appContext)
            return@withLock
        }
        AndroidLog.i(TAG, "link lost, reconnecting: $message")
        // Set this first: the service stops itself on any other state.
        _state.value = ConnectionState.Connecting(pin.name)
        closeCurrent()
        reconnectJob?.cancel()
        reconnectJob = scope.launch { reconnect(pin) }
    }

    /**
     * Connect to [pin] and do not give up: the desktop may be off all night and
     * the phone may leave the house. The first minutes are busy; after that the
     * phone sleeps between the tries and [LinkWaker] ends a wait early.
     */
    private suspend fun reconnect(pin: Pin) = waker.listening {
        var target = pin
        var failures = 0
        var wait = RECONNECT_FIRST_MS
        var busyUntil = SystemClock.elapsedRealtime() + RECONNECT_BUSY_MS
        while (true) {
            val session = tryConnect(target)
            if (session != null) {
                adopt(session, target.lastAddress, target.lastPort)
                AndroidLog.i(TAG, "connected")
                break
            }
            failures += 1
            if (failures % FAILURES_BEFORE_SEARCH == 0) {
                target = DiscoveryController.find(appContext, target) ?: target
            }
            val busy = SystemClock.elapsedRealtime() < busyUntil
            _state.value = if (busy) {
                ConnectionState.Connecting(pin.name)
            } else {
                ConnectionState.Waiting(pin.name)
            }
            val pause = when {
                busy -> wait
                power.isInteractive -> RECONNECT_AWAKE_MS
                else -> RECONNECT_WAITING_MS
            }
            if (waker.await(pause)) {
                wait = RECONNECT_FIRST_MS
                busyUntil = maxOf(busyUntil, SystemClock.elapsedRealtime() + RECONNECT_WOKEN_MS)
            } else {
                wait = (wait * 2).coerceAtMost(RECONNECT_MAX_MS)
            }
        }
    }

    private suspend fun tryConnect(pin: Pin): SessionHandle? {
        if (pin.lastAddress.isBlank() || pin.lastPort == 0) {
            return null
        }
        return try {
            // Without a limit one try waits 30 s for a desktop that is still
            // starting, and misses the moment when it is ready.
            withTimeoutOrNull(RECONNECT_TRY_MS) {
                ensureCore().connect(
                    pin.lastAddress,
                    pin.lastPort.toUShort(),
                    pin.fingerprint,
                    null,
                )
            }
        } catch (error: CancellationException) {
            throw error
        } catch (error: Exception) {
            AndroidLog.i(TAG, "connect failed: ${error.message}")
            null
        }
    }

    /**
     * The core reports errors in English. Say the usual ones in the user's
     * language and keep the technical text of any other.
     */
    private fun failureText(error: Throwable): String {
        val detail = error.message.orEmpty()
        return when {
            error is LinkException.Timeout -> appContext.getString(R.string.failed_no_answer)
            error is LinkException.Closed -> appContext.getString(R.string.failed_closed)
            error is LinkException.InvalidArgument || "pairing" in detail ->
                appContext.getString(R.string.failed_code)
            else -> detail.ifBlank { appContext.getString(R.string.failed_no_answer) }
        }
    }

    private suspend fun fail(message: String) {
        closeCurrent()
        _state.value = ConnectionState.Failed(message)
        // Do not stop the service here: it may not have reached
        // startForeground() yet, and stopping it first makes Android throw a
        // ForegroundServiceDidNotStartInTimeException. The service watches the
        // state and stops itself once it is running.
    }

    private suspend fun closeCurrent() {
        phone.stop()
        pcRemote.detach()
        NotificationRelay.setSink(null)
        SmsStore.setSink(null)
        mirror.onSessionClosed()
        FileStore.discardUploads()
        probeJob?.cancel()
        probeJob = null
        val current = handle ?: return
        handle = null
        try {
            current.close("replaced")
        } catch (_: Exception) {
            // The peer may already be gone; the local handle is freed below.
        }
        current.close()
    }

    private suspend fun ensureCore(): LinkForgeCore {
        coreInstance?.let { return it }
        return coreMutex.withLock {
            coreInstance ?: withContext(Dispatchers.IO) {
                // The name the user gave the phone, then the model code.
                val deviceName = listOf(
                    Settings.Global.getString(
                        appContext.contentResolver,
                        Settings.Global.DEVICE_NAME,
                    ),
                    Build.MODEL,
                ).firstOrNull { !it.isNullOrBlank() }?.take(64) ?: "Android phone"
                val stored = identityStore.load()
                val created = if (stored != null) {
                    LinkForgeCore.fromStoredIdentity(
                        stored.pkcs8,
                        stored.cert,
                        deviceName,
                        "android",
                        Build.VERSION.SDK_INT.toUInt(),
                        BuildConfig.VERSION_NAME,
                    )
                } else {
                    LinkForgeCore(
                        deviceName,
                        "android",
                        Build.VERSION.SDK_INT.toUInt(),
                        BuildConfig.VERSION_NAME,
                    ).also { identityStore.save(it.exportIdentity()) }
                }
                coreInstance = created
                created
            }
        }
    }

    private companion object {
        const val TAG = "LinkForgeSession"
        const val KEY_STAY_DISCONNECTED = "stay_disconnected"
        const val PROBE_INTERVAL_MS = 3_000L

        /** Fewer probes while nobody looks at the phone. */
        const val PROBE_ASLEEP_MS = 15_000L
        const val RECONNECT_FIRST_MS = 1_000L
        const val RECONNECT_MAX_MS = 5_000L
        const val RECONNECT_TRY_MS = 6_000L

        /** Time of quick tries after the link broke. */
        const val RECONNECT_BUSY_MS = 2 * 60_000L

        /** Time of quick tries after a signal of [LinkWaker]. */
        const val RECONNECT_WOKEN_MS = 20_000L

        /** Pause between two tries while somebody uses the phone. */
        const val RECONNECT_AWAKE_MS = 10_000L

        /** Pause between two tries while the desktop stays away. */
        const val RECONNECT_WAITING_MS = 60_000L

        /** The desktop may have a new address after some failures. */
        const val FAILURES_BEFORE_SEARCH = 3

        /** Sent by the desktop when its service stops, not its user. */
        const val REASON_RESTART = "daemon stopped"
    }
}
