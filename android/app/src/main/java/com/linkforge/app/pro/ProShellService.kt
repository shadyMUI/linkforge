package com.linkforge.app.pro

import android.content.Context
import android.util.Log
import androidx.annotation.Keep
import com.linkforge.shell.Main
import java.util.concurrent.atomic.AtomicBoolean

/**
 * Shizuku UserService that hosts the Pro Mode shell server.
 *
 * Shizuku starts this class in a separate process with the shell UID (2000)
 * or root. The shell server then listens on loopback TCP for the companion
 * app, exactly like the server started over USB.
 */
@Keep
class ProShellService() : IProShellService.Stub() {

    private var context: Context? = null
    private val running = AtomicBoolean(false)

    @Volatile
    private var currentToken: String? = null

    /** Shizuku v13 and newer pass a package context to this constructor. */
    @Keep
    constructor(context: Context) : this() {
        this.context = context
    }

    override fun start(token: String): String {
        if (token.length != 64 || !token.all { it.isDigit() || it.lowercaseChar() in 'a'..'f' }) {
            return ERROR_TOKEN
        }
        val ctx = context ?: return ERROR_OLD_SHIZUKU
        if (!running.compareAndSet(false, true)) {
            return if (currentToken == token) "" else ERROR_RUNNING
        }
        currentToken = token
        Thread({
            try {
                Main.serveInProcess(ctx, token)
            } catch (error: Throwable) {
                Log.e(TAG, "Pro Mode shell server stopped", error)
            } finally {
                currentToken = null
                running.set(false)
            }
        }, "linkforge-pro-shell").apply {
            isDaemon = true
            start()
        }
        return ""
    }

    override fun destroy() {
        running.set(false)
        System.exit(0)
    }

    companion object {
        /** Results of [start]; [ProManager] shows them in the user's language. */
        const val ERROR_TOKEN = "invalid_token"
        const val ERROR_RUNNING = "already_running"
        const val ERROR_OLD_SHIZUKU = "old_shizuku"

        private const val TAG = "LinkForgeProShell"
    }
}
