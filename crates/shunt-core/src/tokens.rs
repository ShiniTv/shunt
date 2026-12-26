//! Linear-inspired dark-first visual design tokens for Veloz.

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Rgba {
    pub r: u8,
    pub g: u8,
    pub b: u8,
    pub a: u8,
}

impl Rgba {
    pub const fn rgb(r: u8, g: u8, b: u8) -> Self {
        Self { r, g, b, a: 255 }
    }

    pub const fn rgba(r: u8, g: u8, b: u8, a: u8) -> Self {
        Self { r, g, b, a }
    }

    pub const fn to_f32(self) -> [f32; 4] {
        [
            self.r as f32 / 255.0,
            self.g as f32 / 255.0,
            self.b as f32 / 255.0,
            self.a as f32 / 255.0,
        ]
    }
}

pub const BG_VOID: Rgba = Rgba::rgb(0x05, 0x05, 0x07);
pub const BG_CANVAS: Rgba = Rgba::rgb(0x08, 0x09, 0x0A);
pub const BG_SURFACE: Rgba = Rgba::rgb(0x10, 0x11, 0x14);
pub const BG_ELEVATED: Rgba = Rgba::rgb(0x17, 0x19, 0x1E);
pub const BG_GLASS: Rgba = Rgba::rgba(0x10, 0x11, 0x14, 0xB8);

pub const BORDER_HAIRLINE: Rgba = Rgba::rgba(0xFF, 0xFF, 0xFF, 0x14);
pub const BORDER_STRONG: Rgba = Rgba::rgba(0xFF, 0xFF, 0xFF, 0x24);

pub const TEXT_PRIMARY: Rgba = Rgba::rgb(0xF4, 0xF5, 0xF8);
pub const TEXT_SECONDARY: Rgba = Rgba::rgb(0x9B, 0xA1, 0xB0);
pub const TEXT_MUTED: Rgba = Rgba::rgb(0x5F, 0x65, 0x75);

pub const ACCENT_PRIMARY: Rgba = Rgba::rgb(0x5E, 0x6A, 0xD2);
pub const ACCENT_HOVER: Rgba = Rgba::rgb(0x6E, 0x7A, 0xE6);
pub const ACCENT_ELECTRIC: Rgba = Rgba::rgb(0x3B, 0x82, 0xF6);

pub const STATUS_CONNECTED: Rgba = Rgba::rgb(0x22, 0xC5, 0x5E);
pub const STATUS_PAIRING: Rgba = Rgba::rgb(0x63, 0x66, 0xF1);
pub const STATUS_RECONNECTING: Rgba = Rgba::rgb(0xF5, 0x9E, 0x0B);
pub const STATUS_ERROR: Rgba = Rgba::rgb(0xEF, 0x44, 0x44);

pub const PILL_HEIGHT_PX: f32 = 32.0;
pub const TOP_HOVER_ZONE_PX: f32 = 48.0;
pub const AUTO_HIDE_MS: u64 = 1800;
pub const DRAWER_WIDTH_PX: f32 = 248.0;
pub const COMMAND_PALETTE_WIDTH_PX: f32 = 520.0;
pub const WINDOW_CORNER_RADIUS_PX: f32 = 8.0;
