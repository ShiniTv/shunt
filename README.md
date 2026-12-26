# Shunt

Aplicación nativa de escritorio para **Windows 10/11** escrita en **Rust** para conectar tu teléfono **Android físico por red local (Wi-Fi/LAN)** con *mirroring* **1080p**, audio interno en vivo, control táctil 1:1 y una interfaz minimalista estilo **Linear**.

Repositorio: https://github.com/ShiniTv/shunt

## Características actuales

- **Vídeo `MediaCodec` H.264 persistente (1080p @ 20 Mbps):** sin el corte de 180 s de `screenrecord`, decodificado con **Windows Media Foundation** + renderizado **Direct3D 11 / DXGI `FLIP_DISCARD`**, *supersampling* RGSS y recorte exacto sin bordes verdes.
- **Audio interno en vivo (`48 kHz` estéreo):** captura vía `REMOTE_SUBMIX` en Android 12+ (`veloz-server.jar` embebido en el ejecutable) → reproducción nativa **Windows WASAPI** (`Ctrl+U` para silenciar).
- **Control táctil 1:1 en vivo:** socket persistente `localabstract:veloz_ctrl` → `127.0.0.1:27183` (`TCP_NODELAY`), arrastre continuo (`ACTION_DOWN`/`MOVE`/`UP`), scroll, teclado PC → móvil (`Ctrl+T` / `Ctrl+V`) y **cursor circular estilo DevTools** en GPU.
- **Conexión visual sin terminal:** auto-conexión por **mDNS** y puerto fijo **`:5555`**, ventana estilo *Linear* con **Escanear QR** o **Código / IP**, auto-despertar (`KEYCODE_WAKEUP`) y retorno automático a conexión si se pierde la señal.
- **Pantalla física apagada (`Ctrl+S`):** apaga el panel OLED/LCD del teléfono manteniendo Android activo y restaurándolo automáticamente al cerrar.
- **Productividad:** panel **`Ctrl+K`** arrastrable con pestañas (*Vista · Control · Apps · Hub*), **`Fijar encima` (`Ctrl+O`)**, **captura PNG sin pérdida (`Ctrl+Shift+S` → `Imágenes\Shunt\`)**, **Drag & Drop** de archivos (`/sdcard/Download/`) y `.apk` (`adb install -r`).
- **Unified Streaming Hub:** acceso rápido en 1 clic a **YouTube, Netflix, Amazon Prime Video y Disney+** vía **Microsoft Edge `--app=`** (soporte oficial PlayReady 1080p/4K HDR sin evadir DRM).

## Atajos principales

| Atajo | Acción |
|---|---|
| `Ctrl+K` | Abrir / cerrar Panel de Control (arrastrable) |
| `Ctrl+A` | Auto-ajustar ventana sin bordes negros |
| `Ctrl+M` | Alternar `Fit` / `Fill` |
| `Ctrl+O` | Fijar encima (*Always-on-Top*) |
| `Ctrl+U` | Silenciar / activar audio en la laptop |
| `Ctrl+S` | Apagar / encender pantalla física del teléfono |
| `Ctrl+Shift+S` | Guardar captura PNG en `Imágenes\Shunt\` |
| `Ctrl+Q` | Panel rápido Wi-Fi / Datos / Bluetooth |
| `Ctrl+N` | Barra de notificaciones |
| `Ctrl+T` | Activar / desactivar teclado PC → Móvil |
| `Ctrl+V` | Pegar portapapeles de Windows en el móvil |
| `Ctrl+H` / `Ctrl+R` / `Alt+←` | Inicio / Recientes / Atrás |
| `Ctrl+1..4` | YouTube / Netflix / Prime Video / Disney+ (Hub) |
| `F11` / `Esc` | Pantalla completa / Cerrar |

## Compilar desde cero

```powershell
# 1. Recompilar agente Android DEX (opcional: ya incluido en android-server/dist/)
powershell -ExecutionPolicy Bypass -File android-server\build.ps1

# 2. Tests y binario release silencioso (sin consola negra)
cargo test
cargo build --release -p veloz-app
```

El ejecutable final portable (`target\release\veloz-app.exe`, `~600 KB`) incluye `veloz-server.jar` embebido y no requiere consola ni runtimes externos.
