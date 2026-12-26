//! Draggable, compact, tabbed, double-buffered Linear-style Command Panel (`Ctrl+K`) for Shunt.

use std::ffi::c_void;
use std::mem::size_of;

use windows::Win32::Foundation::{COLORREF, HWND, LPARAM, LRESULT, POINT, RECT, SIZE, WPARAM};
use windows::Win32::Graphics::Dwm::{
    DWM_WINDOW_CORNER_PREFERENCE, DWMWCP_ROUND, DWMWA_BORDER_COLOR, DWMWA_USE_IMMERSIVE_DARK_MODE,
    DWMWA_WINDOW_CORNER_PREFERENCE, DwmSetWindowAttribute,
};
use windows::Win32::Graphics::Gdi::{
    BeginPaint, BitBlt, CreateCompatibleBitmap, CreateCompatibleDC, CreateFontW, CreatePen,
    CreateSolidBrush, DT_CENTER, DT_LEFT, DT_SINGLELINE, DT_VCENTER, DeleteDC, DeleteObject,
    DrawTextW, EndPaint, FillRect, FONT_CHARSET, FONT_CLIP_PRECISION, FONT_OUTPUT_PRECISION,
    FONT_QUALITY, GetTextExtentPoint32W, HDC, HFONT, InvalidateRect, MoveToEx, LineTo,
    PAINTSTRUCT, PS_SOLID, RoundRect, SRCCOPY, ScreenToClient, SelectObject, SetBkMode,
    SetTextColor, TRANSPARENT,
};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::Input::KeyboardAndMouse::{
    GetKeyState, SetFocus, TME_LEAVE, TRACKMOUSEEVENT, TrackMouseEvent, VK_CONTROL, VK_ESCAPE,
};
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, GetClientRect, GetWindowLongPtrW, GetWindowRect, HTCAPTION,
    HTCLIENT, IDC_ARROW, LoadCursorW, RegisterClassW, SW_HIDE, SW_SHOW, SWP_NOZORDER,
    SendMessageW, SetWindowLongPtrW, SetWindowPos, ShowWindow, WINDOW_EX_STYLE,
    WINDOW_LONG_PTR_INDEX, WM_CLOSE, WM_DESTROY, WM_ERASEBKGND, WM_KEYDOWN, WM_LBUTTONDOWN,
    WM_MOUSEMOVE, WM_NCHITTEST, WM_PAINT, WNDCLASSW, WS_POPUP,
};
use windows::core::w;

pub const WM_SHUNT_PANEL_ACTION: u32 = 0x8001;

pub const ACTION_TOGGLE_PANEL: usize = 0;
pub const ACTION_AUTO_FIT: usize = 1;
pub const ACTION_TOGGLE_FILL: usize = 2;
pub const ACTION_SCALE_COMPACT: usize = 3;
pub const ACTION_SCALE_LARGE: usize = 4;
pub const ACTION_FULLSCREEN: usize = 5;
pub const ACTION_TOGGLE_TOPMOST: usize = 6;
pub const ACTION_SCREENSHOT: usize = 7;

pub const ACTION_BACK: usize = 10;
pub const ACTION_HOME: usize = 11;
pub const ACTION_RECENTS: usize = 12;
pub const ACTION_CLOSE_APP: usize = 13;
pub const ACTION_NOTIFICATIONS: usize = 14;
pub const ACTION_QUICK_SETTINGS: usize = 18;
pub const ACTION_POWER: usize = 15;
pub const ACTION_SCREEN_OFF_TOGGLE: usize = 19;
pub const ACTION_VOL_UP: usize = 16;
pub const ACTION_VOL_DOWN: usize = 17;

pub const ACTION_APP_WHATSAPP: usize = 20;
pub const ACTION_APP_INSTAGRAM: usize = 21;
pub const ACTION_APP_YOUTUBE: usize = 22;
pub const ACTION_APP_SETTINGS: usize = 23;

pub const ACTION_HUB_YOUTUBE: usize = 30;
pub const ACTION_HUB_NETFLIX: usize = 31;
pub const ACTION_HUB_PRIME: usize = 32;
pub const ACTION_HUB_DISNEY: usize = 33;

pub const ACTION_PASTE_CLIPBOARD: usize = 40;
pub const ACTION_TOGGLE_KEYBOARD: usize = 41;
pub const ACTION_PIN_WIFI_5555: usize = 42;
pub const ACTION_TOGGLE_CODEC: usize = 43;

const PANEL_WIDTH: i32 = 416;
const PANEL_HEIGHT: i32 = 304;
const HEADER_HEIGHT: i32 = 42;
const GWLP_USERDATA: WINDOW_LONG_PTR_INDEX = WINDOW_LONG_PTR_INDEX(-21);
const WM_MOUSELEAVE_MSG: u32 = 0x02A3;

// Linear Obsidian & Graphite palette (Win32 COLORREF = 0x00BBGGRR)
const BG_SHELL: COLORREF = COLORREF(0x0010_0C0B);      // #0B0C10
const BG_HEADER: COLORREF = COLORREF(0x0014_100E);     // #0E1014
const BG_TAB_BAR: COLORREF = COLORREF(0x0017_1311);    // #111317
const BG_TAB_ACTIVE: COLORREF = COLORREF(0x0026_211E); // #1E2126
const BG_CARD: COLORREF = COLORREF(0x001B_1715);       // #15171B
const BG_CARD_HOVER: COLORREF = COLORREF(0x0027_221F); // #1F2227
const BG_KEYCAP: COLORREF = COLORREF(0x0012_0F0D);     // #0D0F12
const BG_CLOSE_HOVER: COLORREF = COLORREF(0x0033_2826);
const BORDER_OUTER: COLORREF = COLORREF(0x0033_2E2A);  // #2A2E33
const BORDER_HAIRLINE: COLORREF = COLORREF(0x0025_201D);
const BORDER_CARD: COLORREF = COLORREF(0x002D_2824);
const BORDER_HOVER: COLORREF = COLORREF(0x0049_413B);
const ACCENT_INDIGO: COLORREF = COLORREF(0x00D2_6A5E); // #5E6AD2
const STATUS_ON: COLORREF = COLORREF(0x005E_C522);     // #22C55E
const STATUS_OFF: COLORREF = COLORREF(0x0075_655F);    // #5F6575
const TEXT_PRIMARY: COLORREF = COLORREF(0x00F8_F5F4);  // #F4F5F8
const TEXT_SECONDARY: COLORREF = COLORREF(0x00B0_A19B);// #9BA1B0
const TEXT_MUTED: COLORREF = COLORREF(0x007F_736C);    // #6C737F
const TEXT_ACCENT: COLORREF = COLORREF(0x00F2_968A);   // #8A96F2

#[derive(Clone, Copy, PartialEq, Eq)]
enum Tab {
    Vista = 0,
    Control = 1,
    Apps = 2,
    Hub = 3,
}

impl Tab {
    const ALL: [Tab; 4] = [Tab::Vista, Tab::Control, Tab::Apps, Tab::Hub];

    fn label(self) -> &'static str {
        match self {
            Tab::Vista => "Vista",
            Tab::Control => "Control",
            Tab::Apps => "Apps",
            Tab::Hub => "Hub",
        }
    }
}

#[derive(Clone, Copy)]
struct Item {
    action: usize,
    label: &'static str,
    shortcut: &'static str,
    rect: RECT,
    accent: bool,
}

const fn rc(x: i32, y: i32, w: i32, h: i32) -> RECT {
    RECT {
        left: x,
        top: y,
        right: x + w,
        bottom: y + h,
    }
}

const CLOSE_BTN_RECT: RECT = rc(PANEL_WIDTH - 36, 10, 24, 22);

fn tab_rect(idx: usize) -> RECT {
    let inner_w = PANEL_WIDTH - 32;
    let w = inner_w / 4;
    let x = 16 + (idx as i32) * w;
    rc(x + 2, 54, w - 4, 28)
}

// Generous horizontal spacing so labels NEVER collide with keycap badges.
const VISTA_ITEMS: &[Item] = &[
    Item { action: ACTION_AUTO_FIT, label: "Auto-Ajustar", shortcut: "Ctrl+A", rect: rc(16, 100, 188, 42), accent: true },
    Item { action: ACTION_TOGGLE_FILL, label: "Fit / Fill", shortcut: "Ctrl+M", rect: rc(212, 100, 188, 42), accent: false },
    Item { action: ACTION_SCALE_COMPACT, label: "Compacto 80%", shortcut: "", rect: rc(16, 150, 188, 38), accent: false },
    Item { action: ACTION_SCALE_LARGE, label: "Grande 96%", shortcut: "", rect: rc(212, 150, 188, 38), accent: false },
    Item { action: ACTION_FULLSCREEN, label: "Fullscreen", shortcut: "F11", rect: rc(16, 196, 188, 38), accent: false },
    Item { action: ACTION_TOGGLE_TOPMOST, label: "Fijar encima", shortcut: "Ctrl+O", rect: rc(212, 196, 188, 38), accent: false },
    Item { action: ACTION_SCREENSHOT, label: "Captura PNG", shortcut: "^⇧S", rect: rc(16, 242, 188, 34), accent: false },
    Item { action: ACTION_TOGGLE_CODEC, label: "Códec: H.264", shortcut: "HEVC", rect: rc(212, 242, 188, 34), accent: false },
];

const CONTROL_ITEMS: &[Item] = &[
    Item { action: ACTION_BACK, label: "Atrás", shortcut: "Alt+←", rect: rc(16, 100, 122, 36), accent: false },
    Item { action: ACTION_HOME, label: "Inicio", shortcut: "Ctrl+H", rect: rc(147, 100, 122, 36), accent: false },
    Item { action: ACTION_RECENTS, label: "Recientes", shortcut: "Ctrl+R", rect: rc(278, 100, 122, 36), accent: false },
    Item { action: ACTION_NOTIFICATIONS, label: "Notif.", shortcut: "^N", rect: rc(16, 144, 122, 36), accent: false },
    Item { action: ACTION_QUICK_SETTINGS, label: "Wi-Fi/Red", shortcut: "^Q", rect: rc(147, 144, 122, 36), accent: true },
    Item { action: ACTION_CLOSE_APP, label: "Cerrar app", shortcut: "^⇧X", rect: rc(278, 144, 122, 36), accent: false },
    Item { action: ACTION_VOL_DOWN, label: "Vol −", shortcut: "", rect: rc(16, 188, 122, 34), accent: false },
    Item { action: ACTION_VOL_UP, label: "Vol +", shortcut: "", rect: rc(147, 188, 122, 34), accent: false },
    Item { action: ACTION_SCREEN_OFF_TOGGLE, label: "Luz móvil", shortcut: "^S", rect: rc(278, 188, 122, 34), accent: false },
    Item { action: ACTION_TOGGLE_KEYBOARD, label: "Teclado PC → Móvil", shortcut: "^T", rect: rc(16, 232, 238, 38), accent: true },
    Item { action: ACTION_PASTE_CLIPBOARD, label: "Pegar", shortcut: "Ctrl+V", rect: rc(262, 232, 138, 38), accent: false },
];

const APPS_ITEMS: &[Item] = &[
    Item { action: ACTION_APP_WHATSAPP, label: "WhatsApp", shortcut: "Abrir", rect: rc(16, 102, 188, 52), accent: false },
    Item { action: ACTION_APP_INSTAGRAM, label: "Instagram", shortcut: "Abrir", rect: rc(212, 102, 188, 52), accent: false },
    Item { action: ACTION_APP_YOUTUBE, label: "YouTube", shortcut: "Abrir", rect: rc(16, 162, 188, 52), accent: false },
    Item { action: ACTION_APP_SETTINGS, label: "Ajustes", shortcut: "Sistema", rect: rc(212, 162, 188, 52), accent: false },
    Item { action: ACTION_PIN_WIFI_5555, label: "Fijar conexión Wi-Fi (:5555)", shortcut: "1 clic", rect: rc(16, 224, 384, 42), accent: true },
];

const HUB_ITEMS: &[Item] = &[
    Item { action: ACTION_HUB_YOUTUBE, label: "YouTube", shortcut: "Ctrl+1", rect: rc(16, 106, 188, 58), accent: false },
    Item { action: ACTION_HUB_NETFLIX, label: "Netflix HD/4K", shortcut: "Ctrl+2", rect: rc(212, 106, 188, 58), accent: true },
    Item { action: ACTION_HUB_PRIME, label: "Prime Video", shortcut: "Ctrl+3", rect: rc(16, 174, 188, 58), accent: false },
    Item { action: ACTION_HUB_DISNEY, label: "Disney+", shortcut: "Ctrl+4", rect: rc(212, 174, 188, 58), accent: false },
];

fn items_for_tab(tab: Tab) -> &'static [Item] {
    match tab {
        Tab::Vista => VISTA_ITEMS,
        Tab::Control => CONTROL_ITEMS,
        Tab::Apps => APPS_ITEMS,
        Tab::Hub => HUB_ITEMS,
    }
}

struct PanelInternal {
    parent: HWND,
    active_tab: Tab,
    hover_tab: Option<Tab>,
    hover_item: Option<usize>,
    hover_close: bool,
    keyboard_on: bool,
    hevc_enabled: bool,
    tracking_mouse: bool,
    telemetry_text: String,
    font_title: HFONT,
    font_body: HFONT,
    font_key: HFONT,
}

impl PanelInternal {
    unsafe fn from_hwnd(hwnd: HWND) -> Option<&'static mut PanelInternal> {
        let ptr = unsafe { GetWindowLongPtrW(hwnd, GWLP_USERDATA) } as *mut PanelInternal;
        if ptr.is_null() {
            None
        } else {
            Some(unsafe { &mut *ptr })
        }
    }
}

pub struct OptionsPanel {
    hwnd: HWND,
    parent: HWND,
    visible: bool,
    positioned_once: bool,
}

impl OptionsPanel {
    pub fn create(parent: HWND) -> windows::core::Result<Self> {
        unsafe {
            let hinstance = GetModuleHandleW(None)?;
            let class_name = w!("ShuntLinearPanelV4");

            let wc = WNDCLASSW {
                hInstance: hinstance.into(),
                lpszClassName: class_name,
                lpfnWndProc: Some(panel_wnd_proc),
                hCursor: LoadCursorW(None, IDC_ARROW)?,
                ..Default::default()
            };
            RegisterClassW(&wc);

            let hwnd = CreateWindowExW(
                WINDOW_EX_STYLE(0),
                class_name,
                w!("Shunt"),
                WS_POPUP,
                0,
                0,
                PANEL_WIDTH,
                PANEL_HEIGHT,
                Some(parent),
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

            let state = Box::new(PanelInternal {
                parent,
                active_tab: Tab::Vista,
                hover_tab: None,
                hover_item: None,
                hover_close: false,
                keyboard_on: true,
                hevc_enabled: false,
                tracking_mouse: false,
                telemetry_text: String::new(),
                font_title: make_font(-12, 700),
                font_body: make_font(-13, 500),
                font_key: make_font(-11, 500),
            });
            SetWindowLongPtrW(hwnd, GWLP_USERDATA, Box::into_raw(state) as isize);

            Ok(Self {
                hwnd,
                parent,
                visible: false,
                positioned_once: false,
            })
        }
    }

    pub fn set_keyboard_enabled(&mut self, enabled: bool) {
        unsafe {
            if let Some(state) = PanelInternal::from_hwnd(self.hwnd) {
                state.keyboard_on = enabled;
                if self.visible {
                    let _ = InvalidateRect(Some(self.hwnd), None, false);
                }
            }
        }
    }

    pub fn set_hevc_enabled(&mut self, enabled: bool) {
        unsafe {
            if let Some(state) = PanelInternal::from_hwnd(self.hwnd) {
                state.hevc_enabled = enabled;
                if self.visible {
                    let _ = InvalidateRect(Some(self.hwnd), None, false);
                }
            }
        }
    }

    pub fn set_telemetry(&mut self, text: String) {
        unsafe {
            if let Some(state) = PanelInternal::from_hwnd(self.hwnd) {
                if state.telemetry_text != text {
                    state.telemetry_text = text;
                    if self.visible {
                        let _ = InvalidateRect(Some(self.hwnd), None, false);
                    }
                }
            }
        }
    }

    pub fn toggle(&mut self) {
        self.visible = !self.visible;
        unsafe {
            if self.visible {
                // Only auto-position the first time; after the user drags it, keep their position!
                if !self.positioned_once {
                    let mut pr = RECT::default();
                    let _ = GetWindowRect(self.parent, &mut pr);
                    let x = pr.right + 14;
                    let y = pr.top;
                    let _ = SetWindowPos(
                        self.hwnd,
                        None,
                        x.max(12),
                        y.max(12),
                        PANEL_WIDTH,
                        PANEL_HEIGHT,
                        SWP_NOZORDER,
                    );
                    self.positioned_once = true;
                }
                let _ = ShowWindow(self.hwnd, SW_SHOW);
                let _ = SetFocus(Some(self.hwnd));
                let _ = InvalidateRect(Some(self.hwnd), None, false);
            } else {
                let _ = ShowWindow(self.hwnd, SW_HIDE);
                let _ = SetFocus(Some(self.parent));
            }
        }
    }

    pub fn hide(&mut self) {
        if self.visible {
            self.visible = false;
            unsafe {
                let _ = ShowWindow(self.hwnd, SW_HIDE);
                let _ = SetFocus(Some(self.parent));
            }
        }
    }

    pub fn is_visible(&self) -> bool {
        self.visible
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

unsafe fn measure_text_w(hdc: HDC, text: &str) -> i32 {
    let wide: Vec<u16> = text.encode_utf16().collect();
    let mut sz = SIZE::default();
    unsafe {
        let _ = GetTextExtentPoint32W(hdc, &wide, &mut sz);
    }
    sz.cx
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

unsafe fn draw_hline(hdc: HDC, x1: i32, x2: i32, y: i32, color: COLORREF) {
    unsafe {
        let pen = CreatePen(PS_SOLID, 1, color);
        let op = SelectObject(hdc, pen.into());
        let _ = MoveToEx(hdc, x1, y, None);
        let _ = LineTo(hdc, x2, y);
        SelectObject(hdc, op);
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

unsafe fn render_panel(hwnd: HWND, state: &PanelInternal) {
    let mut ps = PAINTSTRUCT::default();
    unsafe {
        let screen_dc = BeginPaint(hwnd, &mut ps);
        let mut client = RECT::default();
        let _ = GetClientRect(hwnd, &mut client);

        let mem_dc = CreateCompatibleDC(Some(screen_dc));
        let bmp = CreateCompatibleBitmap(screen_dc, client.right, client.bottom);
        let old_bmp = SelectObject(mem_dc, bmp.into());
        let old_font = SelectObject(mem_dc, state.font_body.into());

        // Main shell background
        let bg_brush = CreateSolidBrush(BG_SHELL);
        let _ = FillRect(mem_dc, &client, bg_brush);
        let _ = DeleteObject(bg_brush.into());

        // Subtle draggable header surface
        let hdr_rect = rc(0, 0, PANEL_WIDTH, HEADER_HEIGHT);
        let hdr_brush = CreateSolidBrush(BG_HEADER);
        let _ = FillRect(mem_dc, &hdr_rect, hdr_brush);
        let _ = DeleteObject(hdr_brush.into());
        draw_hline(mem_dc, 0, PANEL_WIDTH, HEADER_HEIGHT, BORDER_HAIRLINE);

        // Brand title + status dot + drag hint
        SelectObject(mem_dc, state.font_title.into());
        draw_text_str(
            mem_dc,
            "SHUNT",
            rc(16, 0, 60, HEADER_HEIGHT),
            TEXT_PRIMARY,
            DT_LEFT.0 | DT_VCENTER.0 | DT_SINGLELINE.0,
        );
        draw_rounded_box(mem_dc, rc(64, 18, 6, 6), ACCENT_INDIGO, ACCENT_INDIGO, 6);

        SelectObject(mem_dc, state.font_key.into());
        draw_text_str(
            mem_dc,
            "Arrastrar  ·  Ctrl+K",
            rc(82, 0, 260, HEADER_HEIGHT),
            TEXT_MUTED,
            DT_LEFT.0 | DT_VCENTER.0 | DT_SINGLELINE.0,
        );

        // Close button (×)
        if state.hover_close {
            draw_rounded_box(mem_dc, CLOSE_BTN_RECT, BG_CLOSE_HOVER, BORDER_HOVER, 6);
        }
        draw_text_str(
            mem_dc,
            "×",
            CLOSE_BTN_RECT,
            if state.hover_close { TEXT_PRIMARY } else { TEXT_SECONDARY },
            DT_CENTER.0 | DT_VCENTER.0 | DT_SINGLELINE.0,
        );

        // Segmented tab bar
        draw_rounded_box(mem_dc, rc(16, 51, PANEL_WIDTH - 32, 34), BG_TAB_BAR, BORDER_CARD, 10);
        for (idx, &tab) in Tab::ALL.iter().enumerate() {
            let r = tab_rect(idx);
            let active = tab == state.active_tab;
            let hovered = state.hover_tab == Some(tab);
            if active {
                draw_rounded_box(mem_dc, r, BG_TAB_ACTIVE, BORDER_HOVER, 8);
                draw_rounded_box(
                    mem_dc,
                    rc(r.left + 22, r.bottom - 3, r.right - r.left - 44, 2),
                    ACCENT_INDIGO,
                    ACCENT_INDIGO,
                    2,
                );
            } else if hovered {
                draw_rounded_box(mem_dc, r, BG_CARD_HOVER, BG_CARD_HOVER, 8);
            }
            SelectObject(mem_dc, state.font_body.into());
            draw_text_str(
                mem_dc,
                tab.label(),
                r,
                if active { TEXT_PRIMARY } else { TEXT_SECONDARY },
                DT_CENTER.0 | DT_VCENTER.0 | DT_SINGLELINE.0,
            );
        }

        // Action cards (exact text measurement prevents any overlap)
        for (idx, item) in items_for_tab(state.active_tab).iter().enumerate() {
            let hovered = state.hover_item == Some(idx);
            let fill = if hovered { BG_CARD_HOVER } else { BG_CARD };
            let border = if item.accent {
                ACCENT_INDIGO
            } else if hovered {
                BORDER_HOVER
            } else {
                BORDER_CARD
            };
            draw_rounded_box(mem_dc, item.rect, fill, border, 10);

            let badge_w = if !item.shortcut.is_empty() {
                SelectObject(mem_dc, state.font_key.into());
                (measure_text_w(mem_dc, item.shortcut) + 14).max(28)
            } else {
                0
            };

            let right_pad = if badge_w > 0 { badge_w + 18 } else { 12 };
            let label_r = rc(
                item.rect.left + 12,
                item.rect.top,
                (item.rect.right - item.rect.left - 12 - right_pad).max(40),
                item.rect.bottom - item.rect.top,
            );

            // Live status dot for keyboard or codec toggle
            if item.action == ACTION_TOGGLE_KEYBOARD || item.action == ACTION_TOGGLE_CODEC {
                let is_on = if item.action == ACTION_TOGGLE_KEYBOARD {
                    state.keyboard_on
                } else {
                    state.hevc_enabled
                };
                let dot_color = if is_on { STATUS_ON } else { STATUS_OFF };
                let dy = item.rect.top + (item.rect.bottom - item.rect.top - 7) / 2;
                draw_rounded_box(mem_dc, rc(item.rect.left + 12, dy, 7, 7), dot_color, dot_color, 7);
                let shifted_r = rc(label_r.left + 14, label_r.top, label_r.right - label_r.left - 14, label_r.bottom - label_r.top);
                let text = if item.action == ACTION_TOGGLE_KEYBOARD {
                    if state.keyboard_on { "Teclado PC: ON" } else { "Teclado PC: OFF" }
                } else if state.hevc_enabled {
                    "Códec: HEVC"
                } else {
                    "Códec: H.264"
                };
                SelectObject(mem_dc, state.font_body.into());
                draw_text_str(
                    mem_dc,
                    text,
                    shifted_r,
                    if is_on { TEXT_PRIMARY } else { TEXT_SECONDARY },
                    DT_LEFT.0 | DT_VCENTER.0 | DT_SINGLELINE.0,
                );
            } else {
                SelectObject(mem_dc, state.font_body.into());
                draw_text_str(
                    mem_dc,
                    item.label,
                    label_r,
                    if item.accent { TEXT_ACCENT } else { TEXT_PRIMARY },
                    DT_LEFT.0 | DT_VCENTER.0 | DT_SINGLELINE.0,
                );
            }

            if badge_w > 0 {
                SelectObject(mem_dc, state.font_key.into());
                let badge_r = rc(
                    item.rect.right - badge_w - 9,
                    item.rect.top + (item.rect.bottom - item.rect.top - 20) / 2,
                    badge_w,
                    20,
                );
                draw_rounded_box(mem_dc, badge_r, BG_KEYCAP, BORDER_CARD, 6);
                draw_text_str(
                    mem_dc,
                    item.shortcut,
                    badge_r,
                    TEXT_MUTED,
                    DT_CENTER.0 | DT_VCENTER.0 | DT_SINGLELINE.0,
                );
            }
        }

        // Subtle footer with live telemetry when connected
        SelectObject(mem_dc, state.font_key.into());
        let footer = if state.telemetry_text.is_empty() {
            "Shunt  ·  Esc o Ctrl+K para cerrar"
        } else {
            &state.telemetry_text
        };
        draw_text_str(
            mem_dc,
            footer,
            rc(16, PANEL_HEIGHT - 24, PANEL_WIDTH - 32, 18),
            if state.telemetry_text.is_empty() { TEXT_MUTED } else { TEXT_SECONDARY },
            DT_CENTER.0 | DT_VCENTER.0 | DT_SINGLELINE.0,
        );

        let _ = BitBlt(screen_dc, 0, 0, client.right, client.bottom, Some(mem_dc), 0, 0, SRCCOPY);
        SelectObject(mem_dc, old_font);
        SelectObject(mem_dc, old_bmp);
        let _ = DeleteObject(bmp.into());
        let _ = DeleteDC(mem_dc);
        let _ = EndPaint(hwnd, &ps);
    }
}

unsafe extern "system" fn panel_wnd_proc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    match msg {
        WM_ERASEBKGND => LRESULT(1),
        WM_NCHITTEST => {
            // Make the header bar draggable (except the × close button).
            let x = (lparam.0 & 0xFFFF) as i16 as i32;
            let y = ((lparam.0 >> 16) & 0xFFFF) as i16 as i32;
            let mut pt = POINT { x, y };
            unsafe {
                let _ = ScreenToClient(hwnd, &mut pt);
            }
            if pt.y >= 0 && pt.y < HEADER_HEIGHT && !pt_in_rect(CLOSE_BTN_RECT, pt.x, pt.y) {
                return LRESULT(HTCAPTION as isize);
            }
            LRESULT(HTCLIENT as isize)
        }
        WM_PAINT => {
            if let Some(state) = unsafe { PanelInternal::from_hwnd(hwnd) } {
                unsafe { render_panel(hwnd, state) };
            }
            LRESULT(0)
        }
        WM_MOUSEMOVE => {
            if let Some(state) = unsafe { PanelInternal::from_hwnd(hwnd) } {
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
                let x = (lparam.0 & 0xFFFF) as i16 as i32;
                let y = ((lparam.0 >> 16) & 0xFFFF) as i16 as i32;

                let new_close = pt_in_rect(CLOSE_BTN_RECT, x, y);
                let new_tab = Tab::ALL
                    .iter()
                    .enumerate()
                    .find(|(idx, _)| pt_in_rect(tab_rect(*idx), x, y))
                    .map(|(_, &t)| t);
                let new_item = items_for_tab(state.active_tab)
                    .iter()
                    .enumerate()
                    .find(|(_, item)| pt_in_rect(item.rect, x, y))
                    .map(|(idx, _)| idx);

                if new_close != state.hover_close
                    || new_tab != state.hover_tab
                    || new_item != state.hover_item
                {
                    state.hover_close = new_close;
                    state.hover_tab = new_tab;
                    state.hover_item = new_item;
                    let _ = unsafe { InvalidateRect(Some(hwnd), None, false) };
                }
            }
            LRESULT(0)
        }
        WM_MOUSELEAVE_MSG => {
            if let Some(state) = unsafe { PanelInternal::from_hwnd(hwnd) } {
                state.tracking_mouse = false;
                state.hover_close = false;
                state.hover_tab = None;
                state.hover_item = None;
                let _ = unsafe { InvalidateRect(Some(hwnd), None, false) };
            }
            LRESULT(0)
        }
        WM_LBUTTONDOWN => {
            if let Some(state) = unsafe { PanelInternal::from_hwnd(hwnd) } {
                let x = (lparam.0 & 0xFFFF) as i16 as i32;
                let y = ((lparam.0 >> 16) & 0xFFFF) as i16 as i32;

                if pt_in_rect(CLOSE_BTN_RECT, x, y) {
                    let _ = unsafe {
                        SendMessageW(
                            state.parent,
                            WM_SHUNT_PANEL_ACTION,
                            Some(WPARAM(ACTION_TOGGLE_PANEL)),
                            Some(LPARAM(0)),
                        )
                    };
                    return LRESULT(0);
                }

                for (idx, &tab) in Tab::ALL.iter().enumerate() {
                    if pt_in_rect(tab_rect(idx), x, y) {
                        state.active_tab = tab;
                        state.hover_item = None;
                        let _ = unsafe { InvalidateRect(Some(hwnd), None, false) };
                        return LRESULT(0);
                    }
                }

                for item in items_for_tab(state.active_tab) {
                    if pt_in_rect(item.rect, x, y) {
                        let _ = unsafe {
                            SendMessageW(
                                state.parent,
                                WM_SHUNT_PANEL_ACTION,
                                Some(WPARAM(item.action)),
                                Some(LPARAM(0)),
                            )
                        };
                        return LRESULT(0);
                    }
                }
            }
            LRESULT(0)
        }
        WM_KEYDOWN => {
            let ctrl = unsafe { (GetKeyState(VK_CONTROL.0 as i32) as u16 & 0x8000) != 0 };
            if let Some(state) = unsafe { PanelInternal::from_hwnd(hwnd) } {
                if wparam.0 == VK_ESCAPE.0 as usize || (ctrl && wparam.0 as u8 == b'K') {
                    let _ = unsafe {
                        SendMessageW(
                            state.parent,
                            WM_SHUNT_PANEL_ACTION,
                            Some(WPARAM(ACTION_TOGGLE_PANEL)),
                            Some(LPARAM(0)),
                        )
                    };
                    return LRESULT(0);
                }
                // Forward global shortcuts (Ctrl+A, Ctrl+M, F11, Ctrl+1..4, etc.) to main window.
                let _ = unsafe {
                    SendMessageW(state.parent, WM_KEYDOWN, Some(wparam), Some(lparam))
                };
                return LRESULT(0);
            }
            unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) }
        }
        WM_CLOSE => {
            if let Some(state) = unsafe { PanelInternal::from_hwnd(hwnd) } {
                let _ = unsafe {
                    SendMessageW(
                        state.parent,
                        WM_SHUNT_PANEL_ACTION,
                        Some(WPARAM(ACTION_TOGGLE_PANEL)),
                        Some(LPARAM(0)),
                    )
                };
            }
            LRESULT(0)
        }
        WM_DESTROY => {
            let ptr = unsafe { GetWindowLongPtrW(hwnd, GWLP_USERDATA) } as *mut PanelInternal;
            if !ptr.is_null() {
                let state = unsafe { Box::from_raw(ptr) };
                unsafe {
                    let _ = DeleteObject(state.font_title.into());
                    let _ = DeleteObject(state.font_body.into());
                    let _ = DeleteObject(state.font_key.into());
                    SetWindowLongPtrW(hwnd, GWLP_USERDATA, 0);
                }
            }
            LRESULT(0)
        }
        _ => unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) },
    }
}
