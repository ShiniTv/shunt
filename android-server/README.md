# Veloz Android Server (`veloz-server.jar`) — Fase 2

Agente DEX ultraligero (~60–100 KB) desplegado en `/data/local/tmp/veloz-server.jar` y ejecutado bajo UID `shell` (2000) mediante `app_process`:

```text
adb push veloz-server.jar /data/local/tmp/veloz-server.jar
adb shell CLASSPATH=/data/local/tmp/veloz-server.jar app_process / com.veloz.Server
```

## Capacidades (sin *root* en Android 11/12+)

1. **Vídeo H.264/HEVC de ultra-baja latencia** (`MediaCodec` + `VirtualDisplay`).
2. **Audio del sistema → laptop** (`REMOTE_SUBMIX` / `AudioPlaybackCapture` → Opus/PCM).
3. **Pantalla física apagada** (`DisplayPower` → `SurfaceControl.setDisplayPowerMode(POWER_MODE_OFF)`).
4. **Control táctil continuo 1:1** (`InputManager.injectInputEvent` con `ACTION_DOWN` / `ACTION_MOVE` / `ACTION_UP`).
