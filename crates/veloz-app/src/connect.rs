//! Pre-launch Linear-style visual connection window for Veloz (Fase A + Fase B):
//! - Auto-detects already-paired Android devices via `adb mdns services` / `adb devices -l`
//! - `QR` tab: real scannable `WIFI:T:ADB;S:...;P:...;;` QR code with automatic mDNS pairing
//! - `Código` tab: simple `IP:Puerto` + 6-digit pairing code inputs (no PowerShell needed!)
//! - Bottom quick-launch strip for the Unified Streaming Hub (`YouTube`, `Netflix`, `Prime`).

use std::ffi::c_void;
use std::mem::size_of;
use std::net::SocketAddr;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use qrcode::{Color, QrCode};
use veloz_adb::{AdbClient, QrPairingPayload, extract_ip, load_last_ip, save_last_ip};
use veloz_ui::StreamingService;
use veloz_ui::launcher::launch_streaming_service;
use windows::Win32::Foundation::{COLORREF, HWND, LPARAM, LRESULT, POINT, RECT, WPARAM};
use windows::Win32::Graphics::Dwm::{
    DWM_WINDOW_CORNER_PREFERENCE, DWMWCP_ROUND, DWMWA_BORDER_COLOR, DWMWA_USE_IMMERSIVE_DARK_MODE,
    DWMWA_WINDOW_CORNER_PREFERENCE, DwmSetWindowAttribute,
};
use windows::Win32::Graphics::Gdi::{
    BeginPaint, BitBlt, CreateCompatibleBitmap, CreateCompatibleDC, CreateFontW, CreatePen,
    CreateSolidBrush, DT_CENTER, DT_LEFT, DT_SINGLELINE, DT_VCENTER, DeleteDC, DeleteObject,
    DrawTextW, EndPaint, FillRect, FONT_CHARSET, FONT_CLIP_PRECISION, FONT_OUTPUT_PRECISION,
    FONT_QUALITY, HDC, HFONT, InvalidateRect, LineTo, MoveToEx, PAINTSTRUCT, PS_SOLID, RoundRect,
    SRCCOPY, ScreenToClient, SelectObject, SetBkMode, SetTextColor, TRANSPARENT,
};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, DispatchMessageW, GetClientRect, GetWindowLongPtrW,
    GetWindowTextW, HMENU, HTBOTTOM, HTCAPTION, HTCLIENT, IDC_ARROW, IsDialogMessageW, LoadCursorW,
    MSG, PM_REMOVE, PeekMessageW, RegisterClassW, SW_HIDE, SW_SHOW, SetWindowLongPtrW, ShowWindow,
    TranslateMessage, WINDOW_EX_STYLE, WINDOW_LONG_PTR_INDEX, WM_CLOSE, WM_CTLCOLOREDIT,
    WM_DESTROY, WM_ERASEBKGND, WM_KEYDOWN, WM_LBUTTONDOWN, WM_MOUSEMOVE, WM_NCHITTEST, WM_PAINT,
    WM_SETFONT, WNDCLASSW, WS_BORDER, WS_CHILD, WS_POPUP, WS_TABSTOP,
};
use windows::core::w;

const WIN_W: i32 = 440;
const WIN_H: i32 = 468;
const HEADER_H: i32 = 44;
const GWLP_USERDATA: WINDOW_LONG_PTR_INDEX = WINDOW_LONG_PTR_INDEX(-21);

// Linear Obsidian & Graphite palette (COLORREF = 0x00BBGGRR)
const BG_SHELL: COLORREF = COLORREF(0x0010_0C0B);
const BG_HEADER: COLORREF = COLORREF(0x0014_100E);
const BG_TAB_BAR: COLORREF = COLORREF(0x0017_1311);
const BG_TAB_ACTIVE: COLORREF = COLORREF(0x0026_211E);
const BG_CARD: COLORREF = COLORREF(0x001B_1715);
const BG_CARD_HOVER: COLORREF = COLORREF(0x0027_221F);
const BG_WHITE: COLORREF = COLORREF(0x00FF_FFFF);
const BG_BLACK: COLORREF = COLORREF(0x0000_0000);
const BORDER_OUTER: COLORREF = COLORREF(0x0033_2E2A);
const BORDER_HAIRLINE: COLORREF = COLORREF(0x0025_201D);
const BORDER_CARD: COLORREF = COLORREF(0x002D_2824);
const BORDER_HOVER: COLORREF = COLORREF(0x0049_413B);
const ACCENT_INDIGO: COLORREF = COLORREF(0x00D2_6A5E); // #5E6AD2
const STATUS_OK: COLORREF = COLORREF(0x005E_C522);
const TEXT_PRIMARY: COLORREF = COLORREF(0x00F8_F5F4);
const TEXT_SECONDARY: COLORREF = COLORREF(0x00B0_A19B);
const TEXT_MUTED: COLORREF = COLORREF(0x007F_736C);
const TEXT_ACCENT: COLORREF = COLORREF(0x00F2_968A);

const ID_EDIT_ADDR: usize = 201;
const ID_EDIT_CODE: usize = 202;

#[derive(Clone, Copy, PartialEq, Eq)]
enum ConnectTab {
    Qr,
    Code,
}

const fn rc(x: i32, y: i32, w: i32, h: i32) -> RECT {
    RECT {
        left: x,
        top: y,
        right: x + w,
        bottom: y + h,
    }
}

const CLOSE_RECT: RECT = rc(WIN_W - 36, 10, 24, 24);
const TAB_QR_RECT: RECT = rc(20, 58, 196, 28);
const TAB_CODE_RECT: RECT = rc(224, 58, 196, 28);
const PAIR_BTN_RECT: RECT = rc(20, 282, 400, 38);

const HUB_YT_RECT: RECT = rc(20, 412, 128, 34);
const HUB_NF_RECT: RECT = rc(156, 412, 128, 34);
const HUB_PR_RECT: RECT = rc(292, 412, 128, 34);

struct ConnectState {
    client: AdbClient,
    active_tab: ConnectTab,
    qr_matrix: Vec<bool>,
    qr_size: usize,
    payload: QrPairingPayload,
    status: Arc<Mutex<String>>,
    pairing_busy: Arc<AtomicBool>,
    hover_id: u32,
    edit_addr: HWND,
    edit_code: HWND,
    closed: bool,
    font_title: HFONT,
    font_body: HFONT,
    font_small: HFONT,
}

impl ConnectState {
    unsafe fn from_hwnd(hwnd: HWND) -> Option<&'static mut ConnectState> {
        let ptr = unsafe { GetWindowLongPtrW(hwnd, GWLP_USERDATA) } as *mut ConnectState;
        if ptr.is_null() {
            None
        } else {
            Some(unsafe { &mut *ptr })
        }
    }
}

/// Shows the Linear visual connection window and returns the connected device serial, if any.
pub fn run_connect_dialog(client: AdbClient) -> Option<String> {
    let payload = generate_pairing_payload();
    let qr_string = payload.to_qr_string();
    let (qr_matrix, qr_size) = encode_qr_matrix(&qr_string);

    let status = Arc::new(Mutex::new(
        "Buscando tu teléfono en la red Wi-Fi...".to_string(),
    ));
    let connected_serial = Arc::new(Mutex::new(None::<String>));
    let pairing_busy = Arc::new(AtomicBool::new(false));
    let watcher_running = Arc::new(AtomicBool::new(true));

    // Background watcher: auto-connects existing devices & auto-pairs QR scans via mDNS.
    {
        let w_client = client.clone();
        let w_payload = payload.clone();
        let w_status = Arc::clone(&status);
        let w_connected = Arc::clone(&connected_serial);
        let w_running = Arc::clone(&watcher_running);
        let w_busy = Arc::clone(&pairing_busy);

        thread::spawn(move || {
            let _ = w_client.start_server();
            let mut paired = false;
            let mut ticks_after_pair: u32 = 0;
            let saved_ip = load_last_ip();

            while w_running.load(Ordering::Relaxed) {
                if let Ok(devices) = w_client.list_devices() {
                    if let Some(dev) = devices.into_iter().find(|d| d.is_online()) {
                        if let Some(ip) = extract_ip(&dev.serial) {
                            save_last_ip(ip);
                        }
                        if let Ok(mut st) = w_status.lock() {
                            *st = format!("Conectado: {}", dev.display_name());
                        }
                        if let Ok(mut slot) = w_connected.lock() {
                            *slot = Some(dev.serial);
                        }
                        return;
                    }
                }

                if !w_busy.load(Ordering::Relaxed) {
                    // Fast path: try fixed port :5555 on the remembered phone IP if mDNS is asleep.
                    if let Some(ip) = &saved_ip {
                        let fixed = format!("{ip}:5555");
                        let _ = w_client.connect(&fixed);
                    }

                    if let Ok(services) = w_client.mdns_services() {
                        // Auto-complete QR pairing when the phone scans our QR code.
                        if let Some(pair_svc) = services
                            .iter()
                            .find(|s| s.service_type == "_adb-tls-pairing._tcp")
                        {
                            if !paired {
                                if let Ok(mut st) = w_status.lock() {
                                    *st = format!("Vinculando {}...", pair_svc.addr);
                                }
                                match w_client.pair(&pair_svc.addr, &w_payload.password) {
                                    Ok(_) => {
                                        paired = true;
                                        ticks_after_pair = 0;
                                        if let Ok(mut st) = w_status.lock() {
                                            *st = "Vinculado. Conectando...".to_string();
                                        }
                                    }
                                    Err(err) => {
                                        if let Ok(mut st) = w_status.lock() {
                                            *st = format!("Error vinculando: {err}");
                                        }
                                    }
                                }
                            }
                        }

                        if let Some(conn_svc) = services
                            .iter()
                            .find(|s| s.service_type == "_adb-tls-connect._tcp")
                        {
                            if let Some(ip) = extract_ip(&conn_svc.addr) {
                                save_last_ip(ip);
                            }
                            if let Ok(mut st) = w_status.lock() {
                                *st = format!("Conectando a {}...", conn_svc.addr);
                            }
                            let _ = w_client.connect(&conn_svc.addr);
                        } else if paired {
                            ticks_after_pair += 1;
                            if ticks_after_pair == 4 {
                                if let Ok(mut st) = w_status.lock() {
                                    *st = "Vinculado. Esperando señal Wi-Fi del teléfono...".to_string();
                                }
                            } else if ticks_after_pair == 10 {
                                if let Ok(mut st) = w_status.lock() {
                                    *st = "Tip: Apaga/enciende Depuración inalámbrica o usa Código/IP".to_string();
                                }
                            }
                        }
                    }
                }

                thread::sleep(Duration::from_millis(1200));
            }
        });
    }

    let result = unsafe { run_dialog_window(client, payload, qr_matrix, qr_size, status, Arc::clone(&connected_serial), pairing_busy) };
    watcher_running.store(false, Ordering::Relaxed);
    result.ok().flatten()
}

#[allow(clippy::too_many_arguments)]
unsafe fn run_dialog_window(
    client: AdbClient,
    payload: QrPairingPayload,
    qr_matrix: Vec<bool>,
    qr_size: usize,
    status: Arc<Mutex<String>>,
    connected_serial: Arc<Mutex<Option<String>>>,
    pairing_busy: Arc<AtomicBool>,
) -> windows::core::Result<Option<String>> {
    unsafe {
        let hinstance = GetModuleHandleW(None)?;
        let class_name = w!("VelozConnectWindowV1");
        let wc = WNDCLASSW {
            hInstance: hinstance.into(),
            lpszClassName: class_name,
            lpfnWndProc: Some(connect_wnd_proc),
            hCursor: LoadCursorW(None, IDC_ARROW)?,
            ..Default::default()
        };
        RegisterClassW(&wc);

        let hwnd = CreateWindowExW(
            WINDOW_EX_STYLE(0),
            class_name,
            w!("Shunt — Conectar Teléfono"),
            WS_POPUP,
            260,
            140,
            WIN_W,
            WIN_H,
            None,
            None,
            Some(hinstance.into()),
            None,
        )?;

        let dark_mode: i32 = 1;
        let _ = DwmSetWindowAttribute(
            hwnd,
            DWMWA_USE_IMMERSIVE_DARK_MODE,
            (&dark_mode as *const i32).cast::<c_void>(),
            size_of::<i32>() as u32,
        );
        let corners: DWM_WINDOW_CORNER_PREFERENCE = DWMWCP_ROUND;
        let _ = DwmSetWindowAttribute(
            hwnd,
            DWMWA_WINDOW_CORNER_PREFERENCE,
            (&corners as *const DWM_WINDOW_CORNER_PREFERENCE).cast::<c_void>(),
            size_of::<DWM_WINDOW_CORNER_PREFERENCE>() as u32,
        );
        let _ = DwmSetWindowAttribute(
            hwnd,
            DWMWA_BORDER_COLOR,
            (&BORDER_OUTER as *const COLORREF).cast::<c_void>(),
            size_of::<COLORREF>() as u32,
        );

        let font_title = make_font(-13, 700);
        let font_body = make_font(-13, 500);
        let font_small = make_font(-11, 500);

        let edit_addr = CreateWindowExW(
            WINDOW_EX_STYLE(0),
            w!("EDIT"),
            w!("192.168.1."),
            WS_CHILD | WS_BORDER | WS_TABSTOP,
            20,
            154,
            400,
            32,
            Some(hwnd),
            Some(HMENU(ID_EDIT_ADDR as *mut c_void)),
            Some(hinstance.into()),
            None,
        )?;
        windows::Win32::UI::WindowsAndMessaging::SendMessageW(
            edit_addr,
            WM_SETFONT,
            Some(WPARAM(font_body.0 as usize)),
            Some(LPARAM(1)),
        );

        let edit_code = CreateWindowExW(
            WINDOW_EX_STYLE(0),
            w!("EDIT"),
            w!(""),
            WS_CHILD | WS_BORDER | WS_TABSTOP,
            20,
            228,
            400,
            32,
            Some(hwnd),
            Some(HMENU(ID_EDIT_CODE as *mut c_void)),
            Some(hinstance.into()),
            None,
        )?;
        windows::Win32::UI::WindowsAndMessaging::SendMessageW(
            edit_code,
            WM_SETFONT,
            Some(WPARAM(font_body.0 as usize)),
            Some(LPARAM(1)),
        );

        let state = Box::new(ConnectState {
            client,
            active_tab: ConnectTab::Qr,
            qr_matrix,
            qr_size,
            payload,
            status,
            pairing_busy,
            hover_id: 0,
            edit_addr,
            edit_code,
            closed: false,
            font_title,
            font_body,
            font_small,
        });
        let raw_ptr = Box::into_raw(state);
        SetWindowLongPtrW(hwnd, GWLP_USERDATA, raw_ptr as isize);

        let _ = ShowWindow(hwnd, SW_SHOW);
        let _ = InvalidateRect(Some(hwnd), None, false);

        let mut msg = MSG::default();
        let mut last_status = String::new();
        loop {
            while PeekMessageW(&mut msg, None, 0, 0, PM_REMOVE).as_bool() {
                if !IsDialogMessageW(hwnd, &msg).as_bool() {
                    let _ = TranslateMessage(&msg);
                    DispatchMessageW(&msg);
                }
            }

            if let Some(serial) = connected_serial.lock().ok().and_then(|mut s| s.take()) {
                let _ = windows::Win32::UI::WindowsAndMessaging::DestroyWindow(hwnd);
                let _ = Box::from_raw(raw_ptr);
                return Ok(Some(serial));
            }

            let st = (*raw_ptr).status.lock().map(|s| s.clone()).unwrap_or_default();
            if st != last_status {
                last_status = st;
                let _ = InvalidateRect(Some(hwnd), None, false);
            }

            if (*raw_ptr).closed {
                let _ = windows::Win32::UI::WindowsAndMessaging::DestroyWindow(hwnd);
                let _ = Box::from_raw(raw_ptr);
                return Ok(None);
            }

            thread::sleep(Duration::from_millis(25));
        }
    }
}

fn generate_pairing_payload() -> QrPairingPayload {
    let mut seed = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_nanos() as u64)
        .unwrap_or(0x9E37_79B9_7F4A_7C15);
    seed ^= (&seed as *const u64 as u64).rotate_left(17);
    seed ^= (std::process::id() as u64).rotate_left(31);
    // Mix with SplitMix64 for unpredictable ephemeral pairing code.
    let mut x = seed.wrapping_add(0x9E37_79B9_7F4A_7C15);
    x = (x ^ (x >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
    x = (x ^ (x >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
    x ^= x >> 31;
    let service = format!("veloz-{:06x}", x & 0xFF_FFFF);
    let password = format!("{:06}", (x >> 24) % 1_000_000);
    QrPairingPayload::new(service, password)
}

fn validate_pairing_input(addr: &str, code: &str) -> Result<SocketAddr, &'static str> {
    if addr.starts_with('-') || code.starts_with('-') {
        return Err("Entrada inválida.");
    }
    let parsed: SocketAddr = addr
        .parse()
        .map_err(|_| "Formato IP:Puerto inválido (ej. 192.168.1.100:39485).")?;
    if code.len() != 6 || !code.bytes().all(|b| b.is_ascii_digit()) {
        return Err("El código debe tener exactamente 6 dígitos.");
    }
    Ok(parsed)
}

fn encode_qr_matrix(data: &str) -> (Vec<bool>, usize) {
    match QrCode::new(data.as_bytes()) {
        Ok(code) => {
            let width = code.width();
            let colors = code
                .to_colors()
                .into_iter()
                .map(|c| c == Color::Dark)
                .collect();
            (colors, width)
        }
        Err(_) => (Vec::new(), 0),
    }
}

unsafe fn make_font(height: i32, weight: i32) -> HFONT {
    unsafe {
        CreateFontW(
            height,
            0,
            0,
            0,
            weight,
            0,
            0,
            0,
            FONT_CHARSET(0),
            FONT_OUTPUT_PRECISION(0),
            FONT_CLIP_PRECISION(0),
            FONT_QUALITY(5),
            0,
            w!("Segoe UI"),
        )
    }
}

fn pt_in_rect(r: RECT, x: i32, y: i32) -> bool {
    x >= r.left && x < r.right && y >= r.top && y < r.bottom
}

fn read_edit_text(hwnd: HWND) -> String {
    let mut buf = [0u16; 128];
    let len = unsafe { GetWindowTextW(hwnd, &mut buf) };
    if len <= 0 {
        return String::new();
    }
    String::from_utf16_lossy(&buf[..len as usize]).trim().to_string()
}

unsafe fn draw_rounded_box(hdc: HDC, r: RECT, fill: COLORREF, border: COLORREF, radius: i32) {
    unsafe {
        let brush = CreateSolidBrush(fill);
        let pen = CreatePen(PS_SOLID, 1, border);
        let ob = SelectObject(hdc, brush.into());
        let op = SelectObject(hdc, pen.into());
        let _ = RoundRect(hdc, r.left, r.top, r.right, r.bottom, radius, radius);
        SelectObject(hdc, ob);
        SelectObject(hdc, op);
        let _ = DeleteObject(brush.into());
        let _ = DeleteObject(pen.into());
    }
}

unsafe fn draw_text_str(hdc: HDC, text: &str, mut r: RECT, color: COLORREF, flags: u32) {
    let mut wide: Vec<u16> = text.encode_utf16().collect();
    unsafe {
        SetBkMode(hdc, TRANSPARENT);
        SetTextColor(hdc, color);
        DrawTextW(
            hdc,
            &mut wide,
            &mut r,
            windows::Win32::Graphics::Gdi::DRAW_TEXT_FORMAT(flags),
        );
    }
}

unsafe fn render_connect(hwnd: HWND, state: &ConnectState) {
    let mut ps = PAINTSTRUCT::default();
    unsafe {
        let screen_dc = BeginPaint(hwnd, &mut ps);
        let mut client = RECT::default();
        let _ = GetClientRect(hwnd, &mut client);

        let mem_dc = CreateCompatibleDC(Some(screen_dc));
        let bmp = CreateCompatibleBitmap(screen_dc, client.right, client.bottom);
        let old_bmp = SelectObject(mem_dc, bmp.into());
        let old_font = SelectObject(mem_dc, state.font_body.into());

        let bg = CreateSolidBrush(BG_SHELL);
        let _ = FillRect(mem_dc, &client, bg);
        let _ = DeleteObject(bg.into());

        // Header bar
        let hdr = rc(0, 0, WIN_W, HEADER_H);
        let hbrush = CreateSolidBrush(BG_HEADER);
        let _ = FillRect(mem_dc, &hdr, hbrush);
        let _ = DeleteObject(hbrush.into());
        let pen = CreatePen(PS_SOLID, 1, BORDER_HAIRLINE);
        let op = SelectObject(mem_dc, pen.into());
        let _ = MoveToEx(mem_dc, 0, HEADER_H, None);
        let _ = LineTo(mem_dc, WIN_W, HEADER_H);
        SelectObject(mem_dc, op);
        let _ = DeleteObject(pen.into());

        SelectObject(mem_dc, state.font_title.into());
        draw_text_str(mem_dc, "SHUNT", rc(18, 0, 62, HEADER_H), TEXT_PRIMARY, DT_LEFT.0 | DT_VCENTER.0 | DT_SINGLELINE.0);
        draw_rounded_box(mem_dc, rc(68, 19, 6, 6), ACCENT_INDIGO, ACCENT_INDIGO, 6);
        SelectObject(mem_dc, state.font_small.into());
        draw_text_str(mem_dc, "Conectar Android", rc(84, 0, 220, HEADER_H), TEXT_MUTED, DT_LEFT.0 | DT_VCENTER.0 | DT_SINGLELINE.0);
        draw_text_str(mem_dc, "×", CLOSE_RECT, if state.hover_id == 1 { TEXT_PRIMARY } else { TEXT_SECONDARY }, DT_CENTER.0 | DT_VCENTER.0 | DT_SINGLELINE.0);

        // Tabs
        draw_rounded_box(mem_dc, rc(18, 55, WIN_W - 36, 34), BG_TAB_BAR, BORDER_CARD, 10);
        let qr_active = state.active_tab == ConnectTab::Qr;
        if qr_active {
            draw_rounded_box(mem_dc, TAB_QR_RECT, BG_TAB_ACTIVE, BORDER_HOVER, 8);
            draw_rounded_box(mem_dc, rc(TAB_QR_RECT.left + 48, TAB_QR_RECT.bottom - 3, 100, 2), ACCENT_INDIGO, ACCENT_INDIGO, 2);
        } else {
            draw_rounded_box(mem_dc, TAB_CODE_RECT, BG_TAB_ACTIVE, BORDER_HOVER, 8);
            draw_rounded_box(mem_dc, rc(TAB_CODE_RECT.left + 48, TAB_CODE_RECT.bottom - 3, 100, 2), ACCENT_INDIGO, ACCENT_INDIGO, 2);
        }
        SelectObject(mem_dc, state.font_body.into());
        draw_text_str(mem_dc, "Escanear QR", TAB_QR_RECT, if qr_active { TEXT_PRIMARY } else { TEXT_SECONDARY }, DT_CENTER.0 | DT_VCENTER.0 | DT_SINGLELINE.0);
        draw_text_str(mem_dc, "Código / IP", TAB_CODE_RECT, if !qr_active { TEXT_PRIMARY } else { TEXT_SECONDARY }, DT_CENTER.0 | DT_VCENTER.0 | DT_SINGLELINE.0);

        if qr_active {
            // Crisp white QR card with generous quiet zone
            let card_r = rc(125, 110, 190, 190);
            draw_rounded_box(mem_dc, card_r, BG_WHITE, BG_WHITE, 12);

            if state.qr_size > 0 {
                let quiet = 12;
                let avail = 190 - quiet * 2;
                let cell = (avail / state.qr_size as i32).max(2);
                let total_px = cell * state.qr_size as i32;
                let ox = card_r.left + (190 - total_px) / 2;
                let oy = card_r.top + (190 - total_px) / 2;

                let black = CreateSolidBrush(BG_BLACK);
                for row in 0..state.qr_size {
                    for col in 0..state.qr_size {
                        if state.qr_matrix[row * state.qr_size + col] {
                            let mod_rc = RECT {
                                left: ox + col as i32 * cell,
                                top: oy + row as i32 * cell,
                                right: ox + (col as i32 + 1) * cell,
                                bottom: oy + (row as i32 + 1) * cell,
                            };
                            let _ = FillRect(mem_dc, &mod_rc, black);
                        }
                    }
                }
                let _ = DeleteObject(black.into());
            }

            SelectObject(mem_dc, state.font_small.into());
            draw_text_str(
                mem_dc,
                "Depuración inalámbrica → Vincular con código QR",
                rc(20, 314, WIN_W - 40, 20),
                TEXT_SECONDARY,
                DT_CENTER.0 | DT_VCENTER.0 | DT_SINGLELINE.0,
            );
            let hint = format!("Red: {}   ·   Clave: {}", state.payload.service_name, state.payload.password);
            draw_text_str(
                mem_dc,
                &hint,
                rc(20, 336, WIN_W - 40, 18),
                TEXT_MUTED,
                DT_CENTER.0 | DT_VCENTER.0 | DT_SINGLELINE.0,
            );
        } else {
            SelectObject(mem_dc, state.font_small.into());
            draw_text_str(mem_dc, "IP : Puerto de vinculación", rc(20, 130, 380, 20), TEXT_SECONDARY, DT_LEFT.0 | DT_VCENTER.0 | DT_SINGLELINE.0);
            draw_text_str(mem_dc, "Código de 6 dígitos", rc(20, 204, 380, 20), TEXT_SECONDARY, DT_LEFT.0 | DT_VCENTER.0 | DT_SINGLELINE.0);

            let btn_fill = if state.hover_id == 4 { BG_CARD_HOVER } else { BG_CARD };
            draw_rounded_box(mem_dc, PAIR_BTN_RECT, btn_fill, ACCENT_INDIGO, 10);
            SelectObject(mem_dc, state.font_body.into());
            draw_text_str(mem_dc, "Vincular y conectar", PAIR_BTN_RECT, TEXT_ACCENT, DT_CENTER.0 | DT_VCENTER.0 | DT_SINGLELINE.0);
        }

        // Live status indicator
        let st_text = state.status.lock().map(|s| s.clone()).unwrap_or_default();
        draw_rounded_box(mem_dc, rc(24, 369, 7, 7), if st_text.starts_with("Conectado") { STATUS_OK } else { ACCENT_INDIGO }, if st_text.starts_with("Conectado") { STATUS_OK } else { ACCENT_INDIGO }, 7);
        SelectObject(mem_dc, state.font_small.into());
        draw_text_str(mem_dc, &st_text, rc(38, 362, WIN_W - 58, 20), TEXT_MUTED, DT_LEFT.0 | DT_VCENTER.0 | DT_SINGLELINE.0);

        // Unified Streaming Hub strip
        let div_pen = CreatePen(PS_SOLID, 1, BORDER_HAIRLINE);
        let dp = SelectObject(mem_dc, div_pen.into());
        let _ = MoveToEx(mem_dc, 20, 396, None);
        let _ = LineTo(mem_dc, WIN_W - 20, 396);
        SelectObject(mem_dc, dp);
        let _ = DeleteObject(div_pen.into());

        for (id, r, label) in [
            (10u32, HUB_YT_RECT, "YouTube"),
            (11u32, HUB_NF_RECT, "Netflix HD/4K"),
            (12u32, HUB_PR_RECT, "Prime Video"),
        ] {
            let fill = if state.hover_id == id { BG_CARD_HOVER } else { BG_CARD };
            draw_rounded_box(mem_dc, r, fill, BORDER_CARD, 8);
            SelectObject(mem_dc, state.font_small.into());
            draw_text_str(mem_dc, label, r, TEXT_SECONDARY, DT_CENTER.0 | DT_VCENTER.0 | DT_SINGLELINE.0);
        }

        let _ = BitBlt(screen_dc, 0, 0, client.right, client.bottom, Some(mem_dc), 0, 0, SRCCOPY);
        SelectObject(mem_dc, old_font);
        SelectObject(mem_dc, old_bmp);
        let _ = DeleteObject(bmp.into());
        let _ = DeleteDC(mem_dc);
        let _ = EndPaint(hwnd, &ps);
    }
}

unsafe fn set_tab(hwnd: HWND, state: &mut ConnectState, tab: ConnectTab) {
    state.active_tab = tab;
    unsafe {
        let show = if tab == ConnectTab::Code { SW_SHOW } else { SW_HIDE };
        let _ = ShowWindow(state.edit_addr, show);
        let _ = ShowWindow(state.edit_code, show);
        let _ = InvalidateRect(Some(hwnd), None, false);
    }
}

unsafe extern "system" fn connect_wnd_proc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    match msg {
        WM_ERASEBKGND => LRESULT(1),
        WM_CTLCOLOREDIT => {
            let hdc = HDC(wparam.0 as *mut c_void);
            unsafe {
                SetTextColor(hdc, TEXT_PRIMARY);
                windows::Win32::Graphics::Gdi::SetBkColor(hdc, BG_CARD);
                let brush = CreateSolidBrush(BG_CARD);
                LRESULT(brush.0 as isize)
            }
        }
        WM_NCHITTEST => {
            let x = (lparam.0 & 0xFFFF) as i16 as i32;
            let y = ((lparam.0 >> 16) & 0xFFFF) as i16 as i32;
            let mut pt = POINT { x, y };
            unsafe {
                let _ = ScreenToClient(hwnd, &mut pt);
            }
            if pt.y >= 0 && pt.y < HEADER_H && !pt_in_rect(CLOSE_RECT, pt.x, pt.y) {
                return LRESULT(HTCAPTION as isize);
            }
            let _ = HTBOTTOM;
            LRESULT(HTCLIENT as isize)
        }
        WM_PAINT => {
            if let Some(state) = unsafe { ConnectState::from_hwnd(hwnd) } {
                unsafe { render_connect(hwnd, state) };
            }
            LRESULT(0)
        }
        WM_MOUSEMOVE => {
            if let Some(state) = unsafe { ConnectState::from_hwnd(hwnd) } {
                let x = (lparam.0 & 0xFFFF) as i16 as i32;
                let y = ((lparam.0 >> 16) & 0xFFFF) as i16 as i32;
                let hover = if pt_in_rect(CLOSE_RECT, x, y) {
                    1
                } else if pt_in_rect(PAIR_BTN_RECT, x, y) && state.active_tab == ConnectTab::Code {
                    4
                } else if pt_in_rect(HUB_YT_RECT, x, y) {
                    10
                } else if pt_in_rect(HUB_NF_RECT, x, y) {
                    11
                } else if pt_in_rect(HUB_PR_RECT, x, y) {
                    12
                } else {
                    0
                };
                if hover != state.hover_id {
                    state.hover_id = hover;
                    let _ = unsafe { InvalidateRect(Some(hwnd), None, false) };
                }
            }
            LRESULT(0)
        }
        WM_LBUTTONDOWN => {
            if let Some(state) = unsafe { ConnectState::from_hwnd(hwnd) } {
                let x = (lparam.0 & 0xFFFF) as i16 as i32;
                let y = ((lparam.0 >> 16) & 0xFFFF) as i16 as i32;

                if pt_in_rect(CLOSE_RECT, x, y) {
                    state.closed = true;
                    return LRESULT(0);
                }
                if pt_in_rect(TAB_QR_RECT, x, y) {
                    unsafe { set_tab(hwnd, state, ConnectTab::Qr) };
                    return LRESULT(0);
                }
                if pt_in_rect(TAB_CODE_RECT, x, y) {
                    unsafe { set_tab(hwnd, state, ConnectTab::Code) };
                    return LRESULT(0);
                }
                if state.active_tab == ConnectTab::Code && pt_in_rect(PAIR_BTN_RECT, x, y) {
                    if state.pairing_busy.load(Ordering::Relaxed) {
                        return LRESULT(0);
                    }
                    let addr = read_edit_text(state.edit_addr);
                    let code = read_edit_text(state.edit_code);
                    if let Err(msg) = validate_pairing_input(&addr, &code) {
                        if let Ok(mut st) = state.status.lock() {
                            *st = msg.to_string();
                        }
                        return LRESULT(0);
                    }
                    let client = state.client.clone();
                    let status = Arc::clone(&state.status);
                    let busy = Arc::clone(&state.pairing_busy);
                    busy.store(true, Ordering::Relaxed);
                    thread::spawn(move || {
                        if let Ok(mut st) = status.lock() {
                            *st = format!("Vinculando con {addr}...");
                        }
                        match client.pair(&addr, &code) {
                            Ok(_) => {
                                if let Ok(mut st) = status.lock() {
                                    *st = "Vinculado. Conectando por Wi-Fi...".to_string();
                                }
                                if let Ok(services) = client.mdns_services() {
                                    if let Some(c) = services
                                        .iter()
                                        .find(|s| s.service_type == "_adb-tls-connect._tcp")
                                    {
                                        let _ = client.connect(&c.addr);
                                    }
                                }
                            }
                            Err(err) => {
                                if let Ok(mut st) = status.lock() {
                                    *st = format!("Error: {err}");
                                }
                            }
                        }
                        busy.store(false, Ordering::Relaxed);
                    });
                    return LRESULT(0);
                }
                if pt_in_rect(HUB_YT_RECT, x, y) {
                    let _ = launch_streaming_service(StreamingService::YouTube);
                    return LRESULT(0);
                }
                if pt_in_rect(HUB_NF_RECT, x, y) {
                    let _ = launch_streaming_service(StreamingService::Netflix);
                    return LRESULT(0);
                }
                if pt_in_rect(HUB_PR_RECT, x, y) {
                    let _ = launch_streaming_service(StreamingService::PrimeVideo);
                    return LRESULT(0);
                }
            }
            LRESULT(0)
        }
        WM_KEYDOWN => {
            if wparam.0 == 0x1B {
                // VK_ESCAPE
                if let Some(state) = unsafe { ConnectState::from_hwnd(hwnd) } {
                    state.closed = true;
                }
                return LRESULT(0);
            }
            unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) }
        }
        WM_CLOSE => {
            if let Some(state) = unsafe { ConnectState::from_hwnd(hwnd) } {
                state.closed = true;
            }
            LRESULT(0)
        }
        WM_DESTROY => {
            if let Some(state) = unsafe { ConnectState::from_hwnd(hwnd) } {
                unsafe {
                    let _ = DeleteObject(state.font_title.into());
                    let _ = DeleteObject(state.font_body.into());
                    let _ = DeleteObject(state.font_small.into());
                }
            }
            LRESULT(0)
        }
        _ => unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) },
    }
}
