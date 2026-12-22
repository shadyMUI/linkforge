package com.linkforge.app.update

import android.content.Context
import android.content.Intent
import android.net.Uri
import android.provider.Settings
import android.util.Log
import androidx.annotation.StringRes
import androidx.core.content.FileProvider
import com.linkforge.app.BuildConfig
import com.linkforge.app.R
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.SupervisorJob
import kotlinx.coroutines.delay
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.asStateFlow
import kotlinx.coroutines.isActive
import kotlinx.coroutines.launch
import org.json.JSONArray
import org.json.JSONObject
import java.io.File
import java.io.IOException
import java.net.HttpURLConnection
import java.net.URL
import java.security.MessageDigest
import java.util.concurrent.atomic.AtomicBoolean

/** Where the phone is with the newest GitHub release. */
sealed interface UpdateState {
    data object Idle : UpdateState
    data object Checking : UpdateState
    data object UpToDate : UpdateState
    data class Available(val version: String, val notes: String) : UpdateState
    data class Downloading(val version: String, val done: Long, val total: Long) : UpdateState
    data class Ready(val version: String, val file: File) : UpdateState
    data class NeedsPermission(val version: String, val file: File) : UpdateState
    data class Failed(val message: String) : UpdateState
}

/** One version number, compared as numbers and not as text. */
internal data class AppVersion(val major: Int, val minor: Int, val patch: Int) :
    Comparable<AppVersion> {
    override fun compareTo(other: AppVersion): Int =
        compareValuesBy(this, other, AppVersion::major, AppVersion::minor, AppVersion::patch)

    override fun toString(): String = "$major.$minor.$patch"
}

/** `v0.1.8` and `0.1.8` both become the same version; suffixes are ignored. */
internal fun parseUpdateVersion(text: String): AppVersion? {
    val clean = text.trim().trimStart('v', 'V')
    val core = clean.substringBefore('-').substringBefore('+')
    if (core.isEmpty()) {
        return null
    }
    val parts = core.split('.')
    val major = parts.getOrNull(0)?.toIntOrNull() ?: return null
    val minor = parts.getOrNull(1)?.toIntOrNull() ?: 0
    val patch = parts.getOrNull(2)?.toIntOrNull() ?: 0
    return AppVersion(major, minor, patch)
}

internal fun isNewerVersion(candidate: String, current: String): Boolean {
    val next = parseUpdateVersion(candidate) ?: return false
    val now = parseUpdateVersion(current) ?: return false
    return next > now
}

/** A failed update with a text for the user. */
private class UpdateException(@StringRes val text: Int, vararg val arguments: Any) :
    IOException("update failed")

/**
 * Updates the app from GitHub releases until the Play Store signs it.
 *
 * The phone looks for the newest release with an `_android.apk` asset, checks
 * the SHA-256 that the GitHub API reports, and downloads the file to the
 * cache. Android always asks the user to confirm the install; on Android 8 and
 * later the first time also needs the "install unknown apps" switch for
 * LinkForge. Nothing is uploaded and no account is used.
 */
class UpdateManager(context: Context) {
    private val context = context.applicationContext
    private val _state = MutableStateFlow<UpdateState>(UpdateState.Idle)
    val state: StateFlow<UpdateState> = _state.asStateFlow()
    private val scope = CoroutineScope(SupervisorJob() + Dispatchers.IO)
    private val autoCheckStarted = AtomicBoolean(false)

    @Volatile
    private var latest: Asset? = null

    private val working = AtomicBoolean(false)

    private data class Asset(
        val version: String,
        val url: String,
        val size: Long,
        val digest: String?,
        val notes: String,
    )

    /** Check at app start and then every 60 minutes while the app runs. */
    fun startAutoCheck() {
        if (!autoCheckStarted.compareAndSet(false, true)) {
            return
        }
        scope.launch {
            while (isActive) {
                periodicCheck()
                delay(CHECK_INTERVAL_MS)
            }
        }
    }

    /** A background check never drops an update that is already downloading or ready. */
    private fun periodicCheck() {
        when (_state.value) {
            is UpdateState.Checking,
            is UpdateState.Downloading,
            is UpdateState.Ready,
            is UpdateState.NeedsPermission,
            -> Unit
            else -> check()
        }
    }

    /** Look for a newer release on GitHub now. */
    fun check() {
        if (!working.compareAndSet(false, true)) {
            return
        }
        _state.value = UpdateState.Checking
        Thread({
            try {
                val found = findNewest()
                latest = found
                if (found == null) {
                    Log.i(TAG, "update check: up to date")
                } else {
                    Log.i(TAG, "update check: ${found.version} available")
                }
                _state.value = if (found == null) {
                    UpdateState.UpToDate
                } else {
                    UpdateState.Available(found.version, found.notes)
                }
            } catch (error: Exception) {
                Log.w(TAG, "update check failed", error)
                _state.value = failed(error, R.string.updates_error_check)
            } finally {
                working.set(false)
            }
        }, "linkforge-update-check").start()
    }

    /** Download the update found by [check] into the app cache. */
    fun download() {
        val asset = latest ?: return
        if (!working.compareAndSet(false, true)) {
            return
        }
        _state.value = UpdateState.Downloading(asset.version, 0, asset.size)
        Thread({
            try {
                val folder = File(context.cacheDir, "updates").apply { mkdirs() }
                val target = File(folder, "LinkForge_${asset.version}.apk")
                val partial = File(folder, "LinkForge_${asset.version}.apk.part")
                fetch(asset, partial)
                if (target.exists()) {
                    target.delete()
                }
                if (!partial.renameTo(target)) {
                    throw UpdateException(R.string.updates_error_save)
                }
                _state.value = if (canInstall()) {
                    UpdateState.Ready(asset.version, target)
                } else {
                    UpdateState.NeedsPermission(asset.version, target)
                }
            } catch (error: Exception) {
                Log.w(TAG, "update download failed", error)
                _state.value = failed(error, R.string.updates_error_download)
            } finally {
                working.set(false)
            }
        }, "linkforge-update-download").start()
    }

    /** True when Android lets this app ask to install a package. */
    fun canInstall(): Boolean = context.packageManager.canRequestPackageInstalls()

    /** Show the permission again after the user allowed installs in Settings. */
    fun refreshPermission() {
        val current = _state.value
        if (current is UpdateState.NeedsPermission && canInstall()) {
            _state.value = UpdateState.Ready(current.version, current.file)
        }
    }

    /** Open the system switch that allows installs from LinkForge. */
    fun openInstallSettings() {
        val direct = Intent(
            Settings.ACTION_MANAGE_UNKNOWN_APP_SOURCES,
            Uri.parse("package:${context.packageName}"),
        ).addFlags(Intent.FLAG_ACTIVITY_NEW_TASK)
        try {
            context.startActivity(direct)
        } catch (_: Exception) {
            try {
                context.startActivity(
                    Intent(Settings.ACTION_SECURITY_SETTINGS).addFlags(Intent.FLAG_ACTIVITY_NEW_TASK),
                )
            } catch (_: Exception) {
                // The system has no such page; the app stays as it is.
            }
        }
    }

    /** Hand the downloaded APK to Android's installer. */
    fun install(file: File) {
        if (!canInstall()) {
            val version = latest?.version
                ?: file.name.removePrefix("LinkForge_").removeSuffix(".apk")
            _state.value = UpdateState.NeedsPermission(version, file)
            openInstallSettings()
            return
        }
        val uri = FileProvider.getUriForFile(context, "${context.packageName}.files", file)
        val intent = Intent(Intent.ACTION_VIEW)
            .setDataAndType(uri, "application/vnd.android.package-archive")
            .addFlags(Intent.FLAG_ACTIVITY_NEW_TASK or Intent.FLAG_GRANT_READ_URI_PERMISSION)
        try {
            context.startActivity(intent)
        } catch (error: Exception) {
            Log.w(TAG, "installer not opened", error)
            _state.value = failed(error, R.string.updates_error_installer)
        }
    }

    /**
     * The failure in the user's language. The text of a system exception is
     * English and technical, so it only goes to the log.
     */
    private fun failed(error: Exception, @StringRes fallback: Int): UpdateState.Failed =
        UpdateState.Failed(
            if (error is UpdateException) {
                context.getString(error.text, *error.arguments)
            } else {
                context.getString(fallback)
            },
        )

    private fun findNewest(): Asset? {
        val releases = JSONArray(readText(RELEASES_URL))
        val current = parseUpdateVersion(BuildConfig.VERSION_NAME) ?: return null
        var best: Asset? = null
        var bestVersion: AppVersion? = null
        for (index in 0 until releases.length()) {
            val release = releases.optJSONObject(index) ?: continue
            if (release.optBoolean("draft", false)) {
                continue
            }
            val version = parseUpdateVersion(release.optString("tag_name")) ?: continue
            if (version <= current) {
                continue
            }
            val assets = release.optJSONArray("assets") ?: continue
            var apk: JSONObject? = null
            for (assetIndex in 0 until assets.length()) {
                val asset = assets.optJSONObject(assetIndex) ?: continue
                val name = asset.optString("name")
                if (name.startsWith("LinkForge_") && name.endsWith("_android.apk")) {
                    apk = asset
                    break
                }
            }
            apk ?: continue
            if (bestVersion == null || version > bestVersion) {
                val digest = apk.optString("digest").removePrefix("sha256:")
                    .lowercase()
                    .takeIf { value ->
                        value.length == 64 && value.all { it in '0'..'9' || it in 'a'..'f' }
                    }
                bestVersion = version
                best = Asset(
                    version = version.toString(),
                    url = apk.optString("browser_download_url"),
                    size = apk.optLong("size"),
                    digest = digest,
                    notes = release.optString("body").trim(),
                )
            }
        }
        return best
    }

    private fun open(url: String): HttpURLConnection =
        (URL(url).openConnection() as HttpURLConnection).apply {
            connectTimeout = 15_000
            readTimeout = 30_000
            instanceFollowRedirects = true
            setRequestProperty("User-Agent", "LinkForge-Android")
            setRequestProperty("Accept", "application/vnd.github+json")
        }

    private fun readText(url: String): String {
        val connection = open(url)
        try {
            val code = connection.responseCode
            if (code !in 200..299) {
                throw UpdateException(R.string.updates_error_github, code)
            }
            return connection.inputStream.bufferedReader(Charsets.UTF_8).use { it.readText() }
        } finally {
            connection.disconnect()
        }
    }

    private fun fetch(asset: Asset, target: File) {
        val expected = asset.digest
            ?: throw UpdateException(R.string.updates_error_digest)
        val connection = open(asset.url)
        try {
            val code = connection.responseCode
            if (code !in 200..299) {
                throw UpdateException(R.string.updates_error_github, code)
            }
            val total = connection.contentLengthLong.takeIf { it > 0 } ?: asset.size
            val digest = MessageDigest.getInstance("SHA-256")
            var done = 0L
            connection.inputStream.use { input ->
                target.outputStream().use { output ->
                    val buffer = ByteArray(64 * 1024)
                    while (true) {
                        val read = input.read(buffer)
                        if (read < 0) {
                            break
                        }
                        output.write(buffer, 0, read)
                        digest.update(buffer, 0, read)
                        done += read
                        if (asset.size > 0 && done > asset.size) {
                            throw UpdateException(R.string.updates_error_mismatch)
                        }
                        _state.value = UpdateState.Downloading(asset.version, done, total)
                    }
                }
            }
            if (asset.size > 0 && done != asset.size) {
                throw UpdateException(R.string.updates_error_mismatch)
            }
            val got = digest.digest().joinToString("") { "%02x".format(it) }
            if (!got.equals(expected, ignoreCase = true)) {
                throw UpdateException(R.string.updates_error_mismatch)
            }
        } catch (error: Exception) {
            target.delete()
            throw error
        } finally {
            connection.disconnect()
        }
    }

    private companion object {
        const val RELEASES_URL =
            "https://api.github.com/repos/shadyMUI/linkforge/releases?per_page=20"
        const val CHECK_INTERVAL_MS = 60 * 60 * 1000L
        const val TAG = "LinkForgeUpdate"
    }
}
