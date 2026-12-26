#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

//! Shunt — Live Android screen mirroring & control in a frameless D3D11 Linear window.

mod audio;
mod connect;
mod control;
mod panel;

use std::ffi::c_void;
use std::io::Read;
use std::mem::size_of;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::mpsc::{self, Sender};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant};

use panel::{
    ACTION_APP_INSTAGRAM, ACTION_APP_SETTINGS, ACTION_APP_WHATSAPP, ACTION_APP_YOUTUBE,
    ACTION_AUTO_FIT, ACTION_BACK, ACTION_CLOSE_APP, ACTION_FULLSCREEN, ACTION_HOME,
    ACTION_HUB_DISNEY, ACTION_HUB_NETFLIX, ACTION_HUB_PRIME, ACTION_HUB_YOUTUBE,
    ACTION_NOTIFICATIONS, ACTION_PASTE_CLIPBOARD, ACTION_PIN_WIFI_5555, ACTION_POWER,
    ACTION_QUICK_SETTINGS, ACTION_RECENTS, ACTION_SCALE_COMPACT, ACTION_SCALE_LARGE,
    ACTION_SCREEN_OFF_TOGGLE, ACTION_SCREENSHOT, ACTION_TOGGLE_CODEC, ACTION_TOGGLE_FILL,
    ACTION_TOGGLE_KEYBOARD, ACTION_TOGGLE_TOPMOST, ACTION_VOL_DOWN, ACTION_VOL_UP, OptionsPanel,
    WM_SHUNT_PANEL_ACTION,
};
use shunt_adb::{AdbClient, extract_ip, load_last_ip, save_last_ip};
use shunt_core::tokens;
use shunt_core::{AspectMode, ShuntConfig, VideoCodec};
use shunt_decode::{
    AnnexBSplitter, MfH264Decoder, Nv12Frame, create_dxgi_device_manager, nal_unit_type,
};
use shunt_input::normalize_pointer;
use shunt_render::compute_viewport;
use shunt_render::d3d11::{D3d11Renderer, TouchCursorState, is_device_lost};
use shunt_ui::launcher::{launch_streaming_service, parse_service_alias};
use shunt_ui::{StreamingService, UiState};
use windows::Win32::Foundation::{COLORREF, HWND, LPARAM, LRESULT, POINT, RECT, WPARAM};
use windows::Win32::Graphics::Dwm::{
    DWM_WINDOW_CORNER_PREFERENCE, DWMWCP_DONOTROUND, DWMWCP_ROUND, DWMWA_BORDER_COLOR,
    DWMWA_USE_IMMERSIVE_DARK_MODE, DWMWA_WINDOW_CORNER_PREFERENCE, DwmSetWindowAttribute,
};
use windows::Win32::Graphics::Gdi::{
    GetMonitorInfoW, MONITOR_DEFAULTTONEAREST, MONITORINFO, MonitorFromWindow, ScreenToClient,
};
use windows::Win32::System::DataExchange::{CloseClipboard, GetClipboardData, OpenClipboard};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::Memory::{GlobalLock, GlobalSize, GlobalUnlock};
use windows::Win32::UI::Input::KeyboardAndMouse::{
    GetKeyState, TME_LEAVE, TRACKMOUSEEVENT, TrackMouseEvent, VK_BACK, VK_CONTROL, VK_DELETE,
    VK_DOWN, VK_ESCAPE, VK_F11, VK_LEFT, VK_MENU, VK_RETURN, VK_RIGHT, VK_SHIFT, VK_TAB, VK_UP,
};
use windows::Win32::UI::Shell::{DragAcceptFiles, DragFinish, DragQueryFileW, HDROP};
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, DispatchMessageW, GetClientRect, GetWindowLongPtrW,
    GetWindowPlacement, GetWindowRect, HTBOTTOM, HTBOTTOMLEFT, HTBOTTOMRIGHT, HTCAPTION,
    HTCLIENT, HTLEFT, HTRIGHT, HTTOP, HTTOPLEFT, HTTOPRIGHT, HWND_NOTOPMOST, HWND_TOPMOST,
    IDC_ARROW, LoadCursorW, LoadIconW, MSG, NCCALCSIZE_PARAMS, PM_REMOVE, PeekMessageW, PostQuitMessage,
    RegisterClassW, SW_SHOW, SWP_FRAMECHANGED, SWP_NOMOVE, SWP_NOOWNERZORDER, SWP_NOSIZE,
    SWP_NOZORDER, SetCursor, SetWindowLongPtrW, SetWindowPlacement, SetWindowPos, ShowWindow,
    TranslateMessage, WINDOW_EX_STYLE, WINDOW_LONG_PTR_INDEX, WINDOW_STYLE, WINDOWPLACEMENT,
    WM_CHAR, WM_DESTROY, WM_DROPFILES, WM_ERASEBKGND, WM_KEYDOWN, WM_LBUTTONDOWN, WM_LBUTTONUP,
    WM_MOUSEMOVE, WM_MOUSEWHEEL, WM_NCCALCSIZE, WM_NCCREATE, WM_NCHITTEST, WM_PAINT,
    WM_RBUTTONDOWN, WM_SETCURSOR, WM_SIZE, WM_SYSKEYDOWN, WNDCLASSW, WS_MAXIMIZEBOX,
    WS_MINIMIZEBOX, WS_POPUP, WS_SYSMENU, WS_THICKFRAME,
};
const WM_MOUSELEAVE_MSG: u32 = 0x02A3;
use windows::core::{PCWSTR, w};

const RESIZE_BORDER_PX: i32 = 6;
const CORNER_BORDER_PX: i32 = 10;
const TOP_DRAG_ZONE_PX: i32 = 30;
const GWLP_USERDATA_INDEX: WINDOW_LONG_PTR_INDEX = WINDOW_LONG_PTR_INDEX(-21);
const STREAM_BITRATE: u32 = 20_000_000;

enum DeviceAction {
    Tap(u32, u32),
    Swipe(u32, u32, u32, u32, u32),
    Key(u32),
    Text(String),
    Notifications,
    QuickSettings,
    SetScreenPower(bool),
    PinWifi5555,
    CloseCurrentApp,
    LaunchPackage(&'static str),
    LaunchAction(&'static str),
    DropFile(String),
    Screenshot,
}

struct AppState {
    renderer: Option<D3d11Renderer>,
    panel: Option<OptionsPanel>,
    ui: UiState,
    saved_placement: WINDOWPLACEMENT,
    latest_frame: Arc<Mutex<Option<Nv12Frame>>>,
    input_tx: Option<Sender<DeviceAction>>,
    control: control::ControlClient,
    live_touch_active: bool,
    phone_size: (u32, u32),
    video_size: (u32, u32),
    drag_start: Option<(u32, u32)>,
    drag_start_time: Option<Instant>,
    keyboard_enabled: bool,
    physical_screen_on: bool,
    always_on_top: bool,
    cursor: TouchCursorState,
    tracking_mouse: bool,
    cursor_dirty: bool,
    audio_muted: Arc<AtomicBool>,
    use_hevc: Arc<AtomicBool>,
    restart_video: Arc<AtomicBool>,
    active_video_child: Arc<Mutex<Option<std::process::Child>>>,
    closing_for_disconnect: bool,
    running: Arc<AtomicBool>,
}

enum SessionEnd {
    UserQuit,
    Disconnected,
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let config = ShuntConfig::default();

    if args.iter().any(|a| a == "--devices") {
        print_adb_devices();
        return;
    }

    if let Some(pos) = args.iter().position(|a| a == "--hub") {
        let Some(name) = args.get(pos + 1) else {
            eprintln!("Uso: shunt-app --hub <youtube|netflix|prime|disney>");
            std::process::exit(1);
        };
        let Some(service) = parse_service_alias(name) else {
            eprintln!("Servicio desconocido: {name}. Opciones: youtube, netflix, prime, disney.");
            std::process::exit(1);
        };
        if let Err(err) = launch_streaming_service(service) {
            eprintln!("Error: {err}");
            std::process::exit(1);
        }
        println!("Abriendo {} en Unified Streaming Hub (Edge --app)...", service.name());
        return;
    }

    let mut connect_addr = args
        .iter()
        .position(|a| a == "--connect")
        .and_then(|pos| args.get(pos + 1))
        .cloned();
    let headless_check = args.iter().any(|arg| arg == "--headless-check");

    println!(
        "Shunt v{} — Mirroring en Vivo D3D11 (Linear Style)",
        env!("CARGO_PKG_VERSION")
    );
    println!(
        "Atajos: Ctrl+K Panel de Opciones | Ctrl+A Auto-Ajustar | Ctrl+M Fit/Fill | F11 Fullscreen | Esc salir"
    );

    loop {
        match run_window(config.clone(), connect_addr.take(), headless_check) {
            Ok(SessionEnd::UserQuit) => break,
            Ok(SessionEnd::Disconnected) => {
                println!("Conexión perdida con el teléfono. Volviendo a la ventana de conexión...");
                continue;
            }
            Err(err) => {
                eprintln!("Error iniciando Shunt: {err}");
                std::process::exit(1);
            }
        }
    }
}

fn print_adb_devices() {
    let client = match AdbClient::locate() {
        Ok(c) => c,
        Err(err) => {
            eprintln!("{err}");
            return;
        }
    };
    println!("ADB: {}", client.adb_path().display());
    match client.list_devices() {
        Ok(devices) if devices.is_empty() => {
            println!("No hay dispositivos Android conectados (USB o Wi-Fi).");
        }
        Ok(devices) => {
            println!("Dispositivos detectados ({}):", devices.len());
            for dev in devices {
                let size = if dev.is_online() {
                    client
                        .screen_size(&dev.serial)
                        .map(|(w, h)| format!("{w}x{h}"))
                        .unwrap_or_else(|_| "?".into())
                } else {
                    "-".into()
                };
                println!(
                    "  - {} [{}] {:?} ({})",
                    dev.display_name(),
                    dev.state,
                    dev.transport,
                    size
                );
            }
        }
        Err(err) => eprintln!("Error consultando ADB: {err}"),
    }
}

const EMBEDDED_SERVER_JAR: &[u8] =
    include_bytes!("../../../android-server/dist/shunt-server.jar");

fn find_server_jar() -> Option<std::path::PathBuf> {
    // Prefer writing the embedded jar to %LOCALAPPDATA%\Shunt so the .exe is 100% standalone.
    if let Some(local) = std::env::var_os("LOCALAPPDATA") {
        let dir = std::path::PathBuf::from(local).join("Shunt");
        let target = dir.join("shunt-server.jar");
        let needs_write = match std::fs::read(&target) {
            Ok(existing) => existing != EMBEDDED_SERVER_JAR,
            Err(_) => true,
        };
        if !needs_write {
            return Some(target);
        }
        if std::fs::create_dir_all(&dir).is_ok()
            && std::fs::write(&target, EMBEDDED_SERVER_JAR).is_ok()
        {
            return Some(target);
        }
    }

    let relative = std::path::Path::new("android-server").join("dist").join("shunt-server.jar");
    if relative.is_file() {
        return Some(relative);
    }
    if let Ok(exe) = std::env::current_exe() {
        for ancestor in exe.ancestors().skip(1).take(4) {
            let candidate = ancestor.join(&relative);
            if candidate.is_file() {
                return Some(candidate);
            }
        }
    }
    None
}

fn kill_active_child(slot: &Arc<Mutex<Option<std::process::Child>>>) {
    if let Ok(mut guard) = slot.lock() {
        if let Some(mut c) = guard.take() {
            let _ = c.kill();
            let _ = c.wait();
        }
    }
}

fn resolve_target_device(connect_addr: Option<&str>) -> Option<(AdbClient, String, (u32, u32))> {
    let client = AdbClient::locate().ok()?;
    let _ = client.start_server();

    if let Some(addr) = connect_addr {
        let _ = client.connect(addr);
    }

    // Try auto-connecting via mDNS first, then fall back to remembered IP on fixed port :5555.
    // Respect the Windows network trust boundary: skip wireless auto-connect on Public/Unknown networks.
    let mut devices = client.list_devices().unwrap_or_default();
    if !devices.iter().any(|d| d.is_online()) {
        let trust = shunt_adb::detect_network_trust();
        if trust.allows_wireless_auto_connect() {
            if let Ok(services) = client.mdns_services() {
                if let Some(conn_svc) = services
                    .iter()
                    .find(|s| s.service_type == "_adb-tls-connect._tcp")
                {
                    if let Some(ip) = extract_ip(&conn_svc.addr) {
                        save_last_ip(ip);
                    }
                    let _ = client.connect(&conn_svc.addr);
                    devices = client.list_devices().unwrap_or_default();
                }
            }
            if !devices.iter().any(|d| d.is_online()) {
                if let Some(last_ip) = load_last_ip() {
                    let fixed = format!("{last_ip}:5555");
                    let _ = client.connect(&fixed);
                    devices = client.list_devices().unwrap_or_default();
                }
            }
        }
    }

    let device = if let Some(addr) = connect_addr {
        devices
            .iter()
            .find(|d| d.serial == addr && d.is_online())
            .or_else(|| devices.iter().find(|d| d.is_online()))?
    } else {
        devices.iter().find(|d| d.is_online())?
    };

    if let Some(ip) = extract_ip(&device.serial) {
        save_last_ip(ip);
    } else if let Some(ip) = client.device_wifi_ip(&device.serial) {
        save_last_ip(&ip);
    }

    // Wake the phone automatically if it is asleep so Shunt never opens on a black frame.
    let _ = client.wake_if_asleep(&device.serial);

    let size = client.screen_size(&device.serial).unwrap_or((1080, 2460));
    // Auto-deploy shunt-server.jar regardless of current working directory.
    if let Some(jar_path) = find_server_jar() {
        if let Some(jar_str) = jar_path.to_str() {
            let _ = client.push_server(&device.serial, jar_str);
        }
    }
    println!(
        "Conectado a {} ({}) — {}x{}",
        device.display_name(),
        device.serial,
        size.0,
        size.1
    );
    Some((client, device.serial.clone(), size))
}

struct LiveTelemetry {
    fps: AtomicU32,
    kbps: AtomicU32,
    decode_us: AtomicU32,
    battery: AtomicU32, // 0..=100, 255 = unknown
}

impl LiveTelemetry {
    fn new() -> Self {
        Self {
            fps: AtomicU32::new(0),
            kbps: AtomicU32::new(0),
            decode_us: AtomicU32::new(0),
            battery: AtomicU32::new(255),
        }
    }

    fn format_summary(&self) -> String {
        let fps = self.fps.load(Ordering::Relaxed);
        let kbps = self.kbps.load(Ordering::Relaxed);
        let decode_us = self.decode_us.load(Ordering::Relaxed);
        let bat = self.battery.load(Ordering::Relaxed);
        let mbps = kbps as f32 / 1000.0;
        let ms = decode_us as f32 / 1000.0;
        if bat <= 100 {
            format!("{fps} fps · {mbps:.1} Mbps · {ms:.1} ms · {bat}%")
        } else {
            format!("{fps} fps · {mbps:.1} Mbps · {ms:.1} ms")
        }
    }
}

fn spawn_stream_worker(
    client: AdbClient,
    serial: String,
    phone_size: (u32, u32),
    latest_frame: Arc<Mutex<Option<Nv12Frame>>>,
    landscape_flag: Arc<AtomicBool>,
    running: Arc<AtomicBool>,
    disconnected: Arc<AtomicBool>,
    active_child: Arc<Mutex<Option<std::process::Child>>>,
    telemetry: Arc<LiveTelemetry>,
    use_hevc: Arc<AtomicBool>,
    restart_stream: Arc<AtomicBool>,
) {
    // Spawn lightweight orientation watcher so rotating the phone auto-adapts Shunt.
    let watcher_client = client.clone();
    let watcher_serial = serial.clone();
    let watcher_landscape = Arc::clone(&landscape_flag);
    let watcher_running = Arc::clone(&running);
    let watcher_restart = Arc::clone(&restart_stream);
    let watcher_child = Arc::clone(&active_child);

    thread::spawn(move || {
        let mut last = watcher_landscape.load(Ordering::Relaxed);
        let mut pending_streak: u8 = 0;
        while watcher_running.load(Ordering::Relaxed) {
            thread::sleep(Duration::from_millis(750));
            if let Ok(is_land) = watcher_client.is_landscape(&watcher_serial) {
                if is_land != last {
                    pending_streak = pending_streak.saturating_add(1);
                    // Debounce 2 consecutive readings so tilting/flicking doesn't thrash the stream.
                    if pending_streak >= 2 {
                        last = is_land;
                        pending_streak = 0;
                        watcher_landscape.store(is_land, Ordering::Relaxed);
                        watcher_restart.store(true, Ordering::Relaxed);
                        // Unblock stdout.read() immediately even when the phone screen is static!
                        kill_active_child(&watcher_child);
                    }
                } else {
                    pending_streak = 0;
                }
            }
        }
    });

    thread::spawn(move || {
        let mut decoder = match MfH264Decoder::new() {
            Ok(d) => d,
            Err(err) => {
                eprintln!("No se pudo iniciar Media Foundation H.264 decoder: {err}");
                return;
            }
        };

        let mut buf = vec![0u8; 256 * 1024];
        let mut splitter = AnnexBSplitter::new();
        let mut pending_au: Vec<u8> = Vec::with_capacity(256 * 1024);
        let mut decoded_count: u64 = 0;
        let mut empty_exits: u32 = 0;
        let mut win_start = Instant::now();
        let mut win_bytes: u64 = 0;
        let mut win_frames: u32 = 0;
        let mut win_decode_us: u64 = 0;

        while running.load(Ordering::Relaxed) {
            let is_land = landscape_flag.load(Ordering::Relaxed);
            restart_stream.store(false, Ordering::Relaxed);
            let mut got_bytes = false;

            let (base_w, base_h) = if is_land {
                (phone_size.1, phone_size.0)
            } else {
                phone_size
            };
            // Stream at native Full HD+ resolution (1080p short side) for razor-sharp text & video.
            let max_short = 1080.0_f32;
            let short_side = base_w.min(base_h).max(1) as f32;
            let scale = (max_short / short_side).min(1.0);
            let stream_w = (((base_w as f32 * scale) as u32) / 2 * 2).max(360);
            let stream_h = (((base_h as f32 * scale) as u32) / 2 * 2).max(360);

            let want_hevc = use_hevc.load(Ordering::Relaxed);
            let target_codec = if want_hevc { VideoCodec::H265 } else { VideoCodec::H264 };
            if decoder.codec() != target_codec {
                match MfH264Decoder::new_with_codec(target_codec) {
                    Ok(new_dec) => {
                        println!(
                            "Decodificador {} activo (D3D11VA aware: {}).",
                            target_codec.display_name(),
                            new_dec.is_d3d11_aware()
                        );
                        decoder = new_dec;
                    }
                    Err(err) => {
                        eprintln!(
                            "{} no disponible en este PC ({err}); volviendo a H.264.",
                            target_codec.display_name()
                        );
                        use_hevc.store(false, Ordering::Relaxed);
                    }
                }
            }
            let effective_codec = if use_hevc.load(Ordering::Relaxed) { "hevc" } else { "h264" };

            println!(
                "Stream {} ({}) iniciado: {stream_w}x{stream_h} @ {} Mbps",
                effective_codec.to_uppercase(),
                if is_land { "Horizontal" } else { "Vertical" },
                STREAM_BITRATE / 1_000_000
            );

            splitter.clear();
            pending_au.clear();
            let mut awaiting_idr = true;

            let mut child = match client.spawn_video_stream(
                &serial,
                stream_w,
                stream_h,
                STREAM_BITRATE,
                effective_codec,
            ) {
                    Ok(c) => c,
                    Err(err) => {
                        eprintln!("Error iniciando screenrecord: {err}");
                        thread::sleep(Duration::from_secs(1));
                        continue;
                    }
                };

            let stdout_opt = child.stdout.take();
            if let Ok(mut slot) = active_child.lock() {
                *slot = Some(child);
            }

            if let Some(mut stdout) = stdout_opt {
                while running.load(Ordering::Relaxed) && !restart_stream.load(Ordering::Relaxed) {
                    match stdout.read(&mut buf) {
                        Ok(0) => break,
                        Ok(n) => {
                            got_bytes = true;
                            win_bytes += n as u64;
                            for nal in splitter.push(&buf[..n]) {
                                let ntype = nal_unit_type(&nal).unwrap_or(0);
                                pending_au.extend_from_slice(&nal);

                                if ntype == 7 || ntype == 8 || ntype == 6 {
                                    continue;
                                }

                                // Gate decoding on a fresh IDR keyframe after every start/rotation
                                // so Media Foundation never decodes against stale/corrupt references.
                                if awaiting_idr {
                                    if ntype != 5 {
                                        pending_au.clear();
                                        continue;
                                    }
                                    awaiting_idr = false;
                                }

                                let dec_t0 = Instant::now();
                                if let Ok(frames) = decoder.decode_chunk(&pending_au) {
                                    let dec_us = dec_t0.elapsed().as_micros() as u64;
                                    if let Some(last) = frames.into_iter().last() {
                                        if decoded_count == 0 {
                                            println!(
                                                "Primer frame nítido: {}x{} (stride {})",
                                                last.width, last.height, last.stride
                                            );
                                        }
                                        decoded_count += 1;
                                        win_frames = win_frames.saturating_add(1);
                                        win_decode_us += dec_us;
                                        if let Ok(mut slot) = latest_frame.lock() {
                                            *slot = Some(last);
                                        }
                                    }
                                }
                                pending_au.clear();
                            }

                            let elapsed = win_start.elapsed().as_secs_f32();
                            if elapsed >= 1.0 {
                                let fps = (win_frames as f32 / elapsed).round() as u32;
                                let kbps = ((win_bytes as f32 * 8.0) / elapsed / 1000.0).round() as u32;
                                let avg_us = if win_frames > 0 {
                                    (win_decode_us / win_frames as u64) as u32
                                } else {
                                    0
                                };
                                telemetry.fps.store(fps, Ordering::Relaxed);
                                telemetry.kbps.store(kbps, Ordering::Relaxed);
                                telemetry.decode_us.store(avg_us, Ordering::Relaxed);
                                win_start = Instant::now();
                                win_bytes = 0;
                                win_frames = 0;
                                win_decode_us = 0;
                            }
                        }
                        Err(_) => break,
                    }
                }
            }

            kill_active_child(&active_child);
            decoder.flush();

            if !running.load(Ordering::Relaxed) {
                break;
            }
            if restart_stream.load(Ordering::Relaxed) {
                empty_exits = 0;
                continue;
            }
            if got_bytes {
                empty_exits = 0;
            } else {
                empty_exits += 1;
                if empty_exits >= 3 {
                    disconnected.store(true, Ordering::Relaxed);
                    break;
                }
                thread::sleep(Duration::from_millis(400));
            }
        }
    });
}

fn spawn_input_worker(
    client: AdbClient,
    serial: String,
    phone_size: (u32, u32),
) -> Sender<DeviceAction> {
    let (tx, rx) = mpsc::channel::<DeviceAction>();
    thread::spawn(move || {
        while let Ok(action) = rx.recv() {
            match action {
                DeviceAction::Tap(x, y) => {
                    let _ = client.input_tap(&serial, x, y);
                }
                DeviceAction::Swipe(x1, y1, x2, y2, dur) => {
                    let _ = client.input_swipe(&serial, x1, y1, x2, y2, dur);
                }
                DeviceAction::Key(code) => {
                    let _ = client.input_keyevent(&serial, code);
                }
                DeviceAction::Text(text) => {
                    let _ = client.input_text(&serial, &text);
                }
                DeviceAction::Notifications => {
                    let _ = client.expand_notifications(&serial);
                }
                DeviceAction::QuickSettings => {
                    let _ = client.expand_quick_settings(&serial);
                }
                DeviceAction::SetScreenPower(on) => {
                    if let Err(err) = client.set_screen_power(&serial, on) {
                        eprintln!("No se pudo cambiar energía de pantalla física: {err}");
                    }
                }
                DeviceAction::PinWifi5555 => {
                    if let Some(ip) = client.device_wifi_ip(&serial) {
                        save_last_ip(&ip);
                        match client.enable_tcpip_5555(&serial) {
                            Ok(_) => {
                                println!("Puerto Wi-Fi fijado en {ip}:5555 (hasta reiniciar el teléfono).");
                                let _ = client.connect(&format!("{ip}:5555"));
                            }
                            Err(err) => eprintln!("No se pudo fijar puerto 5555: {err}"),
                        }
                    } else {
                        eprintln!("No se pudo obtener la IP Wi-Fi del teléfono.");
                    }
                }
                DeviceAction::CloseCurrentApp => {
                    // Macro: open Recents, wait briefly, swipe current card up, then return Home.
                    let _ = client.input_keyevent(&serial, 187);
                    thread::sleep(Duration::from_millis(320));
                    let cx = phone_size.0 / 2;
                    let y_start = (phone_size.1 as f32 * 0.62) as u32;
                    let y_end = (phone_size.1 as f32 * 0.12) as u32;
                    let _ = client.input_swipe(&serial, cx, y_start, cx, y_end, 160);
                    thread::sleep(Duration::from_millis(180));
                    let _ = client.input_keyevent(&serial, 3);
                }
                DeviceAction::LaunchPackage(pkg) => {
                    let _ = client.launch_package(&serial, pkg);
                }
                DeviceAction::LaunchAction(act) => {
                    let _ = client.launch_intent_action(&serial, act);
                }
                DeviceAction::DropFile(path) => {
                    if path.to_ascii_lowercase().ends_with(".apk") {
                        let _ = client.install_apk(&serial, &path);
                    } else {
                        let _ = client.push_file_to_downloads(&serial, &path);
                    }
                }
                DeviceAction::Screenshot => {
                    if let Ok(png) = client.screenshot_png(&serial) {
                        if let Some(profile) = std::env::var_os("USERPROFILE") {
                            let dir = std::path::PathBuf::from(profile).join("Pictures").join("Shunt");
                            let _ = std::fs::create_dir_all(&dir);
                            let secs = std::time::SystemTime::now()
                                .duration_since(std::time::UNIX_EPOCH)
                                .map(|d| d.as_secs())
                                .unwrap_or(0);
                            let out_path = dir.join(format!("shunt-{secs}.png"));
                            if std::fs::write(&out_path, png).is_ok() {
                                println!("Captura guardada en {}", out_path.display());
                            }
                        }
                    }
                }
            }
        }
    });
    tx
}

fn ctrl_pressed() -> bool {
    unsafe { (GetKeyState(VK_CONTROL.0 as i32) as u16 & 0x8000) != 0 }
}

fn shift_pressed() -> bool {
    unsafe { (GetKeyState(VK_SHIFT.0 as i32) as u16 & 0x8000) != 0 }
}

fn alt_pressed() -> bool {
    unsafe { (GetKeyState(VK_MENU.0 as i32) as u16 & 0x8000) != 0 }
}

fn read_windows_clipboard_text(hwnd: HWND) -> Option<String> {
    const CF_UNICODETEXT: u32 = 13;
    unsafe {
        if OpenClipboard(Some(hwnd)).is_err() {
            return None;
        }
        let result = (|| {
            let handle = GetClipboardData(CF_UNICODETEXT).ok()?;
            let hglobal = windows::Win32::Foundation::HGLOBAL(handle.0);
            let max_bytes = GlobalSize(hglobal);
            let max_u16 = max_bytes / std::mem::size_of::<u16>();
            if max_u16 == 0 {
                return None;
            }
            let ptr = GlobalLock(hglobal) as *const u16;
            if ptr.is_null() {
                return None;
            }
            let mut len = 0usize;
            while len < max_u16 && *ptr.add(len) != 0 {
                len += 1;
            }
            let slice = std::slice::from_raw_parts(ptr, len);
            let text = String::from_utf16_lossy(slice);
            let _ = GlobalUnlock(hglobal);
            Some(text)
        })();
        let _ = CloseClipboard();
        result
    }
}

/// Resizes and centers the window to the exact aspect ratio of `video_size` inside `rcWork`
/// (above the Windows taskbar) so zero black bars appear and nothing is clipped.
fn auto_fit_window(hwnd: HWND, state: &AppState, height_fraction: f32) {
    if state.ui.fullscreen {
        return;
    }
    let (vw, vh) = (state.video_size.0.max(1) as f32, state.video_size.1.max(1) as f32);
    unsafe {
        let monitor = MonitorFromWindow(hwnd, MONITOR_DEFAULTTONEAREST);
        let mut info = MONITORINFO {
            cbSize: size_of::<MONITORINFO>() as u32,
            ..Default::default()
        };
        if !GetMonitorInfoW(monitor, &mut info).as_bool() {
            return;
        }
        let work = info.rcWork;
        let work_w = (work.right - work.left) as f32;
        let work_h = (work.bottom - work.top) as f32;

        let target_h = (work_h * height_fraction).min(work_h - 16.0);
        let aspect = vw / vh;
        let mut win_h = target_h;
        let mut win_w = win_h * aspect;
        if win_w > work_w * 0.94 {
            win_w = work_w * 0.94;
            win_h = win_w / aspect;
        }

        let w = win_w.round() as i32;
        let h = win_h.round() as i32;
        let x = work.left + ((work.right - work.left) - w) / 2;
        let y = work.top + ((work.bottom - work.top) - h) / 2;

        let _ = SetWindowPos(
            hwnd,
            None,
            x,
            y,
            w,
            h,
            SWP_NOZORDER | SWP_NOOWNERZORDER | SWP_FRAMECHANGED,
        );
    }
}

/// Rotates the window in place around its center (`(w, h) -> (h, w)`), keeping the exact same
/// physical scale so switching between Portrait and Landscape never balloons across the screen.
fn rotate_window_in_place(hwnd: HWND, state: &AppState, landscape: bool) {
    if state.ui.fullscreen {
        return;
    }
    unsafe {
        let mut rect = RECT::default();
        if GetWindowRect(hwnd, &mut rect).is_err() {
            return;
        }
        let cur_w = (rect.right - rect.left).max(200);
        let cur_h = (rect.bottom - rect.top).max(200);
        let cx = rect.left + cur_w / 2;
        let cy = rect.top + cur_h / 2;

        let short_edge = cur_w.min(cur_h) as f32;
        let long_edge = cur_w.max(cur_h) as f32;
        // Match the EXACT aspect ratio of `state.video_size` so zero black bars appear
        // in either Portrait or Landscape, while keeping the same physical phone scale.
        let (vw, vh) = (state.video_size.0.max(1) as f32, state.video_size.1.max(1) as f32);
        let aspect = if landscape {
            (vw.max(vh)) / (vw.min(vh))
        } else {
            (vw.min(vh)) / (vw.max(vh))
        };
        let (mut new_w, mut new_h) = if landscape {
            (long_edge as i32, (long_edge / aspect).round() as i32)
        } else {
            ((long_edge * aspect).round() as i32, long_edge as i32)
        };
        let _ = short_edge;

        let monitor = MonitorFromWindow(hwnd, MONITOR_DEFAULTTONEAREST);
        let mut info = MONITORINFO {
            cbSize: size_of::<MONITORINFO>() as u32,
            ..Default::default()
        };
        if GetMonitorInfoW(monitor, &mut info).as_bool() {
            let work = info.rcWork;
            let max_w = (work.right - work.left) - 16;
            let max_h = (work.bottom - work.top) - 16;
            if new_w > max_w || new_h > max_h {
                let s = (max_w as f32 / new_w as f32).min(max_h as f32 / new_h as f32);
                new_w = (new_w as f32 * s).round() as i32;
                new_h = (new_h as f32 * s).round() as i32;
            }
            let x = (cx - new_w / 2).clamp(work.left + 8, (work.right - new_w - 8).max(work.left));
            let y = (cy - new_h / 2).clamp(work.top + 8, (work.bottom - new_h - 8).max(work.top));
            let _ = SetWindowPos(
                hwnd,
                None,
                x,
                y,
                new_w,
                new_h,
                SWP_NOZORDER | SWP_NOOWNERZORDER | SWP_FRAMECHANGED,
            );
        }
    }
}

fn execute_panel_action(hwnd: HWND, state: &mut AppState, action: usize) {
    match action {
        ACTION_AUTO_FIT => auto_fit_window(hwnd, state, 0.92),
        ACTION_SCALE_COMPACT => auto_fit_window(hwnd, state, 0.78),
        ACTION_SCALE_LARGE => auto_fit_window(hwnd, state, 0.96),
        ACTION_TOGGLE_FILL => {
            state.ui.aspect_mode = match state.ui.aspect_mode {
                AspectMode::Fit => AspectMode::Fill,
                AspectMode::Fill => AspectMode::Fit,
                AspectMode::PixelPerfect => AspectMode::Fit,
            };
            unsafe {
                let _ = windows::Win32::Graphics::Gdi::InvalidateRect(Some(hwnd), None, false);
            }
        }
        ACTION_FULLSCREEN => toggle_fullscreen(hwnd, state),
        ACTION_TOGGLE_TOPMOST => toggle_always_on_top(hwnd, state),
        ACTION_SCREENSHOT => {
            if let Some(tx) = &state.input_tx {
                let _ = tx.send(DeviceAction::Screenshot);
            }
        }
        ACTION_HOME => {
            if let Some(tx) = &state.input_tx {
                let _ = tx.send(DeviceAction::Key(3));
            }
        }
        ACTION_BACK => {
            if let Some(tx) = &state.input_tx {
                let _ = tx.send(DeviceAction::Key(4));
            }
        }
        ACTION_RECENTS => {
            if let Some(tx) = &state.input_tx {
                let _ = tx.send(DeviceAction::Key(187));
            }
        }
        ACTION_CLOSE_APP => {
            if let Some(tx) = &state.input_tx {
                let _ = tx.send(DeviceAction::CloseCurrentApp);
            }
        }
        ACTION_NOTIFICATIONS => {
            if let Some(tx) = &state.input_tx {
                let _ = tx.send(DeviceAction::Notifications);
            }
        }
        ACTION_QUICK_SETTINGS => {
            if let Some(tx) = &state.input_tx {
                let _ = tx.send(DeviceAction::QuickSettings);
            }
        }
        ACTION_POWER => {
            if let Some(tx) = &state.input_tx {
                let _ = tx.send(DeviceAction::Key(26)); // KEYCODE_POWER
            }
        }
        ACTION_SCREEN_OFF_TOGGLE => {
            state.physical_screen_on = !state.physical_screen_on;
            if !state.control.send_screen_power(state.physical_screen_on) {
                if let Some(tx) = &state.input_tx {
                    let _ = tx.send(DeviceAction::SetScreenPower(state.physical_screen_on));
                }
            }
            println!(
                "Pantalla física del teléfono: {}",
                if state.physical_screen_on { "ENCENDIDA" } else { "APAGADA (ahorro OLED/batería)" }
            );
        }
        ACTION_VOL_UP => {
            if let Some(tx) = &state.input_tx {
                let _ = tx.send(DeviceAction::Key(24)); // KEYCODE_VOLUME_UP
            }
        }
        ACTION_VOL_DOWN => {
            if let Some(tx) = &state.input_tx {
                let _ = tx.send(DeviceAction::Key(25)); // KEYCODE_VOLUME_DOWN
            }
        }
        ACTION_TOGGLE_KEYBOARD => {
            state.keyboard_enabled = !state.keyboard_enabled;
            if let Some(panel) = &mut state.panel {
                panel.set_keyboard_enabled(state.keyboard_enabled);
            }
            println!(
                "Teclado PC → Móvil: {}",
                if state.keyboard_enabled { "ACTIVADO" } else { "DESACTIVADO" }
            );
        }
        ACTION_TOGGLE_CODEC => {
            let next = !state.use_hevc.load(Ordering::Relaxed);
            state.use_hevc.store(next, Ordering::Relaxed);
            if let Some(panel) = &mut state.panel {
                panel.set_hevc_enabled(next);
            }
            state.restart_video.store(true, Ordering::Relaxed);
            kill_active_child(&state.active_video_child);
        }
        ACTION_PASTE_CLIPBOARD => {
            if let (Some(text), Some(tx)) = (read_windows_clipboard_text(hwnd), state.input_tx.as_ref()) {
                let _ = tx.send(DeviceAction::Text(text));
            }
        }
        ACTION_APP_WHATSAPP => {
            if let Some(tx) = &state.input_tx {
                let _ = tx.send(DeviceAction::LaunchPackage("com.whatsapp"));
            }
        }
        ACTION_APP_INSTAGRAM => {
            if let Some(tx) = &state.input_tx {
                let _ = tx.send(DeviceAction::LaunchPackage("com.instagram.android"));
            }
        }
        ACTION_APP_YOUTUBE => {
            if let Some(tx) = &state.input_tx {
                let _ = tx.send(DeviceAction::LaunchPackage("com.google.android.youtube"));
            }
        }
        ACTION_APP_SETTINGS => {
            if let Some(tx) = &state.input_tx {
                let _ = tx.send(DeviceAction::LaunchAction("android.settings.SETTINGS"));
            }
        }
        ACTION_PIN_WIFI_5555 => {
            if let Some(tx) = &state.input_tx {
                let _ = tx.send(DeviceAction::PinWifi5555);
            }
        }
        ACTION_HUB_YOUTUBE => {
            let _ = launch_streaming_service(StreamingService::YouTube);
        }
        ACTION_HUB_NETFLIX => {
            let _ = launch_streaming_service(StreamingService::Netflix);
        }
        ACTION_HUB_PRIME => {
            let _ = launch_streaming_service(StreamingService::PrimeVideo);
        }
        ACTION_HUB_DISNEY => {
            let _ = launch_streaming_service(StreamingService::DisneyPlus);
        }
        _ => {}
    }
}

fn run_window(
    config: ShuntConfig,
    connect_addr: Option<String>,
    headless_check: bool,
) -> windows::core::Result<SessionEnd> {
    let latest_frame = Arc::new(Mutex::new(None));
    let running = Arc::new(AtomicBool::new(true));
    let disconnected = Arc::new(AtomicBool::new(false));
    let landscape_flag = Arc::new(AtomicBool::new(false));
    let audio_muted = Arc::new(AtomicBool::new(false));
    let use_hevc = Arc::new(AtomicBool::new(false));
    let restart_video = Arc::new(AtomicBool::new(false));
    let active_video_child = Arc::new(Mutex::new(None));
    let active_audio_child = Arc::new(Mutex::new(None));
    let active_control_child = Arc::new(Mutex::new(None));
    let telemetry = Arc::new(LiveTelemetry::new());
    let mut control_client = control::ControlClient::disconnected();
    let mut session_client: Option<(AdbClient, String)> = None;

    let (input_tx, phone_size) = if !headless_check {
        let target = resolve_target_device(connect_addr.as_deref()).or_else(|| {
            let client = AdbClient::locate().ok()?;
            let serial = connect::run_connect_dialog(client.clone())?;
            resolve_target_device(Some(&serial))
        });

        if let Some((client, serial, size)) = target {
            session_client = Some((client.clone(), serial.clone()));
            let initial_land = client.is_landscape(&serial).unwrap_or(false);
            landscape_flag.store(initial_land, Ordering::Relaxed);
            control_client = control::ControlClient::start(
                client.clone(),
                serial.clone(),
                Arc::clone(&active_control_child),
            );
            let tx = spawn_input_worker(client.clone(), serial.clone(), size);
            if config.audio_enabled {
                audio::spawn_audio_worker(
                    client.clone(),
                    serial.clone(),
                    Arc::clone(&running),
                    Arc::clone(&audio_muted),
                    Arc::clone(&active_audio_child),
                );
            }
            let bat_client = client.clone();
            let bat_serial = serial.clone();
            let bat_running = Arc::clone(&running);
            let bat_telemetry = Arc::clone(&telemetry);
            thread::spawn(move || {
                while bat_running.load(Ordering::Relaxed) {
                    if let Ok(level) = bat_client.battery_level(&bat_serial) {
                        bat_telemetry.battery.store(level as u32, Ordering::Relaxed);
                    }
                    for _ in 0..30 {
                        if !bat_running.load(Ordering::Relaxed) {
                            return;
                        }
                        thread::sleep(Duration::from_secs(1));
                    }
                }
            });
            spawn_stream_worker(
                client,
                serial,
                size,
                Arc::clone(&latest_frame),
                Arc::clone(&landscape_flag),
                Arc::clone(&running),
                Arc::clone(&disconnected),
                Arc::clone(&active_video_child),
                Arc::clone(&telemetry),
                Arc::clone(&use_hevc),
                Arc::clone(&restart_video),
            );
            (Some(tx), size)
        } else {
            return Ok(SessionEnd::UserQuit);
        }
    } else {
        (None, (1080, 2460))
    };

    unsafe {
        let hinstance = GetModuleHandleW(None)?;
        let class_name = w!("ShuntMainWindowClass");

        let app_icon = LoadIconW(Some(hinstance.into()), PCWSTR(1 as *const u16)).unwrap_or_default();
        let wnd_class = WNDCLASSW {
            hInstance: hinstance.into(),
            lpszClassName: class_name,
            lpfnWndProc: Some(wnd_proc),
            hCursor: LoadCursorW(None, IDC_ARROW)?,
            hIcon: app_icon,
            ..Default::default()
        };
        RegisterClassW(&wnd_class);

        let mut ui = UiState::default();
        ui.aspect_mode = config.aspect_mode;

        let mut state = Box::new(AppState {
            renderer: None,
            panel: None,
            ui,
            saved_placement: WINDOWPLACEMENT {
                length: size_of::<WINDOWPLACEMENT>() as u32,
                ..Default::default()
            },
            latest_frame,
            input_tx,
            control: control_client,
            live_touch_active: false,
            phone_size,
            video_size: phone_size,
            drag_start: None,
            drag_start_time: None,
            keyboard_enabled: true,
            physical_screen_on: true,
            always_on_top: false,
            cursor: TouchCursorState::default(),
            tracking_mouse: false,
            cursor_dirty: false,
            audio_muted,
            use_hevc,
            restart_video,
            active_video_child: Arc::clone(&active_video_child),
            closing_for_disconnect: false,
            running: Arc::clone(&running),
        });

        let style: WINDOW_STYLE =
            WS_POPUP | WS_THICKFRAME | WS_MINIMIZEBOX | WS_MAXIMIZEBOX | WS_SYSMENU;

        let hwnd = CreateWindowExW(
            WINDOW_EX_STYLE(0),
            class_name,
            w!("Shunt"),
            style,
            100,
            40,
            420,
            840,
            None,
            None,
            Some(hinstance.into()),
            Some((&mut *state as *mut AppState).cast::<c_void>()),
        )?;

        apply_dwm_linear_style(hwnd, false);
        DragAcceptFiles(hwnd, true);
        // Auto-fit cleanly above the taskbar with exact phone aspect ratio (zero black bars).
        auto_fit_window(hwnd, &state, 0.92);

        let mut client = RECT::default();
        GetClientRect(hwnd, &mut client)?;
        let renderer = D3d11Renderer::new(
            hwnd,
            (client.right - client.left).max(1) as u32,
            (client.bottom - client.top).max(1) as u32,
        )?;
        renderer.render_clear(tokens::BG_CANVAS, true)?;
        if let Ok(_dxgi_mgr) = create_dxgi_device_manager(renderer.device()) {
            println!("D3D11VA DXGI device manager inicializado.");
        }
        state.renderer = Some(renderer);
        state.panel = OptionsPanel::create(hwnd).ok();

        if headless_check {
            let (w, h) = state.renderer.as_ref().map_or((0, 0), D3d11Renderer::size);
            println!("D3D11/DXGI NV12 shader + Panel OK ({w}x{h}).");
            running.store(false, Ordering::Relaxed);
            let _ = windows::Win32::UI::WindowsAndMessaging::DestroyWindow(hwnd);
            return Ok(SessionEnd::UserQuit);
        }

        let _ = ShowWindow(hwnd, SW_SHOW);

        let mut msg = MSG::default();
        let mut last_landscape = landscape_flag.load(Ordering::Relaxed);
        let mut needs_redraw = true;
        let mut last_telemetry_push = Instant::now();
        loop {
            if last_telemetry_push.elapsed() >= Duration::from_secs(1) {
                last_telemetry_push = Instant::now();
                if let Some(panel) = state.panel.as_mut() {
                    panel.set_telemetry(telemetry.format_summary());
                }
            }
            if disconnected.load(Ordering::Relaxed) {
                state.closing_for_disconnect = true;
                running.store(false, Ordering::Relaxed);
                kill_active_child(&active_video_child);
                kill_active_child(&active_audio_child);
                kill_active_child(&active_control_child);
                if let Some((c, s)) = &session_client {
                    c.remove_control_forward(s, control::CONTROL_LOCAL_PORT);
                    if !state.physical_screen_on {
                        let _ = c.set_screen_power(s, true);
                    }
                }
                let _ = windows::Win32::UI::WindowsAndMessaging::DestroyWindow(hwnd);
                return Ok(SessionEnd::Disconnected);
            }

            while PeekMessageW(&mut msg, None, 0, 0, PM_REMOVE).as_bool() {
                if msg.message == windows::Win32::UI::WindowsAndMessaging::WM_QUIT {
                    running.store(false, Ordering::Relaxed);
                    kill_active_child(&active_video_child);
                    kill_active_child(&active_audio_child);
                    kill_active_child(&active_control_child);
                    if let Some((c, s)) = &session_client {
                        c.remove_control_forward(s, control::CONTROL_LOCAL_PORT);
                        if !state.physical_screen_on {
                            let _ = c.set_screen_power(s, true);
                        }
                    }
                    return Ok(SessionEnd::UserQuit);
                }
                if msg.message == WM_SIZE || msg.message == WM_PAINT {
                    needs_redraw = true;
                }
                let _ = TranslateMessage(&msg);
                DispatchMessageW(&msg);
            }

            // Detect phone rotation and swap window W×H in place (never ballooning the window).
            let current_land = landscape_flag.load(Ordering::Relaxed);
            if current_land != last_landscape {
                last_landscape = current_land;
                let base_w = state.phone_size.0.min(state.phone_size.1);
                let base_h = state.phone_size.0.max(state.phone_size.1);
                state.video_size = if current_land {
                    (base_h, base_w)
                } else {
                    (base_w, base_h)
                };
                rotate_window_in_place(hwnd, &state, current_land);
                needs_redraw = true;
            }

            let pending = state.latest_frame.lock().ok().and_then(|mut slot| slot.take());
            if let Some(frame) = pending {
                let prev_land = state.video_size.0 > state.video_size.1;
                let new_land = frame.width > frame.height;
                let aspect_changed = state.video_size != (frame.width, frame.height);
                state.video_size = (frame.width, frame.height);
                if aspect_changed {
                    rotate_window_in_place(hwnd, &state, new_land);
                }
                let _ = prev_land;
                let mut device_lost = false;
                if let Some(renderer) = &mut state.renderer {
                    if let Err(err) =
                        renderer.upload_nv12(frame.width, frame.height, frame.stride, &frame.data)
                    {
                        if is_device_lost(&err) {
                            device_lost = true;
                        }
                    }
                }
                if device_lost {
                    eprintln!("GPU reset detectado (upload_nv12). Recreando renderer D3D11...");
                    let mut rc = RECT::default();
                    let _ = GetClientRect(hwnd, &mut rc);
                    state.renderer = D3d11Renderer::new(
                        hwnd,
                        (rc.right - rc.left).max(1) as u32,
                        (rc.bottom - rc.top).max(1) as u32,
                    )
                    .ok();
                }
                needs_redraw = true;
            }

            if state.cursor_dirty {
                state.cursor_dirty = false;
                needs_redraw = true;
            }

            if needs_redraw {
                if let Some(renderer) = &state.renderer {
                    let bg = if state.ui.fullscreen {
                        tokens::BG_VOID
                    } else {
                        tokens::BG_CANVAS
                    };
                    let active_size = if state.video_size.0 > state.video_size.1 {
                        (
                            state.phone_size.0.max(state.phone_size.1),
                            state.phone_size.0.min(state.phone_size.1),
                        )
                    } else {
                        (
                            state.phone_size.0.min(state.phone_size.1),
                            state.phone_size.0.max(state.phone_size.1),
                        )
                    };
                    let mut device_lost = false;
                    if let Err(err) = renderer.render_frame(
                        bg,
                        state.ui.aspect_mode,
                        state.cursor,
                        active_size,
                        true,
                    ) {
                        if is_device_lost(&err) {
                            device_lost = true;
                        }
                    }
                    if device_lost {
                        eprintln!("GPU reset detectado (Present). Recreando renderer D3D11...");
                        let mut rc = RECT::default();
                        let _ = GetClientRect(hwnd, &mut rc);
                        state.renderer = D3d11Renderer::new(
                            hwnd,
                            (rc.right - rc.left).max(1) as u32,
                            (rc.bottom - rc.top).max(1) as u32,
                        )
                        .ok();
                    }
                }
                needs_redraw = false;
            } else {
                // Sleep briefly when idle to minimize CPU/GPU usage while staying ultra-responsive.
                thread::sleep(Duration::from_millis(1));
            }
        }
    }
}

fn map_client_to_phone(state: &AppState, lparam: LPARAM) -> Option<(u32, u32)> {
    let renderer = state.renderer.as_ref()?;
    let (win_w, win_h) = renderer.size();
    let vp = compute_viewport(
        win_w as f32,
        win_h as f32,
        state.video_size.0 as f32,
        state.video_size.1 as f32,
        state.ui.aspect_mode,
    );
    let x = (lparam.0 & 0xFFFF) as i16 as f32;
    let y = ((lparam.0 >> 16) & 0xFFFF) as i16 as f32;
    let (nx, ny) = normalize_pointer(x, y, vp.x, vp.y, vp.width, vp.height)?;
    let (target_w, target_h) = if state.video_size.0 > state.video_size.1 {
        (state.phone_size.0.max(state.phone_size.1), state.phone_size.0.min(state.phone_size.1))
    } else {
        (state.phone_size.0.min(state.phone_size.1), state.phone_size.0.max(state.phone_size.1))
    };
    let px = (nx * target_w as f32).round() as u32;
    let py = (ny * target_h as f32).round() as u32;
    Some((
        px.min(target_w.saturating_sub(1)),
        py.min(target_h.saturating_sub(1)),
    ))
}

fn apply_dwm_linear_style(hwnd: HWND, fullscreen: bool) {
    unsafe {
        let dark_mode: i32 = 1;
        let _ = DwmSetWindowAttribute(
            hwnd,
            DWMWA_USE_IMMERSIVE_DARK_MODE,
            (&dark_mode as *const i32).cast::<c_void>(),
            size_of::<i32>() as u32,
        );

        let corners: DWM_WINDOW_CORNER_PREFERENCE = if fullscreen {
            DWMWCP_DONOTROUND
        } else {
            DWMWCP_ROUND
        };
        let _ = DwmSetWindowAttribute(
            hwnd,
            DWMWA_WINDOW_CORNER_PREFERENCE,
            (&corners as *const DWM_WINDOW_CORNER_PREFERENCE).cast::<c_void>(),
            size_of::<DWM_WINDOW_CORNER_PREFERENCE>() as u32,
        );

        let border = COLORREF(0x0024_211E);
        let _ = DwmSetWindowAttribute(
            hwnd,
            DWMWA_BORDER_COLOR,
            (&border as *const COLORREF).cast::<c_void>(),
            size_of::<COLORREF>() as u32,
        );
    }
}

fn toggle_always_on_top(hwnd: HWND, state: &mut AppState) {
    state.always_on_top = !state.always_on_top;
    let insert_after = if state.always_on_top {
        HWND_TOPMOST
    } else {
        HWND_NOTOPMOST
    };
    unsafe {
        let _ = SetWindowPos(
            hwnd,
            Some(insert_after),
            0,
            0,
            0,
            0,
            SWP_NOMOVE | SWP_NOSIZE | SWP_NOOWNERZORDER,
        );
    }
}

fn toggle_fullscreen(hwnd: HWND, state: &mut AppState) {
    unsafe {
        if !state.ui.fullscreen {
            let _ = GetWindowPlacement(hwnd, &mut state.saved_placement);
            let monitor = MonitorFromWindow(hwnd, MONITOR_DEFAULTTONEAREST);
            let mut info = MONITORINFO {
                cbSize: size_of::<MONITORINFO>() as u32,
                ..Default::default()
            };
            if GetMonitorInfoW(monitor, &mut info).as_bool() {
                let r = info.rcMonitor;
                let _ = SetWindowPos(
                    hwnd,
                    None,
                    r.left,
                    r.top,
                    r.right - r.left,
                    r.bottom - r.top,
                    SWP_NOZORDER | SWP_NOOWNERZORDER | SWP_FRAMECHANGED,
                );
            }
            state.ui.fullscreen = true;
            apply_dwm_linear_style(hwnd, true);
        } else {
            let _ = SetWindowPlacement(hwnd, &state.saved_placement);
            let _ = SetWindowPos(
                hwnd,
                None,
                0,
                0,
                0,
                0,
                SWP_NOMOVE | SWP_NOSIZE | SWP_NOZORDER | SWP_NOOWNERZORDER | SWP_FRAMECHANGED,
            );
            state.ui.fullscreen = false;
            apply_dwm_linear_style(hwnd, false);
        }
    }
}

unsafe fn get_state(hwnd: HWND) -> Option<&'static mut AppState> {
    let ptr = unsafe { GetWindowLongPtrW(hwnd, GWLP_USERDATA_INDEX) } as *mut AppState;
    if ptr.is_null() {
        None
    } else {
        Some(unsafe { &mut *ptr })
    }
}

fn hit_test_frameless(hwnd: HWND, lparam: LPARAM, fullscreen: bool) -> LRESULT {
    if fullscreen {
        return LRESULT(HTCLIENT as isize);
    }

    let x = (lparam.0 & 0xFFFF) as i16 as i32;
    let y = ((lparam.0 >> 16) & 0xFFFF) as i16 as i32;

    let mut pt = POINT { x, y };
    let mut rect = RECT::default();
    unsafe {
        let _ = GetWindowRect(hwnd, &mut rect);
        let _ = ScreenToClient(hwnd, &mut pt);
    }

    let width = rect.right - rect.left;
    let height = rect.bottom - rect.top;

    let left = pt.x < RESIZE_BORDER_PX;
    let right = pt.x >= width - RESIZE_BORDER_PX;
    let top = pt.y < RESIZE_BORDER_PX;
    let bottom = pt.y >= height - RESIZE_BORDER_PX;

    if pt.y < CORNER_BORDER_PX && pt.x < CORNER_BORDER_PX {
        return LRESULT(HTTOPLEFT as isize);
    }
    if pt.y < CORNER_BORDER_PX && pt.x >= width - CORNER_BORDER_PX {
        return LRESULT(HTTOPRIGHT as isize);
    }
    if pt.y >= height - CORNER_BORDER_PX && pt.x < CORNER_BORDER_PX {
        return LRESULT(HTBOTTOMLEFT as isize);
    }
    if pt.y >= height - CORNER_BORDER_PX && pt.x >= width - CORNER_BORDER_PX {
        return LRESULT(HTBOTTOMRIGHT as isize);
    }
    if top {
        return LRESULT(HTTOP as isize);
    }
    if bottom {
        return LRESULT(HTBOTTOM as isize);
    }
    if left {
        return LRESULT(HTLEFT as isize);
    }
    if right {
        return LRESULT(HTRIGHT as isize);
    }
    if pt.y >= 0 && pt.y < TOP_DRAG_ZONE_PX {
        return LRESULT(HTCAPTION as isize);
    }

    LRESULT(HTCLIENT as isize)
}

unsafe extern "system" fn wnd_proc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    match msg {
        WM_NCCREATE => {
            let createstruct = lparam.0
                as *const windows::Win32::UI::WindowsAndMessaging::CREATESTRUCTW;
            if let Some(cs) = unsafe { createstruct.as_ref() } {
                unsafe {
                    SetWindowLongPtrW(hwnd, GWLP_USERDATA_INDEX, cs.lpCreateParams as isize);
                }
            }
            unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) }
        }
        WM_NCCALCSIZE => {
            if wparam.0 != 0 {
                let _ = lparam.0 as *mut NCCALCSIZE_PARAMS;
                return LRESULT(0);
            }
            LRESULT(0)
        }
        WM_NCHITTEST => {
            let fullscreen = unsafe { get_state(hwnd) }.is_some_and(|s| s.ui.fullscreen);
            hit_test_frameless(hwnd, lparam, fullscreen)
        }
        WM_ERASEBKGND => LRESULT(1),
        WM_PAINT => unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) },
        WM_SIZE => {
            let width = (lparam.0 & 0xFFFF) as u32;
            let height = ((lparam.0 >> 16) & 0xFFFF) as u32;
            if width > 0 && height > 0 {
                if let Some(state) = unsafe { get_state(hwnd) } {
                    if let Some(renderer) = &mut state.renderer {
                        let _ = renderer.resize(width, height);
                    }
                }
            }
            LRESULT(0)
        }
        WM_DROPFILES => {
            let hdrop = HDROP(wparam.0 as *mut c_void);
            let count = unsafe { DragQueryFileW(hdrop, u32::MAX, None) };
            if let Some(state) = unsafe { get_state(hwnd) } {
                if let Some(tx) = &state.input_tx {
                    for idx in 0..count {
                        let needed = unsafe { DragQueryFileW(hdrop, idx, None) };
                        if needed == 0 {
                            continue;
                        }
                        let mut buf = vec![0u16; needed as usize + 1];
                        let written = unsafe { DragQueryFileW(hdrop, idx, Some(&mut buf)) };
                        if written > 0 {
                            let path = String::from_utf16_lossy(&buf[..written as usize]);
                            let _ = tx.send(DeviceAction::DropFile(path));
                        }
                    }
                }
            }
            unsafe { DragFinish(hdrop) };
            LRESULT(0)
        }
        WM_SHUNT_PANEL_ACTION => {
            if let Some(state) = unsafe { get_state(hwnd) } {
                if wparam.0 == 0 {
                    if let Some(panel) = &mut state.panel {
                        panel.toggle();
                    }
                } else {
                    execute_panel_action(hwnd, state, wparam.0);
                }
            }
            LRESULT(0)
        }
        WM_SETCURSOR => {
            let hit = (lparam.0 & 0xFFFF) as u16 as i32;
            if hit == HTCLIENT as i32 {
                if let Some(state) = unsafe { get_state(hwnd) } {
                    if state.cursor.enabled {
                        // Hide Windows arrow over the phone canvas; GPU draws the DevTools circle.
                        unsafe {
                            let _ = SetCursor(None);
                        }
                        return LRESULT(1);
                    }
                }
            }
            unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) }
        }
        WM_MOUSEMOVE => {
            if let Some(state) = unsafe { get_state(hwnd) } {
                if !state.tracking_mouse {
                    let mut tme = TRACKMOUSEEVENT {
                        cbSize: size_of::<TRACKMOUSEEVENT>() as u32,
                        dwFlags: TME_LEAVE,
                        hwndTrack: hwnd,
                        dwHoverTime: 0,
                    };
                    let _ = unsafe { TrackMouseEvent(&mut tme) };
                    state.tracking_mouse = true;
                }
                state.cursor.visible = true;
                state.cursor.client_x = (lparam.0 & 0xFFFF) as i16 as f32;
                state.cursor.client_y = ((lparam.0 >> 16) & 0xFFFF) as i16 as f32;
                state.cursor_dirty = true;
                // True 1:1 continuous dragging over persistent TCP socket.
                if state.live_touch_active {
                    if let Some((px, py)) = map_client_to_phone(state, lparam) {
                        if !state.control.send_touch(control::ACTION_MOVE, px as f32, py as f32, 1.0) {
                            state.live_touch_active = false;
                        }
                    }
                }
            }
            LRESULT(0)
        }
        WM_MOUSELEAVE_MSG => {
            if let Some(state) = unsafe { get_state(hwnd) } {
                state.tracking_mouse = false;
                state.cursor.visible = false;
                state.cursor.pressed = false;
                if state.live_touch_active {
                    state.live_touch_active = false;
                    let _ = state.control.send_touch(control::ACTION_UP, 0.0, 0.0, 0.0);
                }
                state.cursor_dirty = true;
            }
            LRESULT(0)
        }
        WM_LBUTTONDOWN => {
            if let Some(state) = unsafe { get_state(hwnd) } {
                if let Some(panel) = &mut state.panel {
                    panel.hide();
                }
                state.cursor.visible = true;
                state.cursor.client_x = (lparam.0 & 0xFFFF) as i16 as f32;
                state.cursor.client_y = ((lparam.0 >> 16) & 0xFFFF) as i16 as f32;
                let mapped = map_client_to_phone(state, lparam);
                state.cursor.pressed = mapped.is_some();
                state.cursor_dirty = true;
                if let Some((px, py)) = mapped {
                    if state.control.send_touch(control::ACTION_DOWN, px as f32, py as f32, 1.0) {
                        state.live_touch_active = true;
                    } else {
                        state.drag_start = Some((px, py));
                        state.drag_start_time = Some(Instant::now());
                    }
                }
            }
            LRESULT(0)
        }
        WM_LBUTTONUP => {
            if let Some(state) = unsafe { get_state(hwnd) } {
                state.cursor.pressed = false;
                state.cursor_dirty = true;
                if state.live_touch_active {
                    state.live_touch_active = false;
                    if let Some((px, py)) = map_client_to_phone(state, lparam) {
                        let _ = state.control.send_touch(control::ACTION_UP, px as f32, py as f32, 0.0);
                    } else {
                        let _ = state.control.send_touch(control::ACTION_UP, 0.0, 0.0, 0.0);
                    }
                    return LRESULT(0);
                }
                let elapsed_ms = state
                    .drag_start_time
                    .take()
                    .map(|t| t.elapsed().as_millis() as u32)
                    .unwrap_or(180);
                if let (Some((x1, y1)), Some((x2, y2)), Some(tx)) = (
                    state.drag_start.take(),
                    map_client_to_phone(state, lparam),
                    state.input_tx.as_ref(),
                ) {
                    let dx = x1.abs_diff(x2);
                    let dy = y1.abs_diff(y2);
                    if dx < 18 && dy < 18 {
                        let _ = tx.send(DeviceAction::Tap(x2, y2));
                    } else {
                        let dur = elapsed_ms.clamp(60, 650);
                        let _ = tx.send(DeviceAction::Swipe(x1, y1, x2, y2, dur));
                    }
                }
            }
            LRESULT(0)
        }
        WM_RBUTTONDOWN => {
            if let Some(state) = unsafe { get_state(hwnd) } {
                if !state.control.send_key(4) {
                    if let Some(tx) = &state.input_tx {
                        let _ = tx.send(DeviceAction::Key(4));
                    }
                }
            }
            LRESULT(0)
        }
        WM_MOUSEWHEEL => {
            if let Some(state) = unsafe { get_state(hwnd) } {
                if let Some(tx) = &state.input_tx {
                    let delta = ((wparam.0 >> 16) as i16) as i32;
                    let (aw, ah) = if state.video_size.0 > state.video_size.1 {
                        (
                            state.phone_size.0.max(state.phone_size.1),
                            state.phone_size.0.min(state.phone_size.1),
                        )
                    } else {
                        (
                            state.phone_size.0.min(state.phone_size.1),
                            state.phone_size.0.max(state.phone_size.1),
                        )
                    };
                    let cx = aw / 2;
                    let cy = ah / 2;
                    let vscroll = (delta as f32 / 120.0).clamp(-4.0, 4.0);
                    if !state.control.send_scroll(cx as f32, cy as f32, 0.0, vscroll) {
                        let dist = (ah / 5).max(120);
                        if delta > 0 {
                            let _ = tx.send(DeviceAction::Swipe(cx, cy - dist / 2, cx, cy + dist / 2, 160));
                        } else if delta < 0 {
                            let _ = tx.send(DeviceAction::Swipe(cx, cy + dist / 2, cx, cy - dist / 2, 160));
                        }
                    }
                }
            }
            LRESULT(0)
        }
        WM_CHAR => {
            if let Some(state) = unsafe { get_state(hwnd) } {
                if state.keyboard_enabled && !ctrl_pressed() && !alt_pressed() {
                    if let Some(tx) = &state.input_tx {
                        let ch_code = wparam.0 as u32;
                        if let Some(ch) = char::from_u32(ch_code) {
                            if !ch.is_control() {
                                let text = ch.to_string();
                                if !state.control.send_text(&text) {
                                    let _ = tx.send(DeviceAction::Text(text));
                                }
                            }
                        }
                    }
                    return LRESULT(0);
                }
            }
            unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) }
        }
        WM_SYSKEYDOWN => {
            if alt_pressed() && wparam.0 == VK_LEFT.0 as usize {
                if let Some(state) = unsafe { get_state(hwnd) } {
                    execute_panel_action(hwnd, state, ACTION_BACK);
                }
                return LRESULT(0);
            }
            unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) }
        }
        WM_KEYDOWN => {
            if ctrl_pressed() {
                if let Some(state) = unsafe { get_state(hwnd) } {
                    match wparam.0 as u8 {
                        b'K' => {
                            if let Some(panel) = &mut state.panel {
                                panel.toggle();
                            }
                            return LRESULT(0);
                        }
                        b'A' => {
                            auto_fit_window(hwnd, state, 0.92);
                            return LRESULT(0);
                        }
                        b'M' => {
                            execute_panel_action(hwnd, state, ACTION_TOGGLE_FILL);
                            return LRESULT(0);
                        }
                        b'O' => {
                            execute_panel_action(hwnd, state, ACTION_TOGGLE_TOPMOST);
                            return LRESULT(0);
                        }
                        b'H' => {
                            execute_panel_action(hwnd, state, ACTION_HOME);
                            return LRESULT(0);
                        }
                        b'R' => {
                            execute_panel_action(hwnd, state, ACTION_RECENTS);
                            return LRESULT(0);
                        }
                        b'X' if shift_pressed() => {
                            execute_panel_action(hwnd, state, ACTION_CLOSE_APP);
                            return LRESULT(0);
                        }
                        b'N' => {
                            execute_panel_action(hwnd, state, ACTION_NOTIFICATIONS);
                            return LRESULT(0);
                        }
                        b'Q' => {
                            execute_panel_action(hwnd, state, ACTION_QUICK_SETTINGS);
                            return LRESULT(0);
                        }
                        b'P' => {
                            execute_panel_action(hwnd, state, ACTION_POWER);
                            return LRESULT(0);
                        }
                        b'S' if shift_pressed() => {
                            execute_panel_action(hwnd, state, ACTION_SCREENSHOT);
                            return LRESULT(0);
                        }
                        b'S' => {
                            execute_panel_action(hwnd, state, ACTION_SCREEN_OFF_TOGGLE);
                            return LRESULT(0);
                        }
                        b'U' => {
                            let next = !state.audio_muted.load(Ordering::Relaxed);
                            state.audio_muted.store(next, Ordering::Relaxed);
                            println!("Audio en laptop: {}", if next { "SILENCIADO" } else { "ACTIVO" });
                            return LRESULT(0);
                        }
                        b'T' => {
                            execute_panel_action(hwnd, state, ACTION_TOGGLE_KEYBOARD);
                            return LRESULT(0);
                        }
                        b'V' => {
                            execute_panel_action(hwnd, state, ACTION_PASTE_CLIPBOARD);
                            return LRESULT(0);
                        }
                        b'1' => {
                            execute_panel_action(hwnd, state, ACTION_HUB_YOUTUBE);
                            return LRESULT(0);
                        }
                        b'2' => {
                            execute_panel_action(hwnd, state, ACTION_HUB_NETFLIX);
                            return LRESULT(0);
                        }
                        b'3' => {
                            execute_panel_action(hwnd, state, ACTION_HUB_PRIME);
                            return LRESULT(0);
                        }
                        b'4' => {
                            execute_panel_action(hwnd, state, ACTION_HUB_DISNEY);
                            return LRESULT(0);
                        }
                        _ => {}
                    }
                }
            }
            // Navigation & editing keys forwarded to Android when keyboard mode is active.
            if let Some(state) = unsafe { get_state(hwnd) } {
                if state.keyboard_enabled && !ctrl_pressed() && !alt_pressed() {
                    if let Some(tx) = &state.input_tx {
                        let keycode = match wparam.0 as u16 {
                            k if k == VK_BACK.0 => Some(67),     // KEYCODE_DEL
                            k if k == VK_RETURN.0 => Some(66),   // KEYCODE_ENTER
                            k if k == VK_TAB.0 => Some(61),      // KEYCODE_TAB
                            k if k == VK_DELETE.0 => Some(112),  // KEYCODE_FORWARD_DEL
                            k if k == VK_UP.0 => Some(19),       // KEYCODE_DPAD_UP
                            k if k == VK_DOWN.0 => Some(20),     // KEYCODE_DPAD_DOWN
                            k if k == VK_LEFT.0 => Some(21),     // KEYCODE_DPAD_LEFT
                            k if k == VK_RIGHT.0 => Some(22),    // KEYCODE_DPAD_RIGHT
                            _ => None,
                        };
                        if let Some(code) = keycode {
                            let _ = tx.send(DeviceAction::Key(code));
                            return LRESULT(0);
                        }
                    }
                }
            }
            if wparam.0 == VK_F11.0 as usize {
                if let Some(state) = unsafe { get_state(hwnd) } {
                    toggle_fullscreen(hwnd, state);
                }
                return LRESULT(0);
            }
            if wparam.0 == VK_ESCAPE.0 as usize {
                if let Some(state) = unsafe { get_state(hwnd) } {
                    if let Some(panel) = &mut state.panel {
                        if panel.is_visible() {
                            panel.hide();
                            return LRESULT(0);
                        }
                    }
                    if state.ui.fullscreen {
                        toggle_fullscreen(hwnd, state);
                        return LRESULT(0);
                    }
                }
                unsafe { PostQuitMessage(0) };
                return LRESULT(0);
            }
            unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) }
        }
        WM_DESTROY => {
            let mut should_quit = true;
            if let Some(state) = unsafe { get_state(hwnd) } {
                should_quit = !state.closing_for_disconnect;
                if !state.physical_screen_on && !state.closing_for_disconnect {
                    if let Some(tx) = &state.input_tx {
                        let _ = tx.send(DeviceAction::SetScreenPower(true));
                    }
                }
                state.running.store(false, Ordering::Relaxed);
            }
            if should_quit {
                unsafe { PostQuitMessage(0) };
            }
            LRESULT(0)
        }
        _ => unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) },
    }
}
