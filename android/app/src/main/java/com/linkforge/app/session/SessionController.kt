package com.linkforge.app.session

import android.content.Context
import android.os.Build
import android.os.SystemClock
import android.util.Log as AndroidLog
import com.linkforge.app.BuildConfig
import com.linkforge.app.clipboard.ClipboardBridge
import com.linkforge.app.data.IdentityStore
import com.linkforge.app.data.Pin
import com.linkforge.app.data.PinStore
import com.linkforge.app.data.toPin
import com.linkforge.app.input.RemoteControl
import com.linkforge.app.input.TouchPoint
import com.linkforge.app.mirror.MirrorController
import com.linkforge.app.notifications.NotificationRelay
import com.linkforge.app.files.FileStore
import com.linkforge.app.photo.PhotoStore
import com.linkforge.app.service.LinkForgeService
import com.linkforge.app.sms.SmsStore
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.Job
import kotlinx.coroutines.SupervisorJob
import kotlinx.coroutines.delay
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.asStateFlow
import kotlinx.coroutines.isActive
import kotlinx.coroutines.launch
import kotlinx.coroutines.sync.Mutex
import kotlinx.coroutines.sync.withLock
import kotlinx.coroutines.withContext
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
) {

    private val appContext = context.applicationContext
    private val scope = CoroutineScope(SupervisorJob() + Dispatchers.IO)
    private val coreMutex = Mutex()

    @Volatile
    private var coreInstance: LinkForgeCore? = null

    @Volatile
    private var handle: SessionHandle? = null

    @Volatile
    private var probeJob: Job? = null

    private val _state = MutableStateFlow<ConnectionState>(ConnectionState.Idle)
    val state: StateFlow<ConnectionState> = _state.asStateFlow()

    /** Connect with a scanned QR URI. The secret is used once. */
    fun connectWithPairing(uri: String) {
        AndroidLog.i(TAG, "pairing requested")
        scope.launch {
            _state.value = ConnectionState.Connecting("Pairing…")
            try {
                AndroidLog.i(TAG, "starting the session service")
                LinkForgeService.start(appContext)
                AndroidLog.i(TAG, "parsing the pairing code")
                val pairing = parsePairingUri(uri)
                AndroidLog.i(TAG, "connecting to ${pairing.ip}:${pairing.port}")
                val session = ensureCore().connect(pairing.ip, pairing.port, null, uri)
                AndroidLog.i(TAG, "connected")
                adopt(session, pairing.ip, pairing.port.toInt())
            } catch (error: LinkException) {
                AndroidLog.e(TAG, "pairing failed", error)
                fail(error.message ?: "pairing failed")
            } catch (error: Throwable) {
                AndroidLog.e(TAG, "pairing failed", error)
                fail(error.message ?: "pairing failed")
            }
        }
    }

    /** Reconnect to a desktop that is already pinned. */
    fun connectPinned(pin: Pin) {
        if (pin.lastAddress.isBlank() || pin.lastPort == 0) {
            _state.value = ConnectionState.Failed(
                "No address stored for this desktop. Scan its QR code again.",
            )
            return
        }
        scope.launch {
            _state.value = ConnectionState.Connecting(pin.name)
            try {
                LinkForgeService.start(appContext)
                val session = ensureCore().connect(
                    pin.lastAddress,
                    pin.lastPort.toUShort(),
                    pin.fingerprint,
                    null,
                )
                adopt(session, pin.lastAddress, pin.lastPort)
            } catch (error: LinkException) {
                fail(error.message ?: "connection failed")
            } catch (error: Exception) {
                fail(error.message ?: "connection failed")
            }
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
                fail(error.message ?: "connection lost")
            }
        }
    }

    /**
     * Read this phone's clipboard and send it to the desktop. The user started
     * this from the foreground app, which is the only moment Android lets an
     * app read the clipboard without being the default input method.
     */
    fun sendClipboard() {
        val session = handle ?: return
        val text = clipboard.readText() ?: return
        scope.launch {
            try {
                session.sendClipboardContent(text)
            } catch (error: Exception) {
                AndroidLog.w(TAG, "clipboard send failed", error)
            }
        }
    }

    fun disconnect() {
        scope.launch {
            closeCurrent()
            _state.value = ConnectionState.Idle
            LinkForgeService.stop(appContext)
        }
    }

    private suspend fun adopt(session: SessionHandle, address: String, port: Int) {
        closeCurrent()
        val info = session.info()
        val pin = info.toPin(address, port, System.currentTimeMillis())
        pinStore.upsert(pin)
        handle = session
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
        _state.value = ConnectionState.Connected(info, session.rttMs().toLong())
        startProbes(session)
    }

    private fun handleEvent(session: SessionHandle, event: SessionEvent) {
        if (handle !== session) {
            return
        }
        when (event) {
            is SessionEvent.Connected -> {
                _state.value = ConnectionState.Connected(event.info, currentRtt())
            }
            is SessionEvent.Disconnected -> {
                NotificationRelay.setSink(null)
                SmsStore.setSink(null)
                mirror.onSessionClosed()
                FileStore.discardUploads()
                probeJob?.cancel()
                probeJob = null
                handle = null
                try {
                    session.close()
                } catch (_: Exception) {
                    // The native handle is already unusable after disconnect.
                }
                _state.value = ConnectionState.Failed(
                    event.reason.ifBlank { "session ended" },
                )
                LinkForgeService.stop(appContext)
            }
            is SessionEvent.DisplayRequested -> {
                mirror.onDisplayRequested(session, event.msgId, event.request)
            }
            is SessionEvent.DisplayEnded -> mirror.onDisplayEnded(event.sessionId, event.reason)
            is SessionEvent.VideoAdapt -> {
                mirror.onVideoAdapt(event.bitrateKbps, event.requestKeyframe)
            }
            is SessionEvent.Touch -> remote.onTouch(
                event.action.toInt(),
                event.pointers.map { pointer ->
                    TouchPoint(pointer.id.toInt(), pointer.x, pointer.y)
                },
                event.eventTimeMs.toLong(),
            )
            is SessionEvent.Scroll -> remote.onScroll(event.x, event.y, event.dx, event.dy)
            is SessionEvent.Key -> remote.onKey(
                event.keycode.toInt(),
                event.down,
                event.metaState.toInt(),
            )
            is SessionEvent.Text -> remote.onText(event.text)
            is SessionEvent.Clipboard -> clipboard.setText(event.text)
            is SessionEvent.NotificationDismiss -> {
                for (key in event.keys) {
                    val dismissed = NotificationRelay.dismiss(key)
                    AndroidLog.i(TAG, "dismiss key=$key ok=$dismissed")
                }
            }
            is SessionEvent.NotificationReply -> {
                NotificationRelay.reply(event.key, event.actionIndex.toInt(), event.text)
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
                                "",
                            )
                        }
                    } catch (error: Exception) {
                        AndroidLog.w(TAG, "photo chunk send failed", error)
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
            is SessionEvent.ControlMessage -> Unit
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
                session.sendSmsConversations(items)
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
                delay(PROBE_INTERVAL_MS)
                try {
                    val started = SystemClock.elapsedRealtime()
                    session.ping(System.currentTimeMillis().toULong())
                    updateRtt(SystemClock.elapsedRealtime() - started)
                } catch (error: Exception) {
                    fail(error.message ?: "connection lost")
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

    private suspend fun fail(message: String) {
        closeCurrent()
        _state.value = ConnectionState.Failed(message)
        // Do not stop the service here: it may not have reached
        // startForeground() yet, and stopping it first makes Android throw a
        // ForegroundServiceDidNotStartInTimeException. The service watches the
        // state and stops itself once it is running.
    }

    private suspend fun closeCurrent() {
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
                val deviceName = (Build.MODEL ?: "Android").take(64).ifBlank { "Android phone" }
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
        const val PROBE_INTERVAL_MS = 3_000L
    }
}
