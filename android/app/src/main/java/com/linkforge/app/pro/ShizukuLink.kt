package com.linkforge.app.pro

import android.annotation.SuppressLint
import android.content.Context
import android.content.Intent
import android.content.pm.PackageManager
import android.os.Binder
import android.os.Bundle
import android.os.Handler
import android.os.IBinder
import android.os.Looper
import android.os.Parcel
import android.os.Process
import android.util.Log
import rikka.shizuku.Shizuku
import rikka.shizuku.ShizukuBinderWrapper

/**
 * Asks the Shizuku app for the connection to its service.
 *
 * Shizuku normally offers it by itself, but on Android 17 it does so only when
 * an app starts or comes to the front. LinkForge always runs in the
 * background, so it would never learn that Shizuku was started again. This is
 * the request that Shizuku's own `rish` command uses.
 */
internal object ShizukuLink {
    const val PACKAGE = "moe.shizuku.privileged.api"

    private const val TAG = "LinkForgePro"
    private const val ACTION = "rikka.shizuku.intent.action.REQUEST_BINDER"
    private const val REPLY = 1

    private val mainHandler = Handler(Looper.getMainLooper())

    /** The answer, if any, arrives at the binder listeners of [Shizuku]. */
    fun request(context: Context) {
        val shizukuUid = try {
            context.packageManager.getPackageUid(PACKAGE, 0)
        } catch (_: PackageManager.NameNotFoundException) {
            return
        }
        val packageName = context.packageName
        val receiver = object : Binder() {
            override fun onTransact(code: Int, data: Parcel, reply: Parcel?, flags: Int): Boolean {
                if (code != REPLY) {
                    return super.onTransact(code, data, reply, flags)
                }
                if (getCallingUid() != shizukuUid) {
                    return false
                }
                // Null means that the Shizuku service does not run.
                val service = data.readStrongBinder() ?: return true
                mainHandler.post { accept(service, packageName) }
                return true
            }
        }
        val intent = Intent(ACTION)
            .setPackage(PACKAGE)
            .addFlags(Intent.FLAG_RECEIVER_FOREGROUND)
            .putExtra("data", Bundle().apply { putBinder("binder", receiver) })
        try {
            context.sendBroadcast(intent)
        } catch (error: RuntimeException) {
            Log.d(TAG, "Shizuku was not asked for its service", error)
        }
    }

    /** The service that came as an answer to [request]. */
    @Volatile
    private var answered: IBinder? = null

    // The library has this public method for a binder that did not come
    // through its provider.
    @SuppressLint("RestrictedApi")
    private fun accept(service: IBinder, packageName: String) {
        if (!Shizuku.pingBinder() && service.pingBinder()) {
            answered = service
            Shizuku.onBinderReceived(service, packageName)
        }
    }

    /**
     * True when the current service runs as shell or root. Only the system can
     * reach the provider, but any app that carries Shizuku's package name could
     * answer [request]. The real service calls a binder from its own process,
     * so the caller's uid proves it. Needs the Shizuku permission.
     */
    fun isGenuine(): Boolean {
        if (Shizuku.getBinder() !== answered) {
            return true
        }
        var caller = -1
        val probe = object : Binder() {
            override fun onTransact(code: Int, data: Parcel, reply: Parcel?, flags: Int): Boolean {
                caller = getCallingUid()
                return true
            }
        }
        val data = Parcel.obtain()
        val reply = Parcel.obtain()
        try {
            ShizukuBinderWrapper(probe).transact(IBinder.FIRST_CALL_TRANSACTION, data, reply, 0)
        } catch (error: Exception) {
            Log.w(TAG, "the Shizuku service was not checked", error)
        } finally {
            data.recycle()
            reply.recycle()
        }
        return caller == Process.ROOT_UID || caller == Process.SHELL_UID
    }
}
