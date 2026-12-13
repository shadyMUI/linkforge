package com.linkforge.app.sms

import android.Manifest
import android.app.Activity
import android.app.PendingIntent
import android.content.BroadcastReceiver
import android.content.Context
import android.content.Intent
import android.content.IntentFilter
import android.content.pm.PackageManager
import android.database.ContentObserver
import android.os.Build
import android.os.Handler
import android.os.Looper
import android.provider.Telephony
import android.telephony.SmsManager
import android.util.Log
import androidx.core.content.ContextCompat
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.CompletableDeferred
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.SupervisorJob
import kotlinx.coroutines.delay
import kotlinx.coroutines.launch
import kotlinx.coroutines.withTimeoutOrNull
import uniffi.linkforge_core.RemoteConversation
import uniffi.linkforge_core.RemoteSms
import java.util.UUID
import java.util.concurrent.atomic.AtomicInteger

/**
 * Reads and sends texts for the desktop.
 *
 * The phone keeps the database: the desktop asks for a list, then for one
 * thread, and the desktop never stores a copy. A change observer pushes a new
 * conversation list, so a text that arrives while the panel is open shows up
 * without a refresh.
 */
object SmsStore {

    private const val TAG = "LinkForgeSms"
    private const val MAX_SCAN = 5000
    private const val SNIPPET_CHARS = 200

    private val scope = CoroutineScope(SupervisorJob() + Dispatchers.IO)

    @Volatile
    private var appContext: Context? = null

    private var observer: ContentObserver? = null

    @Volatile
    private var sink: ((List<RemoteConversation>) -> Unit)? = null

    /** Watch the SMS database once; safe to call many times. */
    @Synchronized
    fun attach(context: Context) {
        val app = appContext ?: context.applicationContext.also { appContext = it }
        watch(app)
    }

    /** Register the change observer once the SMS permission exists. */
    private fun watch(context: Context) {
        if (observer != null || !hasPermission(context)) {
            return
        }
        val watcher = object : ContentObserver(Handler(Looper.getMainLooper())) {
            override fun onChange(selfChange: Boolean) {
                publish()
            }
        }
        try {
            context.contentResolver.registerContentObserver(
                Telephony.Sms.CONTENT_URI,
                true,
                watcher,
            )
            observer = watcher
        } catch (error: SecurityException) {
            Log.w(TAG, "cannot watch the SMS database", error)
        }
    }

    /** True when the app may read and send texts. */
    fun hasPermission(context: Context): Boolean {
        val read = ContextCompat.checkSelfPermission(context, Manifest.permission.READ_SMS)
        val send = ContextCompat.checkSelfPermission(context, Manifest.permission.SEND_SMS)
        return read == PackageManager.PERMISSION_GRANTED && send == PackageManager.PERMISSION_GRANTED
    }

    /** Set the desktop sender, or clear it when the session ends. */
    @Synchronized
    fun setSink(newSink: ((List<RemoteConversation>) -> Unit)?) {
        sink = newSink
        if (newSink != null) {
            appContext?.let(::watch)
            scope.launch { newSink(conversations(MAX_CONVERSATIONS)) }
        }
    }

    /** Send the list again, for example after the user grants SMS access. */
    fun refresh() {
        publish()
    }

    /** Conversations, newest first. Empty when the user has not granted access. */
    fun conversations(limit: Int): List<RemoteConversation> {
        val context = appContext ?: return emptyList()
        if (!hasPermission(context)) {
            return emptyList()
        }
        val projection = arrayOf(
            Telephony.Sms.THREAD_ID,
            Telephony.Sms.ADDRESS,
            Telephony.Sms.BODY,
            Telephony.Sms.DATE,
            Telephony.Sms.READ,
        )
        val rows = ArrayList<RemoteConversation>()
        val seen = HashSet<Long>()
        val unread = HashMap<Long, Int>()
        try {
            context.contentResolver.query(
                Telephony.Sms.CONTENT_URI,
                projection,
                null,
                null,
                "${Telephony.Sms.DATE} DESC",
            )?.use { cursor ->
                val threadIndex = cursor.getColumnIndexOrThrow(Telephony.Sms.THREAD_ID)
                val addressIndex = cursor.getColumnIndexOrThrow(Telephony.Sms.ADDRESS)
                val bodyIndex = cursor.getColumnIndexOrThrow(Telephony.Sms.BODY)
                val dateIndex = cursor.getColumnIndexOrThrow(Telephony.Sms.DATE)
                val readIndex = cursor.getColumnIndexOrThrow(Telephony.Sms.READ)
                var scanned = 0
                while (cursor.moveToNext() && scanned < MAX_SCAN) {
                    scanned++
                    val threadId = cursor.getLong(threadIndex)
                    if (cursor.getInt(readIndex) == 0) {
                        unread[threadId] = (unread[threadId] ?: 0) + 1
                    }
                    if (threadId in seen || rows.size >= limit) {
                        continue
                    }
                    seen.add(threadId)
                    rows.add(
                        RemoteConversation(
                            threadId = threadId,
                            address = cursor.getString(addressIndex) ?: "",
                            displayName = "",
                            snippet = (cursor.getString(bodyIndex) ?: "")
                                .trim()
                                .take(SNIPPET_CHARS),
                            lastMessageUnixMs = cursor.getLong(dateIndex).toULong(),
                            unreadCount = 0u,
                        ),
                    )
                }
            }
        } catch (error: SecurityException) {
            Log.w(TAG, "cannot read the SMS database", error)
            return emptyList()
        }
        return rows.map { row ->
            row.copy(unreadCount = ((unread[row.threadId] ?: 0)).toUInt())
        }
    }

    /** The newest messages of one conversation, oldest first. */
    fun thread(threadId: Long, limit: Int): List<RemoteSms> {
        val context = appContext ?: return emptyList()
        if (!hasPermission(context)) {
            return emptyList()
        }
        val projection = arrayOf(
            Telephony.Sms._ID,
            Telephony.Sms.THREAD_ID,
            Telephony.Sms.ADDRESS,
            Telephony.Sms.BODY,
            Telephony.Sms.DATE,
            Telephony.Sms.TYPE,
        )
        val rows = ArrayList<RemoteSms>()
        try {
            context.contentResolver.query(
                Telephony.Sms.CONTENT_URI,
                projection,
                "${Telephony.Sms.THREAD_ID} = ?",
                arrayOf(threadId.toString()),
                "${Telephony.Sms.DATE} DESC",
            )?.use { cursor ->
                val idIndex = cursor.getColumnIndexOrThrow(Telephony.Sms._ID)
                val threadIndex = cursor.getColumnIndexOrThrow(Telephony.Sms.THREAD_ID)
                val addressIndex = cursor.getColumnIndexOrThrow(Telephony.Sms.ADDRESS)
                val bodyIndex = cursor.getColumnIndexOrThrow(Telephony.Sms.BODY)
                val dateIndex = cursor.getColumnIndexOrThrow(Telephony.Sms.DATE)
                val typeIndex = cursor.getColumnIndexOrThrow(Telephony.Sms.TYPE)
                while (cursor.moveToNext() && rows.size < limit) {
                    rows.add(
                        RemoteSms(
                            messageId = cursor.getLong(idIndex),
                            threadId = cursor.getLong(threadIndex),
                            address = cursor.getString(addressIndex) ?: "",
                            incoming = cursor.getInt(typeIndex) == Telephony.Sms.MESSAGE_TYPE_INBOX,
                            body = cursor.getString(bodyIndex) ?: "",
                            timestampUnixMs = cursor.getLong(dateIndex).toULong(),
                        ),
                    )
                }
            }
        } catch (error: SecurityException) {
            Log.w(TAG, "cannot read one conversation", error)
            return emptyList()
        }
        rows.reverse()
        return rows
    }

    /**
     * Send one text to every recipient and wait until the phone's radio has
     * taken it. Returns an empty string on success.
     */
    suspend fun send(recipients: List<String>, body: String): String {
        val context = appContext ?: return "The phone app is not ready."
        if (!hasPermission(context)) {
            return "Allow SMS access on the phone first."
        }
        val numbers = recipients.map { it.trim() }.filter { it.isNotEmpty() }
        if (numbers.isEmpty()) {
            return "This conversation has no phone number."
        }
        val manager = smsManager(context) ?: return "The phone has no SMS service."
        return try {
            for (number in numbers) {
                val error = sendOne(context, manager, number, body)
                if (error.isNotEmpty()) {
                    return error
                }
            }
            ""
        } catch (error: CancellationException) {
            throw error
        } catch (error: Exception) {
            Log.w(TAG, "send failed", error)
            error.message ?: "The phone could not send the message."
        }
    }

    /** Send one text, in several parts when it is long. */
    private suspend fun sendOne(
        context: Context,
        manager: SmsManager,
        number: String,
        body: String,
    ): String {
        val parts = manager.divideMessage(body)
        val action = "${context.packageName}.SMS_SENT.${UUID.randomUUID()}"
        val outcome = CompletableDeferred<String>()
        val waiting = AtomicInteger(parts.size)
        val receiver = object : BroadcastReceiver() {
            override fun onReceive(received: Context, intent: Intent) {
                if (resultCode != Activity.RESULT_OK) {
                    outcome.complete(sendError(resultCode))
                } else if (waiting.decrementAndGet() == 0) {
                    outcome.complete("")
                }
            }
        }
        ContextCompat.registerReceiver(
            context,
            receiver,
            IntentFilter(action),
            ContextCompat.RECEIVER_NOT_EXPORTED,
        )
        try {
            val sent = parts.indices.mapTo(ArrayList<PendingIntent>()) { index ->
                PendingIntent.getBroadcast(
                    context,
                    index,
                    Intent(action).setPackage(context.packageName),
                    PendingIntent.FLAG_ONE_SHOT or PendingIntent.FLAG_IMMUTABLE,
                )
            }
            if (parts.size == 1) {
                manager.sendTextMessage(number, null, body, sent[0], null)
            } else {
                manager.sendMultipartTextMessage(number, null, parts, sent, null)
            }
            return withTimeoutOrNull(SENT_TIMEOUT_MS) { outcome.await() }
                ?: "The phone has not confirmed this message. Check it before you send it again."
        } finally {
            context.unregisterReceiver(receiver)
        }
    }

    private fun sendError(code: Int): String = when (code) {
        SmsManager.RESULT_ERROR_NO_SERVICE -> "The phone has no mobile signal."
        SmsManager.RESULT_ERROR_RADIO_OFF -> "The phone is in airplane mode."
        else -> "The phone could not send the message (code $code)."
    }

    private fun smsManager(context: Context): SmsManager? = try {
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.S) {
            context.getSystemService(SmsManager::class.java)
        } else {
            @Suppress("DEPRECATION")
            SmsManager.getDefault()
        }
    } catch (error: Exception) {
        Log.w(TAG, "no SMS manager", error)
        null
    }

    private fun publish() {
        val target = sink ?: return
        scope.launch {
            delay(SEND_DELAY_MS)
            target(conversations(MAX_CONVERSATIONS))
        }
    }

    private const val MAX_CONVERSATIONS = 200
    private const val SEND_DELAY_MS = 400L
    private const val SENT_TIMEOUT_MS = 60_000L
}
