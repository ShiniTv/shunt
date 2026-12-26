package com.shunt;

import android.hardware.display.VirtualDisplay;
import android.media.MediaCodec;
import android.media.MediaCodecInfo;
import android.media.MediaFormat;
import android.os.Build;
import android.os.IBinder;
import android.view.Surface;
import java.io.IOException;
import java.io.OutputStream;
import java.lang.reflect.Method;
import java.nio.ByteBuffer;
import java.util.concurrent.atomic.AtomicBoolean;

/**
 * Persistent low-latency H.264 screen encoder using Android `MediaCodec` + `SurfaceControl`.
 * Eliminates `screenrecord`'s hard 180-second timeout and enables realtime encoding flags
 * (`KEY_LOW_LATENCY = 1`, `KEY_PRIORITY = 0`, zero B-frames).
 */
public final class VideoCapture {
    private static final String MIME_AVC = "video/avc";
    private static final String MIME_HEVC = "video/hevc";
    private static final int TIMEOUT_US = 10_000;

    private VideoCapture() {}

    public static void streamH264(
            OutputStream out,
            int width,
            int height,
            int bitrate,
            int fps,
            AtomicBoolean running
    ) throws Exception {
        streamVideo(out, width, height, bitrate, fps, MIME_AVC, running);
    }

    public static void streamVideo(
            OutputStream out,
            int width,
            int height,
            int bitrate,
            int fps,
            String preferredMime,
            AtomicBoolean running
    ) throws Exception {
        int w = alignEven(Math.max(360, width));
        int h = alignEven(Math.max(360, height));

        String activeMime = preferredMime != null ? preferredMime : MIME_AVC;
        MediaCodec codec;
        MediaFormat format;
        try {
            format = buildFormat(activeMime, w, h, bitrate, fps);
            codec = MediaCodec.createEncoderByType(activeMime);
            codec.configure(format, null, null, MediaCodec.CONFIGURE_FLAG_ENCODE);
        } catch (Throwable t) {
            if (!MIME_AVC.equals(activeMime)) {
                System.err.println("VIDEO: " + activeMime + " unavailable (" + t.getMessage() + "), falling back to H.264");
                activeMime = MIME_AVC;
                format = buildFormat(activeMime, w, h, bitrate, fps);
                codec = MediaCodec.createEncoderByType(activeMime);
                codec.configure(format, null, null, MediaCodec.CONFIGURE_FLAG_ENCODE);
            } else {
                throw t;
            }
        }
        Surface inputSurface = codec.createInputSurface();

        IBinder displayToken = null;
        VirtualDisplay virtualDisplay = null;
        try {
            displayToken = createSurfaceControlDisplay(inputSurface, w, h);
            if (displayToken == null) {
                throw new IOException("SurfaceControl display creation returned null");
            }

            codec.start();
            System.err.println("VIDEO: MediaCodec " + activeMime + " started " + w + "x" + h + " @" + fps + "fps");

            MediaCodec.BufferInfo info = new MediaCodec.BufferInfo();
            byte[] ioBuf = new byte[64 * 1024];
            byte[] csd = null;

            while (running.get()) {
                int idx = codec.dequeueOutputBuffer(info, TIMEOUT_US);
                if (idx == MediaCodec.INFO_TRY_AGAIN_LATER) {
                    continue;
                }
                if (idx == MediaCodec.INFO_OUTPUT_FORMAT_CHANGED) {
                    continue;
                }
                if (idx < 0) {
                    continue;
                }

                try {
                    ByteBuffer outBuf = codec.getOutputBuffer(idx);
                    if (outBuf != null && info.size > 0) {
                        outBuf.position(info.offset);
                        outBuf.limit(info.offset + info.size);

                        if (info.size > ioBuf.length) {
                            ioBuf = new byte[info.size];
                        }
                        outBuf.get(ioBuf, 0, info.size);

                        boolean isConfig = (info.flags & MediaCodec.BUFFER_FLAG_CODEC_CONFIG) != 0;
                        boolean isKey = (info.flags & MediaCodec.BUFFER_FLAG_KEY_FRAME) != 0;

                        if (isConfig) {
                            csd = new byte[info.size];
                            System.arraycopy(ioBuf, 0, csd, 0, info.size);
                            out.write(csd, 0, csd.length);
                        } else {
                            if (isKey && csd != null) {
                                out.write(csd, 0, csd.length);
                            }
                            out.write(ioBuf, 0, info.size);
                        }
                        out.flush();
                    }
                } finally {
                    codec.releaseOutputBuffer(idx, false);
                }
            }
        } finally {
            try {
                codec.stop();
            } catch (Throwable ignored) {}
            try {
                codec.release();
            } catch (Throwable ignored) {}
            try {
                inputSurface.release();
            } catch (Throwable ignored) {}
            if (displayToken != null) {
                destroySurfaceControlDisplay(displayToken);
            }
            if (virtualDisplay != null) {
                virtualDisplay.release();
            }
        }
    }

    private static IBinder createSurfaceControlDisplay(Surface surface, int width, int height) {
        try {
            Class<?> sc = Class.forName("android.view.SurfaceControl");
            Method createDisplay = sc.getMethod("createDisplay", String.class, boolean.class);
            // Use secure=false first (required on many Android 12+ OEM builds under UID shell);
            // fall back to secure=true only if needed.
            IBinder token = (IBinder) createDisplay.invoke(null, "shunt-video", false);
            if (token == null) {
                token = (IBinder) createDisplay.invoke(null, "shunt-video", true);
            }
            if (token == null) {
                return null;
            }

            Method openTx = sc.getMethod("openTransaction");
            Method closeTx = sc.getMethod("closeTransaction");
            Method setSurface = sc.getMethod("setDisplaySurface", IBinder.class, Surface.class);
            Method setProjection = sc.getMethod(
                    "setDisplayProjection",
                    IBinder.class,
                    int.class,
                    android.graphics.Rect.class,
                    android.graphics.Rect.class
            );
            Method setLayerStack = sc.getMethod("setDisplayLayerStack", IBinder.class, int.class);

            android.graphics.Rect displayRect = new android.graphics.Rect(0, 0, width, height);
            android.graphics.Rect layerRect = queryLogicalDisplayRect(width, height);

            openTx.invoke(null);
            try {
                setSurface.invoke(null, token, surface);
                setProjection.invoke(null, token, 0, layerRect, displayRect);
                setLayerStack.invoke(null, token, 0);
            } finally {
                closeTx.invoke(null);
            }
            return token;
        } catch (Throwable t) {
            System.err.println("VIDEO: SurfaceControl failed: " + t.getClass().getName() + ": " + t.getMessage());
            t.printStackTrace(System.err);
            return null;
        }
    }

    private static android.graphics.Rect queryLogicalDisplayRect(int fallbackW, int fallbackH) {
        try {
            Class<?> dmg = Class.forName("android.hardware.display.DisplayManagerGlobal");
            Method getInstance = dmg.getMethod("getInstance");
            Object global = getInstance.invoke(null);
            Method getInfo = dmg.getMethod("getDisplayInfo", int.class);
            Object info = getInfo.invoke(global, 0);
            if (info != null) {
                int lw = info.getClass().getField("logicalWidth").getInt(info);
                int lh = info.getClass().getField("logicalHeight").getInt(info);
                if (lw > 0 && lh > 0) {
                    return new android.graphics.Rect(0, 0, lw, lh);
                }
            }
        } catch (Throwable ignored) {}
        return new android.graphics.Rect(0, 0, fallbackW, fallbackH);
    }

    private static void destroySurfaceControlDisplay(IBinder token) {
        try {
            Class<?> sc = Class.forName("android.view.SurfaceControl");
            Method destroy = sc.getMethod("destroyDisplay", IBinder.class);
            destroy.invoke(null, token);
        } catch (Throwable ignored) {}
    }

    private static MediaFormat buildFormat(String mime, int w, int h, int bitrate, int fps) {
        MediaFormat format = MediaFormat.createVideoFormat(mime, w, h);
        format.setInteger(MediaFormat.KEY_COLOR_FORMAT,
                MediaCodecInfo.CodecCapabilities.COLOR_FormatSurface);
        format.setInteger(MediaFormat.KEY_BIT_RATE, bitrate);
        format.setInteger(MediaFormat.KEY_FRAME_RATE, fps);
        format.setInteger(MediaFormat.KEY_I_FRAME_INTERVAL, 2);
        format.setInteger(MediaFormat.KEY_PRIORITY, 0);
        if (Build.VERSION.SDK_INT >= 30) {
            format.setInteger("low-latency", 1);
        }
        format.setInteger("max-bframes", 0);
        return format;
    }

    private static int alignEven(int v) {
        return v & ~1;
    }
}
