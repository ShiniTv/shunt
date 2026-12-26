package com.shunt;

import android.hardware.input.InputManager;
import android.net.LocalServerSocket;
import android.net.LocalSocket;
import android.os.SystemClock;
import android.view.InputDevice;
import android.view.InputEvent;
import android.view.KeyCharacterMap;
import android.view.KeyEvent;
import android.view.MotionEvent;
import java.io.DataInputStream;
import java.io.EOFException;
import java.io.IOException;
import java.lang.reflect.Method;
import java.nio.charset.StandardCharsets;
import java.util.concurrent.atomic.AtomicBoolean;

/**
 * Persistent zero-overhead control server listening on abstract Unix domain socket `shunt_ctrl`.
 * Bridged strictly to `127.0.0.1` on Windows via `adb forward tcp:<port> localabstract:shunt_ctrl`
 * (zero unauthenticated ports on LAN / 0.0.0.0).
 *
 * Wire format (big-endian):
 *   byte cmd
 *   - CMD_TOUCH (1): byte action (0=DOWN, 1=UP, 2=MOVE), float x, float y, float pressure
 *   - CMD_KEY   (2): int keycode
 *   - CMD_TEXT  (3): short len, byte[len] utf8
 *   - CMD_SET_SCREEN_POWER (4): byte on (0=OFF, 1=ON)
 *   - CMD_SCROLL (6): float x, float y, float hScroll, float vScroll
 */
public final class ControlServer {
    public static final String SOCKET_NAME = "shunt_ctrl";
    public static final byte CMD_SCROLL = 6;
    private static final int INJECT_INPUT_EVENT_MODE_ASYNC = 0;

    private final TouchInjector touch;
    private final Object inputManager;
    private final Method injectMethod;
    private final KeyCharacterMap charMap = KeyCharacterMap.load(KeyCharacterMap.VIRTUAL_KEYBOARD);

    public ControlServer() throws Exception {
        this.touch = new TouchInjector();
        Method getInstance = InputManager.class.getMethod("getInstance");
        this.inputManager = getInstance.invoke(null);
        this.injectMethod = InputManager.class.getMethod(
                "injectInputEvent",
                InputEvent.class,
                int.class
        );
    }

    public void run(AtomicBoolean running) throws IOException {
        try (LocalServerSocket server = new LocalServerSocket(SOCKET_NAME)) {
            System.err.println("CTRL: listening on localabstract:" + SOCKET_NAME);
            while (running.get()) {
                try (LocalSocket client = server.accept()) {
                    System.err.println("CTRL: client connected");
                    handleClient(client, running);
                    System.err.println("CTRL: client disconnected");
                } catch (IOException e) {
                    if (running.get()) {
                        System.err.println("CTRL: client error: " + e.getMessage());
                    }
                }
            }
        }
    }

    private void handleClient(LocalSocket socket, AtomicBoolean running) throws IOException {
        DataInputStream in = new DataInputStream(socket.getInputStream());
        while (running.get()) {
            int cmdByte;
            try {
                cmdByte = in.readUnsignedByte();
            } catch (EOFException eof) {
                return;
            }

            switch (cmdByte) {
                case Protocol.CMD_TOUCH: {
                    int action = in.readUnsignedByte();
                    float x = in.readFloat();
                    float y = in.readFloat();
                    float pressure = in.readFloat();
                    touch.injectTouch(action, x, y, pressure);
                    break;
                }
                case Protocol.CMD_KEY: {
                    int keycode = in.readInt();
                    injectKeyClick(keycode);
                    break;
                }
                case Protocol.CMD_TEXT: {
                    int len = in.readUnsignedShort();
                    if (len > 0 && len <= 4096) {
                        byte[] bytes = new byte[len];
                        in.readFully(bytes);
                        injectText(new String(bytes, StandardCharsets.UTF_8));
                    }
                    break;
                }
                case Protocol.CMD_SET_SCREEN_POWER: {
                    boolean on = in.readUnsignedByte() != 0;
                    DisplayPower.setScreenPower(on);
                    break;
                }
                case CMD_SCROLL: {
                    float x = in.readFloat();
                    float y = in.readFloat();
                    float hScroll = in.readFloat();
                    float vScroll = in.readFloat();
                    injectScroll(x, y, hScroll, vScroll);
                    break;
                }
                default:
                    // Unknown command; ignore or bail if protocol desynced.
                    System.err.println("CTRL: unknown cmd " + cmdByte);
                    return;
            }
        }
    }

    private void injectKeyClick(int keycode) {
        long now = SystemClock.uptimeMillis();
        injectEvent(new KeyEvent(now, now, KeyEvent.ACTION_DOWN, keycode, 0, 0,
                KeyCharacterMap.VIRTUAL_KEYBOARD, 0, 0, InputDevice.SOURCE_KEYBOARD));
        injectEvent(new KeyEvent(now, now, KeyEvent.ACTION_UP, keycode, 0, 0,
                KeyCharacterMap.VIRTUAL_KEYBOARD, 0, 0, InputDevice.SOURCE_KEYBOARD));
    }

    private void injectText(String text) {
        char[] chars = text.toCharArray();
        KeyEvent[] events = charMap.getEvents(chars);
        if (events != null) {
            for (KeyEvent ev : events) {
                injectEvent(ev);
            }
        }
    }

    private void injectScroll(float x, float y, float hScroll, float vScroll) {
        long now = SystemClock.uptimeMillis();
        MotionEvent.PointerProperties[] props = new MotionEvent.PointerProperties[1];
        props[0] = new MotionEvent.PointerProperties();
        props[0].id = 0;
        props[0].toolType = MotionEvent.TOOL_TYPE_MOUSE;

        MotionEvent.PointerCoords[] coords = new MotionEvent.PointerCoords[1];
        coords[0] = new MotionEvent.PointerCoords();
        coords[0].x = x;
        coords[0].y = y;
        coords[0].setAxisValue(MotionEvent.AXIS_HSCROLL, hScroll);
        coords[0].setAxisValue(MotionEvent.AXIS_VSCROLL, vScroll);

        MotionEvent ev = MotionEvent.obtain(
                now, now, MotionEvent.ACTION_SCROLL, 1, props, coords,
                0, 0, 1.0f, 1.0f, 0, 0, InputDevice.SOURCE_MOUSE, 0
        );
        injectEvent(ev);
        ev.recycle();
    }

    private void injectEvent(InputEvent event) {
        try {
            injectMethod.invoke(inputManager, event, INJECT_INPUT_EVENT_MODE_ASYNC);
        } catch (Throwable ignored) {}
    }
}
