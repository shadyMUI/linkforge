package com.linkforge.app.phone

import android.content.Context
import android.util.Log
import com.linkforge.app.input.RemoteControl
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.launch
import uniffi.linkforge_core.SessionEvent
import uniffi.linkforge_core.SessionHandle

/**
 * Connects the phone features to the live session: status, music, apps, calls,
 * contacts and wallpapers.
 */
class PhoneFeatures(
    context: Context,
    private val remote: RemoteControl,
) {

    private val wallpapers = WallpaperStore(context)
    private val status = PhoneStatus(context, wallpapers)
    private val contacts = ContactStore(context)
    private val calls = CallStore(context, contacts)
    private val apps = AppStore(context)
    val media = MediaRelay(context)

    /** Contact name of a number; empty when unknown. */
    fun nameOf(number: String): String = contacts.nameOf(number)

    fun start(session: SessionHandle, scope: CoroutineScope) {
        status.start { state -> scope.send("status") { session.sendTelemetry(state) } }
        media.start { state -> scope.send("media") { session.sendMediaState(state) } }
        calls.start { call -> scope.send("call") { session.sendCallEvent(call) } }
    }

    fun stop() {
        status.stop()
        media.stop()
        calls.stop()
    }

    /** Handle one desktop request; false when the event belongs elsewhere. */
    fun handle(session: SessionHandle, scope: CoroutineScope, event: SessionEvent): Boolean {
        when (event) {
            is SessionEvent.QuickControlRequested -> scope.send("quick control") {
                val error = status.apply(
                    event.action,
                    event.volume.toInt(),
                    event.ringDurationMs.toLong(),
                )
                session.replyQuickControl(event.msgId, status.snapshot(), error)
            }
            is SessionEvent.MediaControlRequested ->
                media.control(event.action, event.seekPositionMs.toLong())
            is SessionEvent.AppListRequested -> scope.send("apps") {
                session.replyApps(event.msgId, apps.all())
            }
            is SessionEvent.WallpaperRequested -> scope.send("wallpaper") {
                session.replyWallpaper(event.msgId, wallpapers.home(), wallpapers.lock())
            }
            is SessionEvent.AppLaunchRequested -> scope.send("app launch") {
                val intent = apps.launchIntent(event.`package`)
                val error = when {
                    intent == null -> "This app is no longer on the phone."
                    remote.launch(intent) -> ""
                    else -> "Turn on LinkForge remote control in the phone's " +
                        "Accessibility settings to open apps from the PC."
                }
                session.replyLaunchApp(event.msgId, error)
            }
            is SessionEvent.CallLogRequested -> scope.send("call log") {
                if (calls.canReadLog()) {
                    val limit = event.limit.toInt().coerceIn(1, MAX_CALLS)
                    session.replyCallLog(event.msgId, calls.log(limit), "")
                } else {
                    session.replyCallLog(
                        event.msgId,
                        emptyList(),
                        "Allow phone calls for LinkForge on the phone to see the call log.",
                    )
                }
            }
            is SessionEvent.DialRequested -> scope.send("dial") {
                session.replyCallAction(event.msgId, calls.dial(event.number))
            }
            is SessionEvent.CallActionRequested -> scope.send("call action") {
                session.replyCallAction(event.msgId, calls.act(event.action))
            }
            is SessionEvent.ContactSearchRequested -> scope.send("contacts") {
                if (contacts.hasPermission()) {
                    val limit = event.limit.toInt().coerceIn(1, MAX_CONTACTS)
                    session.replyContacts(event.msgId, contacts.search(event.query, limit), "")
                } else {
                    session.replyContacts(
                        event.msgId,
                        emptyList(),
                        "Allow contacts for LinkForge on the phone to search by name.",
                    )
                }
            }
            else -> return false
        }
        return true
    }

    private fun CoroutineScope.send(what: String, block: suspend () -> Unit) {
        launch {
            try {
                block()
            } catch (error: Exception) {
                Log.w(TAG, "$what failed", error)
            }
        }
    }

    private companion object {
        const val TAG = "LinkForgePhone"
        const val MAX_CALLS = 200
        const val MAX_CONTACTS = 100
    }
}
