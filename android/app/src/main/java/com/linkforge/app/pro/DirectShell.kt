package com.linkforge.app.pro

import rikka.shizuku.Shizuku

/**
 * Starts the shell server as a plain process of Shizuku, without its
 * UserService.
 *
 * Some phones, such as Xiaomi with Android 17, end every UserService before it
 * answers. The server has its own entry point for USB, so it can start from
 * the APK the same way. Shizuku ends the process when LinkForge ends, and the
 * server ends itself when Shizuku does, because its standard input closes.
 */
internal object DirectShell {
    private const val MAIN_CLASS = "com.linkforge.shell.Main"

    /** The token comes on standard input: Shizuku logs the commands it runs. */
    fun script(apkPath: String): String =
        "IFS= read -r token && CLASSPATH=${quote(apkPath)} exec app_process /system/bin " +
            "$MAIN_CLASS --token \"\$token\" --exit-with-stdin >/dev/null 2>&1"

    /** Throws when Shizuku refuses or no longer has this call. */
    fun start(apkPath: String, token: String): Process {
        // The library keeps this method private but has no replacement for it.
        val method = Shizuku::class.java.getDeclaredMethod(
            "newProcess",
            Array<String>::class.java,
            Array<String>::class.java,
            String::class.java,
        )
        method.isAccessible = true
        val process = method.invoke(null, arrayOf("sh", "-c", script(apkPath)), null, null) as Process
        try {
            // Keep the stream open: closing it ends the server.
            process.outputStream.apply {
                write("$token\n".toByteArray())
                flush()
            }
        } catch (error: Exception) {
            process.destroy()
            throw error
        }
        return process
    }

    private fun quote(value: String): String = "'" + value.replace("'", "'\\''") + "'"
}
