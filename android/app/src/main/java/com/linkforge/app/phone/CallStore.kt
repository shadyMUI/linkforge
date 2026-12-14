package com.linkforge.app.phone

import android.Manifest
import android.annotation.SuppressLint
import android.content.BroadcastReceiver
import android.content.ContentResolver
import android.content.Context
import android.content.Intent
import android.content.IntentFilter
import android.content.pm.PackageManager
import android.net.Uri
import android.os.Bundle
import android.os.Handler
import android.os.Looper
import android.provider.CallLog
import android.telecom.TelecomManager
import android.telephony.TelephonyManager
import android.util.Log
import androidx.core.content.ContextCompat
import uniffi.linkforge_core.CallCommand
import uniffi.linkforge_core.LiveCall
import uniffi.linkforge_core.LiveCallState
import uniffi.linkforge_core.PhoneCall

/** Call log, current call and call buttons. The sound stays on the phone. */
class CallStore(context: Context, private val contacts: ContactStore) {

    private val appContext = context.applicationContext
    private val handler = Handler(Looper.getMainLooper())
    private val telecom = appContext.getSystemService(TelecomManager::class.java)

    private var sink: ((LiveCall) -> Unit)? = null
    private var call: LiveCall? = null

    private val receiver = object : BroadcastReceiver() {
        override fun onReceive(context: Context, intent: Intent) {
            if (intent.action == TelephonyManager.ACTION_PHONE_STATE_CHANGED) {
                onPhoneState(
                    intent.getStringExtra(TelephonyManager.EXTRA_STATE).orEmpty(),
                    number(intent),
                )
            }
        }
    }

    fun start(target: (LiveCall) -> Unit) {
        handler.post {
            if (sink == null) {
                ContextCompat.registerReceiver(
                    appContext,
                    receiver,
                    IntentFilter(TelephonyManager.ACTION_PHONE_STATE_CHANGED),
                    ContextCompat.RECEIVER_EXPORTED,
                )
            }
            sink = target
            call = null
        }
    }

    fun stop() {
        handler.post {
            if (sink != null) {
                appContext.unregisterReceiver(receiver)
            }
            sink = null
            call = null
        }
    }

    /** Newest calls first. */
    fun log(limit: Int): List<PhoneCall> {
        val calls = ArrayList<PhoneCall>()
        val query = Bundle().apply {
            putInt(ContentResolver.QUERY_ARG_LIMIT, limit)
            putString(ContentResolver.QUERY_ARG_SQL_SORT_ORDER, "${CallLog.Calls.DATE} DESC")
        }
        appContext.contentResolver.query(
            CallLog.Calls.CONTENT_URI,
            arrayOf(
                CallLog.Calls._ID,
                CallLog.Calls.NUMBER,
                CallLog.Calls.CACHED_NAME,
                CallLog.Calls.TYPE,
                CallLog.Calls.DATE,
                CallLog.Calls.DURATION,
            ),
            query,
            null,
        )?.use { cursor ->
            while (cursor.moveToNext() && calls.size < limit) {
                val number = cursor.getString(1).orEmpty()
                val type = cursor.getInt(3)
                calls.add(
                    PhoneCall(
                        callId = cursor.getLong(0).toString(),
                        number = number,
                        contactName = cursor.getString(2).orEmpty()
                            .ifBlank { contacts.nameOf(number) },
                        incoming = type != CallLog.Calls.OUTGOING_TYPE,
                        missed = type == CallLog.Calls.MISSED_TYPE ||
                            type == CallLog.Calls.REJECTED_TYPE,
                        startedAtUnixMs = cursor.getLong(4).coerceAtLeast(0L).toULong(),
                        durationMs = (cursor.getLong(5).coerceAtLeast(0L) * 1000L).toULong(),
                    ),
                )
            }
        }
        return calls
    }

    fun canReadLog(): Boolean = granted(Manifest.permission.READ_CALL_LOG)

    /** Start a call. Returns an empty text, or why it did not work. */
    @SuppressLint("MissingPermission")
    fun dial(number: String): String {
        if (!granted(Manifest.permission.CALL_PHONE)) {
            return NEEDS_PERMISSION
        }
        // Codes such as *21# change phone settings. A desktop click must not.
        val clean = number.filterNot { it.isWhitespace() || it in "-(). " }
        if (!DIALABLE.matches(clean)) {
            return "This is not a phone number."
        }
        return attempt {
            telecom.placeCall(Uri.fromParts("tel", clean, null), Bundle())
            true
        }
    }

    /** Answer, refuse or end the current call. */
    @SuppressLint("MissingPermission")
    @Suppress("DEPRECATION")
    fun act(command: CallCommand): String {
        if (!granted(Manifest.permission.ANSWER_PHONE_CALLS)) {
            return NEEDS_PERMISSION
        }
        return attempt {
            when (command) {
                CallCommand.ANSWER -> {
                    telecom.acceptRingingCall()
                    true
                }
                CallCommand.REJECT, CallCommand.HANG_UP -> telecom.endCall()
            }
        }
    }

    private fun attempt(block: () -> Boolean): String = try {
        if (block()) "" else "The phone has no call to change."
    } catch (error: SecurityException) {
        Log.w(TAG, "call refused", error)
        NEEDS_PERMISSION
    } catch (error: RuntimeException) {
        Log.w(TAG, "call failed", error)
        "The phone could not do that."
    }

    @Suppress("DEPRECATION")
    private fun number(intent: Intent): String =
        intent.getStringExtra(TelephonyManager.EXTRA_INCOMING_NUMBER).orEmpty()

    /** Android sends each state twice: first without the number, then with it. */
    private fun onPhoneState(state: String, number: String) {
        val known = call
        val next = when (state) {
            TelephonyManager.EXTRA_STATE_RINGING ->
                (known ?: fresh(incoming = true)).copy(state = LiveCallState.RINGING)
            TelephonyManager.EXTRA_STATE_OFFHOOK ->
                (known ?: fresh(incoming = false)).copy(state = LiveCallState.ACTIVE)
            TelephonyManager.EXTRA_STATE_IDLE ->
                known?.copy(state = LiveCallState.ENDED) ?: return
            else -> return
        }.let { if (number.isBlank()) it else it.copy(number = number) }
        val named = if (next.contactName.isBlank()) {
            next.copy(contactName = contacts.nameOf(next.number))
        } else {
            next
        }
        call = if (named.state == LiveCallState.ENDED) null else named
        if (named != known) {
            sink?.invoke(named)
        }
    }

    private fun fresh(incoming: Boolean): LiveCall {
        val now = System.currentTimeMillis()
        return LiveCall(
            callId = now.toString(),
            state = LiveCallState.RINGING,
            incoming = incoming,
            number = "",
            contactName = "",
            startedAtUnixMs = now.toULong(),
        )
    }

    private fun granted(permission: String): Boolean =
        ContextCompat.checkSelfPermission(appContext, permission) ==
            PackageManager.PERMISSION_GRANTED

    companion object {
        private const val TAG = "LinkForgeCalls"
        private val DIALABLE = Regex("""\+?[0-9]{2,20}""")
        private const val NEEDS_PERMISSION =
            "Allow phone calls for LinkForge on the phone, then try again."

        /** Permissions the Calls panel needs. */
        val PERMISSIONS = listOf(
            Manifest.permission.READ_PHONE_STATE,
            Manifest.permission.READ_CALL_LOG,
            Manifest.permission.CALL_PHONE,
            Manifest.permission.ANSWER_PHONE_CALLS,
        )

        fun hasPermission(context: Context): Boolean = PERMISSIONS.all {
            ContextCompat.checkSelfPermission(context, it) == PackageManager.PERMISSION_GRANTED
        }
    }
}
