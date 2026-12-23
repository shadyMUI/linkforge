package com.linkforge.app.pro

import android.content.BroadcastReceiver
import android.content.ComponentName
import android.content.Context
import android.content.Intent
import android.content.IntentFilter
import android.content.ServiceConnection
import android.content.pm.PackageManager
import android.net.Uri
import android.os.Handler
import android.os.IBinder
import android.os.Looper
import android.os.SystemClock
import android.util.Log
import androidx.annotation.StringRes
import com.linkforge.app.BuildConfig
import com.linkforge.app.R
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.Job
import kotlinx.coroutines.SupervisorJob
import kotlinx.coroutines.delay
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.asStateFlow
import kotlinx.coroutines.launch
import kotlinx.coroutines.runInterruptible
import rikka.shizuku.Shizuku
import java.util.concurrent.atomic.AtomicBoolean

/** What the phone UI shows about phone-only Pro Mode. */
enum class ProStatus {
    /** Shizuku is ready and the user can activate Pro Mode. */
    Idle,
    /** Shizuku is not installed. */
    Missing,
    /** Shizuku is installed but its service is not running. */
    NotRunning,
    /** LinkForge needs the Shizuku permission. */
    PermissionNeeded,
    /** The shell server is starting. */
    Starting,
    /** The shell server is running and the desktop has its token. */
    Active,
    /** The user refused the Shizuku permission. */
    Denied,
    /** Activation failed; [ProState.message] has the reason. */
    Failed,
}

data class ProState(
    val status: ProStatus = ProStatus.Idle,
    val message: String = "",
)

/**
 * Starts the Pro Mode shell server from the phone through Shizuku.
 *
 * The shell server runs inside a Shizuku UserService process with the shell
 * UID. Its token is kept in private preferences and shared with the desktop
 * over the encrypted session, so the desktop can open Pro windows without USB.
 */
class ProManager(context: Context) {

    private val appContext = context.applicationContext
    private val prefs = appContext.getSharedPreferences("linkforge_pro", Context.MODE_PRIVATE)
    private val mainHandler = Handler(Looper.getMainLooper())
    private val scope = CoroutineScope(SupervisorJob() + Dispatchers.IO)
    private val starting = AtomicBoolean(false)

    private val _state = MutableStateFlow(ProState())
    val state: StateFlow<ProState> = _state.asStateFlow()

    /** Called when the shell token becomes active or goes away. */
    @Volatile
    var onTokenChanged: ((String?) -> Unit)? = null

    private var watchdog: Runnable? = null

    private val guard = StartGuard()

    /** One start; callbacks of an older one are ignored. */
    private class Binding(val args: Shizuku.UserServiceArgs, val connection: ServiceConnection) {
        /** True once the UserService was given up for [DirectShell]. */
        var direct = false
        var process: Process? = null
        var startedAt = 0L
    }

    private val bindLock = Any()
    private var bound: Binding? = null

    private val reconnectLock = Any()
    private var reconnectJob: Job? = null

    /** The user may have started Shizuku while LinkForge was in the background. */
    private val screenReceiver = object : BroadcastReceiver() {
        override fun onReceive(context: Context, intent: Intent) {
            if (prefs.getBoolean(KEY_AUTO, false) && _state.value.status == ProStatus.NotRunning) {
                reconnect(SCREEN_PAUSES_MS)
            }
        }
    }

    init {
        Shizuku.addBinderReceivedListenerSticky {
            guard.onShizukuReady()
            refresh()
        }
        Shizuku.addBinderDeadListener {
            guard.onShizukuLost()
            refresh()
        }
        Shizuku.addRequestPermissionResultListener { requestCode, grantResult ->
            if (requestCode != REQUEST_CODE) {
                return@addRequestPermissionResultListener
            }
            if (grantResult == PackageManager.PERMISSION_GRANTED) {
                guard.reset()
                startShell()
            } else {
                _state.value = ProState(ProStatus.Denied)
            }
        }
        appContext.registerReceiver(
            screenReceiver,
            IntentFilter(Intent.ACTION_USER_PRESENT).apply { addAction(Intent.ACTION_SCREEN_OFF) },
        )
        refresh()
    }

    /** Re-check Shizuku, the permission and the running shell server. */
    fun refresh() {
        scope.launch {
            if (starting.get()) {
                return@launch
            }
            val stored = prefs.getString(KEY_TOKEN, null)
            if (stored != null && ProShell.isValidToken(stored)) {
                val probe = probeStored(stored)
                if (starting.get()) {
                    return@launch
                }
                if (probe == ProShell.Probe.Alive) {
                    guard.reset()
                    _state.value = ProState(ProStatus.Active)
                    return@launch
                }
                if (!probe.tokenIsDead) {
                    // Something answers but not clearly. A second server cannot
                    // start on this port, so keep the token and the state.
                    return@launch
                }
                dropToken(stored)
                onTokenChanged?.invoke(null)
            }
            if (!shizukuReady()) {
                reportNoShizuku()
                return@launch
            }
            if (Shizuku.isPreV11()) {
                _state.value = failed(R.string.pro_error_old_shizuku)
                return@launch
            }
            val granted = try {
                Shizuku.checkSelfPermission() == PackageManager.PERMISSION_GRANTED
            } catch (_: Exception) {
                false
            }
            if (granted && !guard.mayAutoStart()) {
                // The last start failed. Keep its message until the user tries
                // again or Shizuku comes back.
                if (_state.value.status != ProStatus.Failed) {
                    _state.value = ProState(ProStatus.Idle)
                }
                return@launch
            }
            if (granted && prefs.getBoolean(KEY_AUTO, false)) {
                // The user already turned Pro Mode on before. Start it again
                // when Shizuku comes back after a restart.
                mainHandler.post {
                    if (guard.mayAutoStart()) {
                        startShell()
                    }
                }
                return@launch
            }
            _state.value = ProState(
                if (granted) ProStatus.Idle else ProStatus.PermissionNeeded,
            )
        }
    }

    private fun reportNoShizuku() {
        if (shizukuInstalled()) {
            _state.value = ProState(ProStatus.NotRunning)
            reconnect(RECONNECT_PAUSES_MS)
        } else {
            _state.value = ProState(ProStatus.Missing)
        }
    }

    /**
     * Ask Shizuku for its service a few times. The answer arrives at the
     * binder listener. The tries end, so that a Shizuku that stays off is not
     * woken forever; a screen lock or unlock asks again.
     */
    private fun reconnect(pauses: LongArray) {
        synchronized(reconnectLock) {
            if (pauses === SCREEN_PAUSES_MS && reconnectJob?.isActive == true) {
                return
            }
            reconnectJob?.cancel()
            reconnectJob = scope.launch {
                for (pause in pauses) {
                    delay(pause)
                    if (shizukuReady() || !shizukuInstalled()) {
                        break
                    }
                    ShizukuLink.request(appContext)
                }
            }
        }
    }

    /** Ask Shizuku for permission, then start the shell server. */
    fun activate() {
        guard.reset()
        scope.launch {
            val stored = prefs.getString(KEY_TOKEN, null)
            if (stored != null && probeStored(stored) == ProShell.Probe.Alive) {
                // The server already runs; a second start would end it.
                _state.value = ProState(ProStatus.Active)
                return@launch
            }
            if (!shizukuReady()) {
                reportNoShizuku()
                return@launch
            }
            if (Shizuku.isPreV11()) {
                _state.value = failed(R.string.pro_error_old_shizuku)
                return@launch
            }
            val granted = try {
                Shizuku.checkSelfPermission() == PackageManager.PERMISSION_GRANTED
            } catch (_: Exception) {
                false
            }
            if (!granted) {
                _state.value = ProState(ProStatus.PermissionNeeded)
                mainHandler.post {
                    try {
                        Shizuku.requestPermission(REQUEST_CODE)
                    } catch (error: Exception) {
                        Log.w(TAG, "Shizuku permission request failed", error)
                        _state.value = failed(R.string.pro_error_permission)
                    }
                }
                return@launch
            }
            mainHandler.post { startShell() }
        }
    }

    /** Open Shizuku, or its download page when it is not installed. */
    fun openShizuku() {
        val launch = appContext.packageManager.getLaunchIntentForPackage(SHIZUKU_PACKAGE)
        if (launch != null) {
            launch.addFlags(Intent.FLAG_ACTIVITY_NEW_TASK)
            try {
                appContext.startActivity(launch)
                return
            } catch (error: Exception) {
                Log.d(TAG, "Shizuku activity not started", error)
            }
        }
        val web = Intent(Intent.ACTION_VIEW, Uri.parse(SHIZUKU_URL))
            .addFlags(Intent.FLAG_ACTIVITY_NEW_TASK)
        try {
            appContext.startActivity(web)
        } catch (error: Exception) {
            Log.d(TAG, "Shizuku download page not opened", error)
        }
    }

    /** Token of a live shell server, or null when none answers. */
    suspend fun currentToken(): String? {
        val token = prefs.getString(KEY_TOKEN, null) ?: return null
        if (!ProShell.isValidToken(token)) {
            return null
        }
        if (!probeStored(token).tokenIsDead) {
            return token
        }
        dropToken(token)
        return null
    }

    /** Probe a token, again after a short pause when the answer is unclear. */
    private suspend fun probeStored(token: String): ProShell.Probe {
        var result = ProShell.probe(token)
        for (attempt in 1 until PROBE_TRIES) {
            if (result != ProShell.Probe.Unclear) {
                break
            }
            delay(PROBE_PAUSE_MS)
            result = ProShell.probe(token)
        }
        return result
    }

    /** Forget a dead token, but never one that a start stored meanwhile. */
    private fun dropToken(token: String) {
        if (prefs.getString(KEY_TOKEN, null) == token) {
            prefs.edit().remove(KEY_TOKEN).apply()
        }
    }

    private fun startShell() {
        if (!starting.compareAndSet(false, true)) {
            return
        }
        if (!ShizukuLink.isGenuine()) {
            Log.w(TAG, "the Shizuku service is neither shell nor root")
            guard.onFailed()
            _state.value = failed(R.string.pro_error_service)
            starting.set(false)
            if (!shizukuReady()) {
                reportNoShizuku()
            }
            return
        }
        _state.value = ProState(ProStatus.Starting)
        val token = ProShell.freshToken()
        val args = Shizuku.UserServiceArgs(
            ComponentName(appContext.packageName, ProShellService::class.java.name),
        )
            .daemon(false)
            .processNameSuffix("pro")
            .version(BuildConfig.VERSION_CODE)
            .debuggable(BuildConfig.DEBUG)
        val connection = object : ServiceConnection {
            override fun onServiceConnected(name: ComponentName?, service: IBinder?) {
                // Shizuku can also call the connection of an earlier try.
                if (!isCurrent(this) || isDirect(this)) {
                    return
                }
                if (service == null) {
                    startDirect(this, token, R.string.pro_error_service)
                    return
                }
                val connection = this
                scope.launch {
                    try {
                        val shell = IProShellService.Stub.asInterface(service)
                        if (!isCurrent(connection)) {
                            return@launch
                        }
                        val error = shell.start(token)
                        if (error.isNotEmpty()) {
                            Log.w(TAG, "shell server refused to start: $error")
                            fail(connection, startError(error))
                            return@launch
                        }
                        finishStart(connection, token, direct = false)
                    } catch (error: Exception) {
                        Log.w(TAG, "shell server start failed", error)
                        startDirect(connection, token, R.string.pro_error_service)
                    }
                }
            }

            override fun onServiceDisconnected(name: ComponentName?) {
                if (isDirect(this)) {
                    // The UserService was removed on purpose.
                    return
                }
                if (starting.get()) {
                    startDirect(this, token, R.string.pro_error_disconnected)
                } else {
                    onServerEnded(this)
                }
            }
        }
        synchronized(bindLock) { bound = Binding(args, connection) }
        try {
            Shizuku.bindUserService(args, connection)
        } catch (error: Exception) {
            Log.w(TAG, "Shizuku bind failed", error)
            startDirect(connection, token, R.string.pro_error_service)
            return
        }
        val timer = Runnable { startDirect(connection, token, R.string.pro_error_no_answer) }
        watchdog = timer
        mainHandler.postDelayed(timer, SERVICE_TIMEOUT_MS)
    }

    /**
     * Give up the UserService of [connection] and start the server as a plain
     * process. [message] is shown when that does not work either.
     */
    private fun startDirect(connection: ServiceConnection, token: String, @StringRes message: Int) {
        val binding = synchronized(bindLock) {
            bound?.takeIf { it.connection === connection && !it.direct }?.also { it.direct = true }
        } ?: return
        clearWatchdog()
        Log.i(TAG, "the Shizuku service did not start; starting the server directly")
        unbind(binding)
        scope.launch {
            val process = try {
                DirectShell.start(appContext.applicationInfo.sourceDir, token)
            } catch (error: Exception) {
                Log.w(TAG, "direct start failed", error)
                fail(connection, message)
                return@launch
            }
            val current = synchronized(bindLock) {
                (bound === binding).also { if (it) binding.process = process }
            }
            if (!current) {
                end(process)
                return@launch
            }
            if (finishStart(connection, token, direct = true)) {
                watch(connection, process)
            }
        }
    }

    /** Look at the state again when the directly started server ends. */
    private suspend fun watch(connection: ServiceConnection, process: Process) {
        try {
            runInterruptible { process.waitFor() }
        } catch (error: RuntimeException) {
            // Shizuku itself ended. The server notices that and ends too.
            Log.d(TAG, "direct server not watched", error)
            delay(OWNER_EXIT_MS)
        }
        onServerEnded(connection)
    }

    /** A server that worked is gone. Start it again unless that was too soon. */
    private fun onServerEnded(connection: ServiceConnection) {
        val binding = release(connection) ?: return
        val lived = SystemClock.elapsedRealtime() - binding.startedAt
        if (shizukuReady() && !guard.mayStartAfterEnd(lived)) {
            _state.value = failed(R.string.pro_error_ended)
        }
        refresh()
    }

    /** Wait until the server accepts [token], then share it with the desktop. */
    private suspend fun finishStart(
        connection: ServiceConnection,
        token: String,
        direct: Boolean,
    ): Boolean {
        // A direct start also has to bring up its process.
        val end = SystemClock.elapsedRealtime() + if (direct) DIRECT_START_MS else SERVICE_START_MS
        var probe: ProShell.Probe
        while (true) {
            probe = ProShell.probe(token)
            if (!isCurrent(connection) || isDirect(connection) != direct) {
                // The other way to start took over.
                return false
            }
            if (probe == ProShell.Probe.Alive || SystemClock.elapsedRealtime() > end) {
                break
            }
            delay(250)
        }
        if (probe != ProShell.Probe.Alive) {
            fail(
                connection,
                if (probe == ProShell.Probe.Rejected) {
                    R.string.pro_error_port
                } else {
                    R.string.pro_error_no_start
                },
            )
            return false
        }
        synchronized(bindLock) { bound?.startedAt = SystemClock.elapsedRealtime() }
        prefs.edit()
            .putString(KEY_TOKEN, token)
            .putBoolean(KEY_AUTO, true)
            .apply()
        clearWatchdog()
        guard.reset()
        starting.set(false)
        _state.value = ProState(ProStatus.Active)
        onTokenChanged?.invoke(token)
        return true
    }

    /**
     * End the start that uses [connection]. The failure stays until the user
     * tries again or Shizuku comes back; see [StartGuard].
     */
    private fun fail(connection: ServiceConnection, @StringRes message: Int) {
        // Release first: removing the service calls onServiceDisconnected.
        val binding = release(connection) ?: return
        guard.onFailed()
        clearWatchdog()
        val process = synchronized(bindLock) { binding.process }
        if (process != null) {
            end(process)
        } else if (!binding.direct) {
            unbind(binding)
        }
        _state.value = failed(message)
        starting.set(false)
        if (!shizukuReady()) {
            // Shizuku ended during the start; refresh() was skipped then.
            reportNoShizuku()
        }
    }

    private fun failed(@StringRes message: Int): ProState =
        ProState(ProStatus.Failed, appContext.getString(message))

    @StringRes
    private fun startError(code: String): Int = when (code) {
        ProShellService.ERROR_RUNNING -> R.string.pro_error_running
        ProShellService.ERROR_OLD_SHIZUKU -> R.string.pro_error_old_shizuku
        else -> R.string.pro_error_service
    }

    private fun isCurrent(connection: ServiceConnection): Boolean =
        synchronized(bindLock) { bound?.connection === connection }

    private fun isDirect(connection: ServiceConnection): Boolean =
        synchronized(bindLock) { bound?.let { it.connection === connection && it.direct } ?: false }

    private fun end(process: Process) {
        try {
            process.destroy()
        } catch (error: RuntimeException) {
            Log.d(TAG, "direct server not ended", error)
        }
    }

    /** Give up [connection]; null when it is not the current one. */
    private fun release(connection: ServiceConnection): Binding? = synchronized(bindLock) {
        bound?.takeIf { it.connection === connection }?.also { bound = null }
    }

    /** Remove the UserService after a failed start, so it does not leak. */
    private fun unbind(binding: Binding) {
        try {
            Shizuku.unbindUserService(binding.args, binding.connection, true)
        } catch (error: Exception) {
            Log.d(TAG, "Shizuku unbind failed", error)
        }
    }

    private fun clearWatchdog() {
        watchdog?.let { mainHandler.removeCallbacks(it) }
        watchdog = null
    }

    private fun shizukuReady(): Boolean = try {
        Shizuku.pingBinder()
    } catch (_: Throwable) {
        false
    }

    private fun shizukuInstalled(): Boolean = try {
        appContext.packageManager.getPackageInfo(SHIZUKU_PACKAGE, 0)
        true
    } catch (_: PackageManager.NameNotFoundException) {
        false
    }

    private companion object {
        const val TAG = "LinkForgePro"
        const val KEY_TOKEN = "shell_token"
        const val KEY_AUTO = "auto_start"
        const val REQUEST_CODE = 4201
        const val PROBE_TRIES = 3
        const val PROBE_PAUSE_MS = 500L
        const val SHIZUKU_PACKAGE = ShizukuLink.PACKAGE

        /** A working UserService answers in about one second. */
        const val SERVICE_TIMEOUT_MS = 10_000L
        const val SERVICE_START_MS = 6_000L
        const val DIRECT_START_MS = 20_000L
        const val OWNER_EXIT_MS = 1_000L
        val RECONNECT_PAUSES_MS =
            longArrayOf(0, 3_000, 7_000, 10_000, 15_000, 15_000, 30_000, 40_000, 60_000, 60_000)

        /** The second try is for a Shizuku app that was not running yet. */
        val SCREEN_PAUSES_MS = longArrayOf(0, 3_000)
        const val SHIZUKU_URL = "https://shizuku.rikka.app/download/"
    }
}
