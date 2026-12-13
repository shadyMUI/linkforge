package com.linkforge.shell.util;

import android.util.Log;

/** Thin log wrapper so every line carries the same tag. */
public final class Logs {
    private static final String TAG = "LinkForgeShell";

    private Logs() {
    }

    public static void info(String message) {
        Log.i(TAG, message);
    }

    public static void warn(String message) {
        Log.w(TAG, message);
    }

    public static void error(String message, Throwable error) {
        Log.e(TAG, message, error);
    }
}
