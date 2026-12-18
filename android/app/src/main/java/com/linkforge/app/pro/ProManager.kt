package com.linkforge.app.pro

import android.content.ComponentName
import android.content.Context
import android.content.Intent
import android.content.ServiceConnection
import android.content.pm.PackageManager
import android.net.Uri
import android.os.Handler
import android.os.IBinder
import android.os.Looper
import android.util.Log
import com.linkforge.app.BuildConfig
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.SupervisorJob
import kotlinx.coroutines.delay
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.asStateFlow
import kotlinx.coroutines.launch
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

    init {
        Shizuku.addBinderReceivedListenerSticky { refresh() }
        Shizuku.addBinderDeadListener { refresh() }
        Shizuku.addRequestPermissionResultListener { requestCode, grantResult ->
            if (requestCode != REQUEST_CODE) {
                return@addRequestPermissionResultListener
            }
            if (grantResult == PackageManager.PERMISSION_GRANTED) {
                startShell()
            } else {
                _state.value = ProState(ProStatus.Denied)
            }
        }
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
                if (ProShell.probe(stored)) {
                    _state.value = ProState(ProStatus.Active)
                    return@launch
                }
                prefs.edit().remove(KEY_TOKEN).apply()
                onTokenChanged?.invoke(null)
            }
            if (!shizukuReady()) {
                _state.value = ProState(
                    if (shizukuInstalled()) ProStatus.NotRunning else ProStatus.Missing,
                )
                return@launch
            }
            if (Shizuku.isPreV11()) {
                _state.value = ProState(ProStatus.Failed, "Shizuku 11 or newer is required.")
                return@launch
            }
            val granted = try {
                Shizuku.checkSelfPermission() == PackageManager.PERMISSION_GRANTED
            } catch (_: Exception) {
                false
            }
            if (granted && prefs.getBoolean(KEY_AUTO, false)) {
                // The user already turned Pro Mode on before. Start it again
                // when Shizuku comes back after a restart.
                mainHandler.post { startShell() }
                return@launch
            }
            _state.value = ProState(
                if (granted) ProStatus.Idle else ProStatus.PermissionNeeded,
            )
        }
    }

    /** Ask Shizuku for permission, then start the shell server. */
    fun activate() {
        scope.launch {
            if (!shizukuReady()) {
                _state.value = ProState(
                    if (shizukuInstalled()) ProStatus.NotRunning else ProStatus.Missing,
                )
                return@launch
            }
            if (Shizuku.isPreV11()) {
                _state.value = ProState(ProStatus.Failed, "Shizuku 11 or newer is required.")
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
                        fail(error.message ?: "Shizuku permission request failed.")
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
        if (ProShell.probe(token)) {
            return token
        }
        prefs.edit().remove(KEY_TOKEN).apply()
        return null
    }

    private fun startShell() {
        if (!starting.compareAndSet(false, true)) {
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
                if (service == null) {
                    fail("Shizuku returned no service.")
                    return
                }
                scope.launch {
                    try {
                        val shell = IProShellService.Stub.asInterface(service)
                        val error = shell.start(token)
                        if (error.isNotEmpty()) {
                            fail(error)
                            return@launch
                        }
                        var alive = false
                        for (attempt in 0 until 24) {
                            if (ProShell.probe(token)) {
                                alive = true
                                break
                            }
                            delay(250)
                        }
                        if (!alive) {
                            fail("The Pro Mode shell server did not start.")
                            return@launch
                        }
                        prefs.edit()
                            .putString(KEY_TOKEN, token)
                            .putBoolean(KEY_AUTO, true)
                            .apply()
                        clearWatchdog()
                        starting.set(false)
                        _state.value = ProState(ProStatus.Active)
                        onTokenChanged?.invoke(token)
                    } catch (error: Exception) {
                        fail(error.message ?: "Shizuku could not start Pro Mode.")
                    }
                }
            }

            override fun onServiceDisconnected(name: ComponentName?) {
                if (starting.get()) {
                    fail("Shizuku disconnected.")
                } else {
                    refresh()
                }
            }
        }
        try {
            Shizuku.bindUserService(args, connection)
        } catch (error: Exception) {
            fail(error.message ?: "Shizuku could not bind the service.")
            return
        }
        val timer = Runnable {
            if (starting.get()) {
                fail("Shizuku did not answer.")
            }
        }
        watchdog = timer
        mainHandler.postDelayed(timer, 15_000)
    }

    private fun fail(message: String) {
        clearWatchdog()
        starting.set(false)
        _state.value = ProState(ProStatus.Failed, message)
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
        const val SHIZUKU_PACKAGE = "moe.shizuku.privileged.api"
        const val SHIZUKU_URL = "https://shizuku.rikka.app/download/"
    }
}
