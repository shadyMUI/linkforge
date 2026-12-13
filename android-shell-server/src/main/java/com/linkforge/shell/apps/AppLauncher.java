package com.linkforge.shell.apps;

import android.app.ActivityOptions;
import android.content.Context;
import android.content.Intent;

/** Starts an app on a specific virtual display. */
public final class AppLauncher {
    private AppLauncher() {
    }

    public static boolean launch(Context context, String packageName, int displayId) {
        if (packageName == null) {
            return false;
        }
        String trimmed = packageName.trim();
        if (trimmed.isEmpty()) {
            return false;
        }
        Intent intent = context.getPackageManager().getLaunchIntentForPackage(trimmed);
        if (intent == null) {
            return false;
        }
        intent.addFlags(Intent.FLAG_ACTIVITY_NEW_TASK);
        ActivityOptions options = ActivityOptions.makeBasic();
        options.setLaunchDisplayId(displayId);
        context.startActivity(intent, options.toBundle());
        return true;
    }
}
