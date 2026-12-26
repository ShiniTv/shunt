package com.shunt;

import android.hardware.input.InputManager;
import android.os.SystemClock;
import android.view.InputDevice;
import android.view.InputEvent;
import android.view.MotionEvent;
import java.lang.reflect.Method;

/**
 * Low-latency continuous touch injector using hidden `InputManager.injectInputEvent`.
 * Enables 1:1 live dragging (`ACTION_DOWN` -> `ACTION_MOVE` -> `ACTION_UP`) under UID `shell`.
 */
public final class TouchInjector {
    private static final int INJECT_INPUT_EVENT_MODE_ASYNC = 0;

    private final Object inputManager;
    private final Method injectMethod;
    private long downTimeMs = 0;

    public TouchInjector() throws Exception {
        Method getInstance = InputManager.class.getMethod("getInstance");
        this.inputManager = getInstance.invoke(null);
        this.injectMethod = InputManager.class.getMethod(
                "injectInputEvent",
                InputEvent.class,
                int.class
        );
    }

    public boolean injectTouch(int action, float x, float y, float pressure) {
        long now = SystemClock.uptimeMillis();
        if (action == MotionEvent.ACTION_DOWN) {
            downTimeMs = now;
        }
        long down = downTimeMs == 0 ? now : downTimeMs;

        MotionEvent event = MotionEvent.obtain(
                down,
                now,
                action,
                x,
                y,
                pressure,
                1.0f,
                0,
                1.0f,
                1.0f,
                0,
                0
        );
        event.setSource(InputDevice.SOURCE_TOUCHSCREEN);
        try {
            Object ok = injectMethod.invoke(inputManager, event, INJECT_INPUT_EVENT_MODE_ASYNC);
            return Boolean.TRUE.equals(ok);
        } catch (Throwable t) {
            return false;
        } finally {
            event.recycle();
        }
    }
}
