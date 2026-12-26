package com.veloz;

import android.os.IBinder;
import java.lang.reflect.Method;

/**
 * Toggles the physical phone display panel power (OLED/LCD off while mirroring stays active).
 * Uses hidden SurfaceControl APIs available to UID `shell` (2000) via ADB without root.
 */
public final class DisplayPower {
    public static final int POWER_MODE_OFF = 0;
    public static final int POWER_MODE_NORMAL = 2;

    private static final String SURFACE_CONTROL = "android.view.SurfaceControl";

    private DisplayPower() {}

    public static boolean setScreenPower(boolean on) {
        int mode = on ? POWER_MODE_NORMAL : POWER_MODE_OFF;
        try {
            Class<?> sc = Class.forName(SURFACE_CONTROL);
            IBinder token = getMainDisplayToken(sc);
            if (token == null) {
                return false;
            }
            Method setPower = sc.getMethod("setDisplayPowerMode", IBinder.class, int.class);
            setPower.invoke(null, token, mode);
            return true;
        } catch (Throwable t) {
            System.err.println("DisplayPower error: " + t.getMessage());
            return false;
        }
    }

    private static IBinder getMainDisplayToken(Class<?> sc) {
        // Android 10–13: SurfaceControl.getInternalDisplayToken()
        try {
            Method m = sc.getMethod("getInternalDisplayToken");
            return (IBinder) m.invoke(null);
        } catch (Throwable ignored) {}

        // Android 14+ (API 34+): DisplayControl.getPhysicalDisplayToken(physicalId)
        try {
            Class<?> dc = Class.forName("com.android.server.display.DisplayControl");
            Method getIds = dc.getMethod("getPhysicalDisplayIds");
            long[] ids = (long[]) getIds.invoke(null);
            if (ids != null && ids.length > 0) {
                Method getToken = dc.getMethod("getPhysicalDisplayToken", long.class);
                return (IBinder) getToken.invoke(null, ids[0]);
            }
        } catch (Throwable ignored) {}

        // Fallback (older Android): SurfaceControl.getBuiltInDisplay(0)
        try {
            Method m = sc.getMethod("getBuiltInDisplay", int.class);
            return (IBinder) m.invoke(null, 0);
        } catch (Throwable ignored) {}

        return null;
    }
}
