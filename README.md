<div align="center">

<img src="assets/shunt-logo.jpg" alt="Shunt Logo" width="160" />

# Shunt

**Rápido, ligero y nativo en Rust: conecta y controla tu teléfono Android desde Windows por Wi-Fi con estética minimalista estilo Linear.**

![Platform](https://img.shields.io/badge/Platform-Windows%2010%2F11%20x64-0B0C10?style=flat-square&logo=windows)
![Language](https://img.shields.io/badge/Written%20in-Rust%202024-F97316?style=flat-square&logo=rust)
![Renderer](https://img.shields.io/badge/Render-Direct3D%2011%20%2F%20DXGI-5E6AD2?style=flat-square)
![Audio](https://img.shields.io/badge/Audio-WASAPI%2048kHz%20Stereo-22C55E?style=flat-square)
![Android](https://img.shields.io/badge/Android-11%20%E2%80%93%2015%20(No%20Root)-3DDC84?style=flat-square&logo=android&logoColor=white)
![License](https://img.shields.io/badge/License-MIT%20%2F%20Apache--2.0-7E8390?style=flat-square)

[**Características**](#-características-principales) · [**Arquitectura**](#-arquitectura) · [**Inicio rápido**](#-inicio-rápido) · [**Atajos**](#-atajos-de-teclado) · [**Compilar**](#-compilar-desde-cero) · [**DRM / Streaming Hub**](#-youtube-netflix-y-prime-video)

</div>

---

## ¿Qué es Shunt?

**Shunt** es una aplicación de escritorio nativa para **Windows** construida en **Rust** que convierte tu teléfono **Android físico** en una ventana *frameless* de ultra-baja latencia sobre tu red local (Wi-Fi/LAN). Sin emuladores pesados, sin root, sin consola negra y con un binario único portable de **~700 KB**.

El diseño prioriza el **95–100% de la pantalla** para tu teléfono: bordes finos al estilo **Linear**, cursor circular tipo **DevTools**, auto-rotación en el mismo tamaño físico y un panel **`Ctrl+K`** arrastrable que solo aparece cuando lo necesitas.

---

## ✨ Características principales

| Área | Qué incluye Shunt |
| :--- | :--- |
| **Vídeo 1080p persistente** | Agente `MediaCodec` H.264 embebido (`low-latency = 1`, cero B-frames, sin el corte de 180 s de `screenrecord`), decodificado con **Windows Media Foundation** y presentado en **Direct3D 11 / DXGI `FLIP_DISCARD`**. |
| **Nitidez real** | Shader HLSL `NV12 → RGB` (BT.709) con *supersampling* **RGSS** en ventanas compactas y recorte exacto de *padding* de macrobloques (cero franjas verdes). |
| **Audio interno en vivo** | Captura interna `REMOTE_SUBMIX` en Android 12+ (`48 kHz` estéreo 16-bit PCM) reproducida directamente en Windows vía **WASAPI** (`Ctrl+U` para silenciar). |
| **Control táctil 1:1** | Socket persistente `localabstract:shunt_ctrl` → `127.0.0.1:27183` (`TCP_NODELAY`) con arrastre continuo (`ACTION_DOWN` / `MOVE` / `UP`), scroll, teclado PC → móvil (`Ctrl+T` / `Ctrl+V`) y cursor circular anti-aliased en GPU. |
| **Conexión sin terminal** | Auto-conexión por **mDNS** y puerto fijo **`:5555`**, ventana visual con **código QR** o **Código / IP**, auto-despertar (`KEYCODE_WAKEUP`) y retorno automático si se pierde la señal. |
| **Pantalla física apagada** | **`Ctrl+S`** (`Luz móvil`) apaga el panel OLED/LCD del teléfono manteniendo Android despierto y controlable desde tu laptop, restaurándolo automáticamente al cerrar. |
| **Productividad diaria** | Panel **`Ctrl+K`** arrastrable (*Vista · Control · Apps · Hub*) con **telemetría en vivo** (`FPS · Mbps · ms · batería %`), selector **`Códec: H.264 / HEVC`**, **`Fijar encima` (`Ctrl+O`)**, capturas PNG sin pérdida (**`Ctrl+Shift+S`** → `Imágenes\Shunt\`), y **Drag & Drop** de archivos (`/sdcard/Download/`) y `.apk` (`adb install -r`). |

---

## 🏗 Arquitectura

```mermaid
flowchart LR
    subgraph Android["Android 11+ (sin root)"]
        vid["VideoCapture (MediaCodec H.264)"]
        aud["AudioCapture (REMOTE_SUBMIX 48kHz)"]
        ctrl["ControlServer (InputManager / DisplayPower)"]
    end

    subgraph Win["Shunt · Windows (Rust)"]
        dec["shunt-decode (Media Foundation + Annex-B)"]
        ren["shunt-render (D3D11/DXGI + HLSL RGSS + Cursor SDF)"]
        was["WASAPI Audio Engine"]
        ui["shunt-app (Frameless UI, Ctrl+K, QR Connect)"]
    end

    vid -->|"ADB exec-out"| dec --> ren
    aud -->|"ADB exec-out"| was
    ui -->|"127.0.0.1:27183 TCP_NODELAY"| ctrl
```

### Estructura del Cargo Workspace

```text
shunt/
├── assets/
│   ├── shunt-logo.jpg       # Identidad visual de Shunt
│   └── shunt.ico            # Icono incrustado en shunt.exe (vía build.rs)
├── scripts/
│   └── build-release.ps1    # Empaquetado reproducible -> dist/Shunt-windows-x64.zip
├── android-server/          # Agente DEX ultraligero (~10.8 KB, embebido en shunt.exe)
│   ├── build.ps1            # Compilación reproducible (javac + d8)
│   └── src/com/shunt/       # VideoCapture, AudioCapture, ControlServer, DisplayPower
└── crates/
    ├── shunt-core/          # Traits (DeviceBackend), config, telemetría y tokens Linear
    ├── shunt-adb/           # Cliente ADB silencioso (CREATE_NO_WINDOW), mDNS y :5555
    ├── shunt-net/           # Framing binario de 3 streams (Video, Audio, Control)
    ├── shunt-decode/        # Parser Annex-B + decodificador Media Foundation H.264
    ├── shunt-render/        # Compositor D3D11/DXGI, shader NV12→RGB, RGSS y cursor SDF
    ├── shunt-input/         # Normalización de puntero/toque con letterboxing
    ├── shunt-ui/            # Estado UI, Command Palette y Unified Streaming Hub
    └── shunt-app/           # Binario final `shunt.exe` (windows_subsystem = "windows")
```

---

## 🚀 Inicio rápido

1. **Requisitos en Windows:**
   - Windows 10/11 x64.
   - `adb` (Android Platform-Tools) instalado — `winget install Google.PlatformTools`.
2. **Requisitos en Android (11 o superior):**
   - Activa **Opciones de desarrollador** y **Depuración inalámbrica** en la misma red Wi-Fi.
   - *(En Xiaomi / Redmi / POCO, activa también **Depuración USB: Ajustes de seguridad** para control táctil).*
3. **Ejecuta `shunt.exe`:**
   - Si tu teléfono ya estaba vinculado, **Shunt** despierta la pantalla si está dormida y conecta automáticamente.
   - Si es la primera vez, se abre la ventana **Escanear QR / Código / IP** para vincularlo en segundos sin escribir comandos.
   - *(Tip: usa **`Ctrl+K` → Apps → `Fijar conexión Wi-Fi (:5555)`** para reconectar al instante en futuros usos).*

---

## ⌨️ Atajos de teclado

| Atajo | Acción |
| :--- | :--- |
| **`Ctrl+K`** | Abrir / cerrar el **Panel de Control** (arrastrable, 4 pestañas) |
| **`Ctrl+A`** | Auto-ajustar la ventana sin bordes negros |
| **`Ctrl+M`** | Alternar modo **`Fit` / `Fill`** |
| **`Ctrl+O`** | **Fijar encima** (*Always-on-Top*) |
| **`Ctrl+U`** | Silenciar / reactivar audio en la laptop |
| **`Ctrl+S`** | Apagar / encender **pantalla física** del teléfono (`Luz móvil`) |
| **`Ctrl+Shift+S`** | Guardar **captura PNG sin pérdida** en `Imágenes\Shunt\` |
| **`Ctrl+Q`** | Desplegar **Wi-Fi / Datos / Bluetooth** (*Quick Settings*) |
| **`Ctrl+N`** | Desplegar barra de **notificaciones** |
| **`Ctrl+T`** | Activar / desactivar **teclado PC → Móvil** |
| **`Ctrl+V`** | Pegar portapapeles de Windows en el teléfono |
| **`Ctrl+H` / `Ctrl+R` / `Alt+←`** | Inicio / Apps recientes / Atrás |
| **`Ctrl+Shift+X`** | Macro: cerrar app actual y volver a Inicio |
| **`Ctrl+1..4`** | **Streaming Hub**: YouTube / Netflix / Prime Video / Disney+ |
| **`F11` / `Esc`** | Pantalla completa / Salir |

---

## 🎬 YouTube, Netflix y Prime Video

- **YouTube** estándar, juegos, redes sociales y apps de productividad funcionan directamente por *mirroring* con audio y vídeo en vivo.
- **Netflix, Amazon Prime Video y Disney+** usan `FLAG_SECURE` y **Widevine DRM** por hardware, por lo que Android bloquea su captura de pantalla. **Shunt no intenta evadir DRM**; en su lugar incluye el **Unified Streaming Hub** (**`Ctrl+K` → Hub** o **`Ctrl+1..4`**) que abre las apps web oficiales en una ventana minimalista de **Microsoft Edge (`--app=`)** con **PlayReady** para disfrutar reproducción oficial en **1080p/4K/HDR**.

---

## 🛠 Compilar desde cero

```powershell
# Requisitos: Rust MSVC (stable) + VS Build Tools (C++)
# Opcional para recompilar el agente Android: OpenJDK 17 + Android SDK (API 33, build-tools 34)

# 1. Recompilar agente DEX embebido (opcional: ya está en android-server/dist/)
powershell -ExecutionPolicy Bypass -File android-server\build.ps1

# 2. Ejecutar tests unitarios
cargo test

# 3. Compilar ejecutable portable optimizado (target\release\shunt.exe)
cargo build --release -p shunt-app

# 4. (Opcional) Generar carpeta portable + ZIP en dist\Shunt-windows-x64.zip
powershell -ExecutionPolicy Bypass -File scripts\build-release.ps1
```

---

## 🛡 Seguridad y privacidad

- **Cero puertos abiertos en LAN:** el canal de control se enlaza exclusivamente en `127.0.0.1:27183` mediante `adb forward`.
- **Conciencia de red (`NetworkTrust`):** la auto-conexión inalámbrica (mDNS / `:5555`) solo se activa en perfiles de Windows **Privados** / **Dominio**; se bloquea automáticamente en redes **Públicas** o desconocidas.
- **Cero telemetría:** Shunt no envía datos, capturas, audio ni portapapeles a ningún servidor externo.
- **Portapapeles opt-in:** se envía al móvil solo cuando pulsas **`Ctrl+V`** explícitamente.

---

## 🗺 Roadmap

- [x] Motor D3D11/DXGI *flip-model* + shader HLSL `NV12 → RGB` + RGSS + cursor SDF
- [x] Agente `MediaCodec` persistente (sin límite de 180 s) + auto-rotación en el sitio
- [x] Audio interno `48 kHz` estéreo en vivo vía WASAPI (`Ctrl+U`)
- [x] Control táctil 1:1 en vivo (`TCP_NODELAY`) + `Luz móvil` (`Ctrl+S`) + auto-despertar
- [x] Ventana visual **QR / Código / IP** + auto-conexión `:5555` + Drag & Drop + captura PNG
- [x] Telemetría en vivo (FPS, Mbps, latencia de decode, batería) en el panel `Ctrl+K`
- [x] Detección real de red privada/pública (`NetworkTrust`) en Windows
- [x] Base **D3D11VA** (`IMFDXGIDeviceManager`) y selector **H.264 / H.265 (HEVC) / AV1** en `shunt-decode` + fallback `video/hevc` → `video/avc` en Android
- [x] Script reproducible de empaquetado portable (`scripts/build-release.ps1`)
- [ ] Compresión de audio **Opus** (`96–128 kbps`) para menor consumo Wi-Fi *(requiere `libopus` / `cmake`)*
- [ ] Instalador `.msi` automatizado *(requiere WiX Toolset)*

---

<div align="center">

Hecho con Rust · **Shunt**

</div>
