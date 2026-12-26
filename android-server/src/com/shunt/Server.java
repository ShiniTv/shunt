package com.shunt;

import android.os.Looper;
import java.util.concurrent.atomic.AtomicBoolean;

/**
 * Lightweight Android-side agent for Shunt Fase 2.
 * Executed via:
 *   CLASSPATH=/data/local/tmp/shunt-server.jar app_process / com.shunt.Server [mode]
 *
 * Modes:
 *   --screen-off   Turns off the physical display panel while keeping mirroring/control active.
 *   --screen-on    Restores the physical display panel.
 *   --audio-pcm    Streams raw 48 kHz stereo 16-bit PCM internal audio to stdout.
 */
public final class Server {
    private Server() {}

    public static void main(String[] args) {
        if (args.length == 0) {
            System.err.println("Shunt Server v0.2 — Modes: --screen-off | --screen-on | --audio-pcm");
            System.exit(1);
        }

        String mode = args[0];
        switch (mode) {
            case "--screen-off": {
                boolean ok = DisplayPower.setScreenPower(false);
                System.out.println(ok ? "OK:screen-off" : "ERR:screen-off");
                System.exit(ok ? 0 : 2);
                break;
            }
            case "--screen-on": {
                boolean ok = DisplayPower.setScreenPower(true);
                System.out.println(ok ? "OK:screen-on" : "ERR:screen-on");
                System.exit(ok ? 0 : 2);
                break;
            }
            case "--audio-pcm": {
                System.err.println("AUDIO: preparing looper");
                Looper.prepareMainLooper();
                AtomicBoolean running = new AtomicBoolean(true);
                Runtime.getRuntime().addShutdownHook(new Thread(() -> running.set(false)));
                try {
                    AudioCapture.streamPcm(System.out, running);
                } catch (Throwable t) {
                    System.err.println("ERR:audio:" + t.getClass().getName() + ": " + t.getMessage());
                    t.printStackTrace(System.err);
                    System.exit(3);
                }
                break;
            }
            case "--video": {
                int width = args.length > 1 ? Integer.parseInt(args[1]) : 1080;
                int height = args.length > 2 ? Integer.parseInt(args[2]) : 2460;
                int bitrate = args.length > 3 ? Integer.parseInt(args[3]) : 20_000_000;
                int fps = args.length > 4 ? Integer.parseInt(args[4]) : 60;
                String codecArg = args.length > 5 ? args[5] : "h264";
                String mime = "hevc".equalsIgnoreCase(codecArg) || "h265".equalsIgnoreCase(codecArg)
                        ? "video/hevc"
                        : "video/avc";
                AtomicBoolean running = new AtomicBoolean(true);
                Runtime.getRuntime().addShutdownHook(new Thread(() -> running.set(false)));
                try {
                    VideoCapture.streamVideo(System.out, width, height, bitrate, fps, mime, running);
                } catch (Throwable t) {
                    System.err.println("ERR:video:" + t.getClass().getName() + ": " + t.getMessage());
                    t.printStackTrace(System.err);
                    System.exit(5);
                }
                break;
            }
            case "--control": {
                Looper.prepareMainLooper();
                AtomicBoolean running = new AtomicBoolean(true);
                Runtime.getRuntime().addShutdownHook(new Thread(() -> running.set(false)));
                try {
                    new ControlServer().run(running);
                } catch (Throwable t) {
                    System.err.println("ERR:control:" + t.getClass().getName() + ": " + t.getMessage());
                    t.printStackTrace(System.err);
                    System.exit(4);
                }
                break;
            }
            default:
                System.err.println("Unknown mode: " + mode);
                System.exit(1);
        }
    }
}
