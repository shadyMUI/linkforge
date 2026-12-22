package com.linkforge.shell.apps;

import android.app.ActivityOptions;
import android.content.Context;
import android.content.Intent;
import android.os.Bundle;

import com.linkforge.shell.util.Logs;

import java.lang.reflect.Method;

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
        try {
            context.startActivity(intent, options.toBundle());
            return true;
        } catch (SecurityException error) {
            // Android 14+ checks that the calling package owns uid 2000. The
            // ContextImpl keeps "android" as its op package on some ROMs, so
            // call ActivityTaskManager directly with the shell package name.
            Logs.warn("context startActivity refused, trying direct launch: "
                    + error.getMessage());
            return launchDirect(context, intent, displayId, options.toBundle());
        } catch (RuntimeException error) {
            Logs.warn("app launch failed: " + error.getMessage());
            return false;
        }
    }

    private static boolean launchDirect(Context context, Intent intent, int displayId,
                                        Bundle options) {
        try {
            Class<?> managerClass = Class.forName("android.app.ActivityTaskManager");
            Object service = managerClass.getMethod("getService").invoke(null);
            String resolvedType = intent.resolveTypeIfNeeded(context.getContentResolver());
            Method target = findStartActivity(service.getClass());
            if (target == null) {
                Logs.warn("ActivityTaskManager.startActivity was not found");
                return false;
            }
            Class<?>[] types = target.getParameterTypes();
            Object[] args = new Object[types.length];
            int intentIndex = 0;
            for (int index = 0; index < types.length; index++) {
                if (types[index] == Intent.class) {
                    intentIndex = index;
                }
            }
            int ints = 0;
            for (int index = 0; index < types.length; index++) {
                Class<?> type = types[index];
                if (type == Intent.class) {
                    args[index] = intent;
                } else if (type == String.class) {
                    if (index == 1) {
                        args[index] = "com.android.shell";
                    } else if (index == intentIndex + 1) {
                        args[index] = resolvedType;
                    } else {
                        args[index] = null;
                    }
                } else if (type == int.class) {
                    args[index] = ints == 0 ? -1 : 0;
                    ints++;
                } else if (type == Bundle.class) {
                    args[index] = options;
                } else {
                    // The IApplicationThread stays null too: the system does
                    // not know this process as an app and would refuse it.
                    args[index] = null;
                }
            }
            Object result = target.invoke(service, args);
            if (!isStarted(result)) {
                Logs.warn("the system refused to start " + intent.getComponent()
                        + ": code " + result);
                return false;
            }
            Logs.info("app " + intent.getComponent() + " launched on display " + displayId);
            return true;
        } catch (ReflectiveOperationException | RuntimeException error) {
            Logs.warn("direct app launch failed: " + error.getMessage());
            return false;
        }
    }

    /** ActivityManager reports a start with 0 to 99; other codes are refusals. */
    static boolean isStarted(Object result) {
        return !(result instanceof Integer) || ((Integer) result >= 0 && (Integer) result < 100);
    }

    private static Method findStartActivity(Class<?> type) {
        for (Method method : type.getMethods()) {
            if (!"startActivity".equals(method.getName())) {
                continue;
            }
            Class<?>[] types = method.getParameterTypes();
            if (types.length < 10) {
                continue;
            }
            boolean hasThread = false;
            boolean hasIntent = false;
            for (Class<?> parameter : types) {
                if (parameter.getName().equals("android.app.IApplicationThread")) {
                    hasThread = true;
                }
                if (parameter == Intent.class) {
                    hasIntent = true;
                }
            }
            if (hasThread && hasIntent) {
                return method;
            }
        }
        return null;
    }
}
