//! Hardware video decoding contracts and Windows Media Foundation H.264 decoder.

pub mod annexb;
pub mod mf_h264;

pub use annexb::{AnnexBSplitter, nal_unit_type};
pub use mf_h264::{MfH264Decoder, Nv12Frame, create_dxgi_device_manager};

use shunt_core::{BackendError, VideoCodec, VideoPacket};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DecoderConfig {
    pub codec: VideoCodec,
    pub low_latency_mode: bool,
    pub prefer_10bit: bool,
}

impl Default for DecoderConfig {
    fn default() -> Self {
        Self {
            codec: VideoCodec::H265,
            low_latency_mode: true,
            prefer_10bit: false,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PixelFormat {
    /// 8-bit 4:2:0 planar luminance + interleaved chrominance.
    Nv12,
    /// 10-bit 4:2:0 planar luminance + interleaved chrominance.
    P010,
}

/// Metadata handle for a frame living directly in GPU VRAM.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DecodedFrameMeta {
    pub pts_us: u64,
    pub width: u32,
    pub height: u32,
    pub format: PixelFormat,
    pub keyframe: bool,
}

pub trait VideoDecoder: Send {
    fn configure(&mut self, config: DecoderConfig) -> Result<(), BackendError>;
    fn decode(&mut self, packet: &VideoPacket) -> Result<Option<DecodedFrameMeta>, BackendError>;
    fn flush(&mut self);
}
