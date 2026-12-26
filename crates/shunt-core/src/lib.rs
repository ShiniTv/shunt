#![forbid(unsafe_code)]

//! Core domain types, backend traits, telemetry structs, and Linear UI tokens for Shunt.

pub mod tokens;

use std::fmt;
use std::net::SocketAddr;

/// Logical codec negotiated between the Android encoder and Windows hardware decoder.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum VideoCodec {
    H264,
    H265,
    Av1,
}

impl VideoCodec {
    pub fn display_name(self) -> &'static str {
        match self {
            Self::H264 => "H.264",
            Self::H265 => "H.265 (HEVC)",
            Self::Av1 => "AV1",
        }
    }
}

/// How the remote Android display fills the desktop viewport.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum AspectMode {
    #[default]
    Fit,
    Fill,
    PixelPerfect,
}

/// Connection lifecycle state reflected in the UI status dot.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum ConnectionState {
    #[default]
    Disconnected,
    Pairing,
    Connecting,
    Connected,
    Reconnecting,
    Error,
}

#[derive(Debug, Clone)]
pub struct VideoPacket {
    pub pts_us: u64,
    pub keyframe: bool,
    pub codec: VideoCodec,
    pub data: Vec<u8>,
}

#[derive(Debug, Clone)]
pub struct AudioPacket {
    pub pts_us: u64,
    pub sample_rate: u32,
    pub channels: u8,
    pub opus_data: Vec<u8>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TouchAction {
    Down,
    Move,
    Up,
    Cancel,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum KeyAction {
    Down,
    Up,
}

#[derive(Debug, Clone, PartialEq)]
pub enum InputEvent {
    Touch {
        pointer_id: i64,
        action: TouchAction,
        /// Normalized [0.0, 1.0] X coordinate in Android display space.
        x: f32,
        /// Normalized [0.0, 1.0] Y coordinate in Android display space.
        y: f32,
        pressure: f32,
    },
    Key {
        keycode: u32,
        action: KeyAction,
        metastate: u32,
    },
    Scroll {
        h_scroll: f32,
        v_scroll: f32,
        x: f32,
        y: f32,
    },
    Text(String),
    Clipboard {
        text: String,
        paste: bool,
    },
    RequestKeyframe,
    SetScreenPower(bool),
}

#[derive(Debug, Clone)]
pub struct DeviceTarget {
    pub id: String,
    pub name: String,
    pub addr: SocketAddr,
    pub tls_fingerprint: Option<String>,
}

#[derive(Debug, Clone)]
pub struct DeviceSessionInfo {
    pub device_name: String,
    pub width: u32,
    pub height: u32,
    pub refresh_hz: u32,
    pub codec: VideoCodec,
    pub audio_enabled: bool,
}

#[derive(Debug, Clone, Copy, Default)]
pub struct FrameTimings {
    pub rx_ts_us: u64,
    pub decode_done_ts_us: u64,
    pub present_ts_us: u64,
}

impl FrameTimings {
    pub fn decode_latency_us(&self) -> u64 {
        self.decode_done_ts_us.saturating_sub(self.rx_ts_us)
    }

    pub fn present_latency_us(&self) -> u64 {
        self.present_ts_us.saturating_sub(self.decode_done_ts_us)
    }

    pub fn total_local_us(&self) -> u64 {
        self.present_ts_us.saturating_sub(self.rx_ts_us)
    }
}

#[derive(Debug, Clone)]
pub struct ShuntConfig {
    pub preferred_codec: VideoCodec,
    pub max_bitrate_bps: u32,
    pub target_fps: u32,
    pub aspect_mode: AspectMode,
    pub audio_enabled: bool,
    pub allow_tearing: bool,
    pub auto_sync_clipboard: bool,
}

impl Default for ShuntConfig {
    fn default() -> Self {
        Self {
            preferred_codec: VideoCodec::H265,
            max_bitrate_bps: 24_000_000,
            target_fps: 60,
            aspect_mode: AspectMode::Fit,
            audio_enabled: true,
            allow_tearing: true,
            auto_sync_clipboard: false, // opt-in for privacy
        }
    }
}

#[derive(Debug, Clone)]
pub enum BackendError {
    NotConnected,
    ConnectionFailed(String),
    Protocol(String),
    Io(String),
    Unsupported(String),
}

impl fmt::Display for BackendError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::NotConnected => write!(f, "device is not connected"),
            Self::ConnectionFailed(msg) => write!(f, "connection failed: {msg}"),
            Self::Protocol(msg) => write!(f, "protocol error: {msg}"),
            Self::Io(msg) => write!(f, "I/O error: {msg}"),
            Self::Unsupported(msg) => write!(f, "unsupported operation: {msg}"),
        }
    }
}

impl std::error::Error for BackendError {}

/// Abstraction over device transports (`LanAndroidBackend`, `UsbAdbBackend`, future `EmulatorBackend`).
pub trait DeviceBackend: Send + Sync {
    fn connect(&mut self, target: &DeviceTarget) -> Result<DeviceSessionInfo, BackendError>;
    fn send_input(&self, event: InputEvent) -> Result<(), BackendError>;
    fn disconnect(&mut self) -> Result<(), BackendError>;
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn frame_timings_computes_deltas_safely() {
        let t = FrameTimings {
            rx_ts_us: 1_000,
            decode_done_ts_us: 3_500,
            present_ts_us: 5_200,
        };
        assert_eq!(t.decode_latency_us(), 2_500);
        assert_eq!(t.present_latency_us(), 1_700);
        assert_eq!(t.total_local_us(), 4_200);
    }

    #[test]
    fn default_config_keeps_clipboard_sync_opt_in() {
        let cfg = ShuntConfig::default();
        assert!(!cfg.auto_sync_clipboard);
        assert_eq!(cfg.aspect_mode, AspectMode::Fit);
    }
}
