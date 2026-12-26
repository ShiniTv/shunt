package com.shunt;

import android.content.Context;
import android.content.ContextWrapper;
import android.content.pm.ApplicationInfo;
import android.media.AudioAttributes;
import android.media.AudioFormat;
import android.media.AudioRecord;
import android.media.MediaRecorder;
import android.os.Build;
import android.os.Process;
import java.io.IOException;
import java.io.OutputStream;
import java.lang.reflect.Constructor;
import java.lang.reflect.Field;
import java.lang.reflect.Method;
import java.util.concurrent.atomic.AtomicBoolean;

/**
 * Captures internal Android system audio (48 kHz stereo 16-bit PCM) via REMOTE_SUBMIX
 * under UID `shell` (2000) without root.
 *
 * On Android 12+ (API 31+), AudioFlinger/AppOps verifies that the AttributionSource packageName
 * matches UID 2000 (`com.android.shell`) rather than `"android"`.
 */
public final class AudioCapture {
    public static final int SAMPLE_RATE = 48_000;
    public static final int CHANNEL_CONFIG = AudioFormat.CHANNEL_IN_STEREO;
    public static final int AUDIO_FORMAT = AudioFormat.ENCODING_PCM_16BIT;
    // 10 ms stereo 16-bit PCM chunk = 480 * 2 * 2 = 1920 bytes
    public static final int CHUNK_BYTES = 1920;

    private AudioCapture() {}

    public static void streamPcm(OutputStream out, AtomicBoolean running) throws IOException {
        System.err.println("AUDIO: pid=" + Process.myPid() + " uid=" + Process.myUid() + " sdk=" + Build.VERSION.SDK_INT);
        int minBuf = AudioRecord.getMinBufferSize(SAMPLE_RATE, CHANNEL_CONFIG, AUDIO_FORMAT);
        if (minBuf <= 0) {
            minBuf = CHUNK_BYTES * 8;
        }
        int bufSize = Math.max(minBuf, CHUNK_BYTES * 4);

        AudioRecord record = createAudioRecord(bufSize);
        if (record == null || record.getState() != AudioRecord.STATE_INITIALIZED) {
            if (record != null) {
                record.release();
            }
            throw new IOException("AudioRecord(REMOTE_SUBMIX) failed to initialize");
        }

        byte[] pcm = new byte[CHUNK_BYTES];
        try {
            record.startRecording();
            int recState = record.getRecordingState();
            System.err.println("AUDIO: state=" + record.getState() + " recState=" + recState + " (3=RECORDING)");
            if (recState != AudioRecord.RECORDSTATE_RECORDING) {
                throw new IOException("AudioRecord did not enter RECORDSTATE_RECORDING (got " + recState + ")");
            }
            while (running.get()) {
                int read = record.read(pcm, 0, pcm.length, AudioRecord.READ_BLOCKING);
                if (read > 0) {
                    out.write(pcm, 0, read);
                    out.flush();
                } else {
                    System.err.println("AUDIO: read returned " + read);
                    break;
                }
            }
        } finally {
            try {
                record.stop();
            } catch (Throwable ignored) {}
            record.release();
        }
    }

    private static AudioRecord createAudioRecord(int bufSize) {
        fillActivityThreadAppInfo();

        AudioFormat format = new AudioFormat.Builder()
                .setEncoding(AUDIO_FORMAT)
                .setSampleRate(SAMPLE_RATE)
                .setChannelMask(CHANNEL_CONFIG)
                .build();

        AudioRecord.Builder builder = new AudioRecord.Builder()
                .setAudioFormat(format)
                .setBufferSizeInBytes(bufSize);

        Context shellCtx = createShellContext();
        if (shellCtx != null && Build.VERSION.SDK_INT >= 31) {
            try {
                Method setContext = AudioRecord.Builder.class.getMethod("setContext", Context.class);
                setContext.invoke(builder, shellCtx);
                System.err.println("AUDIO: attached shell Context");
            } catch (Throwable t) {
                System.err.println("AUDIO: setContext failed: " + t.getMessage());
            }
        }

        boolean presetApplied = false;
        try {
            AudioAttributes.Builder ab = new AudioAttributes.Builder();
            Method setInternal = AudioAttributes.Builder.class
                    .getMethod("setInternalCapturePreset", int.class);
            setInternal.invoke(ab, MediaRecorder.AudioSource.REMOTE_SUBMIX);
            AudioAttributes attrs = ab.build();

            Method setAttrs = AudioRecord.Builder.class
                    .getMethod("setAudioAttributes", AudioAttributes.class);
            setAttrs.invoke(builder, attrs);
            presetApplied = true;
            System.err.println("AUDIO: applied @SystemApi setInternalCapturePreset(REMOTE_SUBMIX)");
        } catch (Throwable t) {
            System.err.println("AUDIO: setInternalCapturePreset unavailable: " + t.getMessage());
        }

        if (!presetApplied) {
            builder.setAudioSource(MediaRecorder.AudioSource.REMOTE_SUBMIX);
        }

        return builder.build();
    }

    /**
     * Populates `ActivityThread.sCurrentActivityThread.mBoundApplication.appInfo.packageName`
     * with `"com.android.shell"` so native AudioRecord / AppOps checks match UID 2000.
     */
    private static void fillActivityThreadAppInfo() {
        try {
            Class<?> atClass = Class.forName("android.app.ActivityThread");
            Constructor<?> atCtor = atClass.getDeclaredConstructor();
            atCtor.setAccessible(true);
            Object at = atCtor.newInstance();

            Field sCurrent = atClass.getDeclaredField("sCurrentActivityThread");
            sCurrent.setAccessible(true);
            Object existing = sCurrent.get(null);
            if (existing != null) {
                at = existing;
            } else {
                sCurrent.set(null, at);
            }

            Class<?> appBindDataClass = Class.forName("android.app.ActivityThread$AppBindData");
            Constructor<?> bindCtor = appBindDataClass.getDeclaredConstructor();
            bindCtor.setAccessible(true);
            Object bindData = bindCtor.newInstance();

            ApplicationInfo appInfo = new ApplicationInfo();
            appInfo.packageName = "com.android.shell";
            appInfo.uid = Process.myUid();

            Field appInfoField = appBindDataClass.getDeclaredField("appInfo");
            appInfoField.setAccessible(true);
            appInfoField.set(bindData, appInfo);

            Field mBoundField = atClass.getDeclaredField("mBoundApplication");
            mBoundField.setAccessible(true);
            mBoundField.set(at, bindData);
            System.err.println("AUDIO: populated ActivityThread.mBoundApplication=com.android.shell");
        } catch (Throwable t) {
            System.err.println("AUDIO: fillActivityThreadAppInfo failed: " + t.getMessage());
        }
    }

    private static Context createShellContext() {
        try {
            Class<?> atClass = Class.forName("android.app.ActivityThread");
            Method currentAt = atClass.getDeclaredMethod("currentActivityThread");
            Object at = currentAt.invoke(null);
            if (at == null) {
                return null;
            }
            Method getSystemContext = atClass.getDeclaredMethod("getSystemContext");
            Context sys = (Context) getSystemContext.invoke(at);
            if (sys == null) {
                return null;
            }
            final Context pkgCtx = sys.createPackageContext("com.android.shell", Context.CONTEXT_IGNORE_SECURITY);
            return new ContextWrapper(pkgCtx) {
                @Override
                public String getPackageName() {
                    return "com.android.shell";
                }

                public String getOpPackageName() {
                    return "com.android.shell";
                }

                @Override
                public android.content.AttributionSource getAttributionSource() {
                    return new android.content.AttributionSource.Builder(Process.myUid())
                            .setPackageName("com.android.shell")
                            .build();
                }
            };
        } catch (Throwable t) {
            System.err.println("AUDIO: createShellContext failed: " + t.getMessage());
            return null;
        }
    }
}
