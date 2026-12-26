//! Windows Media Foundation H.264 Annex-B decoder outputting CPU-readable NV12 frames.

use std::ptr;

use shunt_core::VideoCodec;
use windows::Win32::Graphics::Direct3D11::ID3D11Device;
use windows::Win32::Media::MediaFoundation::{
    CLSID_MSH264DecoderMFT, IMFDXGIDeviceManager, IMFMediaBuffer, IMFMediaType, IMFSample,
    IMFTransform, MF_E_TRANSFORM_NEED_MORE_INPUT, MF_E_TRANSFORM_STREAM_CHANGE,
    MF_MT_DEFAULT_STRIDE, MF_MT_FRAME_SIZE, MF_MT_MAJOR_TYPE, MF_MT_SUBTYPE, MF_SA_D3D11_AWARE,
    MF_VERSION, MFT_CATEGORY_VIDEO_DECODER, MFT_ENUM_FLAG_ASYNCMFT, MFT_ENUM_FLAG_HARDWARE,
    MFT_ENUM_FLAG_SORTANDFILTER, MFT_ENUM_FLAG_SYNCMFT, MFT_MESSAGE_COMMAND_DRAIN,
    MFT_MESSAGE_COMMAND_FLUSH, MFT_MESSAGE_NOTIFY_BEGIN_STREAMING,
    MFT_MESSAGE_NOTIFY_START_OF_STREAM, MFT_MESSAGE_SET_D3D_MANAGER, MFT_OUTPUT_DATA_BUFFER,
    MFT_OUTPUT_STREAM_INFO, MFT_REGISTER_TYPE_INFO, MFCreateDXGIDeviceManager, MFCreateMediaType,
    MFCreateMemoryBuffer, MFCreateSample, MFMediaType_Video, MFStartup, MFSTARTUP_NOSOCKET,
    MFTEnumEx, MFVideoFormat_AV1, MFVideoFormat_H264, MFVideoFormat_HEVC, MFVideoFormat_NV12,
};
use windows::Win32::System::Com::{
    CLSCTX_INPROC_SERVER, COINIT_MULTITHREADED, CoCreateInstance, CoInitializeEx, CoTaskMemFree,
};
use windows::core::{GUID, Interface, Result};

/// `CODECAPI_AVLowLatencyMode` (`{9C27891A-ED7A-40E1-88E8-B22727A024EE}`)
const CODECAPI_AV_LOW_LATENCY_MODE: GUID =
    GUID::from_u128(0x9C27891A_ED7A_40E1_88E8_B22727A024EE);
/// `MF_LOW_LATENCY` (`{9C27891A-ED7A-40E1-88E8-B22727A024EE}` attribute on MFT attributes store)
const MF_LOW_LATENCY_ATTR: GUID = CODECAPI_AV_LOW_LATENCY_MODE;

/// Decoded 8-bit 4:2:0 NV12 frame (`Y` plane followed by interleaved `UV` plane).
#[derive(Debug, Clone)]
pub struct Nv12Frame {
    pub width: u32,
    pub height: u32,
    pub stride: u32,
    pub data: Vec<u8>,
}

/// Low-latency Windows Media Foundation video decoder (H.264, H.265/HEVC, AV1) built into Windows 10/11.
pub struct MfH264Decoder {
    transform: IMFTransform,
    codec: VideoCodec,
    d3d11_bound: bool,
    width: u32,
    height: u32,
    stride: u32,
    output_sample_size: u32,
    output_provides_samples: bool,
    pub last_debug: Option<String>,
}

impl MfH264Decoder {
    pub fn new() -> Result<Self> {
        Self::new_with_codec(VideoCodec::H264)
    }

    /// Creates a low-latency Media Foundation decoder for H.264, H.265 (HEVC), or AV1.
    /// Prefers hardware-accelerated MFTs when available, falling back to the built-in H.264 MFT.
    pub fn new_with_codec(codec: VideoCodec) -> Result<Self> {
        unsafe {
            let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
            MFStartup(MF_VERSION, MFSTARTUP_NOSOCKET)?;

            let subtype = codec_to_mf_subtype(codec);
            let transform = create_video_decoder_mft(codec, &subtype)?;

            // Enable low-latency mode on the decoder attributes store so frames emit immediately
            // instead of buffering 8–16 frames internally (critical for live screen mirroring).
            if let Ok(attrs) = transform.GetAttributes() {
                let _ = attrs.SetUINT32(&MF_LOW_LATENCY_ATTR, 1);
            }

            let input_type: IMFMediaType = MFCreateMediaType()?;
            input_type.SetGUID(&MF_MT_MAJOR_TYPE, &MFMediaType_Video)?;
            input_type.SetGUID(&MF_MT_SUBTYPE, &subtype)?;
            transform.SetInputType(0, &input_type, 0)?;

            let mut decoder = Self {
                transform,
                codec,
                d3d11_bound: false,
                width: 0,
                height: 0,
                stride: 0,
                output_sample_size: 0,
                output_provides_samples: false,
                last_debug: None,
            };
            decoder.select_nv12_output()?;

            decoder
                .transform
                .ProcessMessage(MFT_MESSAGE_NOTIFY_BEGIN_STREAMING, 0)?;
            decoder
                .transform
                .ProcessMessage(MFT_MESSAGE_NOTIFY_START_OF_STREAM, 0)?;

            Ok(decoder)
        }
    }

    pub fn codec(&self) -> VideoCodec {
        self.codec
    }

    /// Returns `true` when the active MFT advertises `MF_SA_D3D11_AWARE`.
    pub fn is_d3d11_aware(&self) -> bool {
        unsafe {
            self.transform
                .GetAttributes()
                .and_then(|attrs| attrs.GetUINT32(&MF_SA_D3D11_AWARE))
                .map(|v| v != 0)
                .unwrap_or(false)
        }
    }

    /// Attaches a Direct3D 11 device manager (`IMFDXGIDeviceManager`) to enable D3D11VA hardware
    /// decoding when supported by the MFT. Returns `Ok(true)` if bound, `Ok(false)` if software
    /// fallback should remain active.
    pub fn attach_d3d11_manager(&mut self, manager: &IMFDXGIDeviceManager) -> Result<bool> {
        if !self.is_d3d11_aware() {
            return Ok(false);
        }
        let raw_ptr = manager.as_raw() as usize;
        unsafe {
            self.transform
                .ProcessMessage(MFT_MESSAGE_SET_D3D_MANAGER, raw_ptr)?;
        }
        self.d3d11_bound = true;
        Ok(true)
    }

    pub fn is_d3d11_bound(&self) -> bool {
        self.d3d11_bound
    }

    pub fn dimensions(&self) -> (u32, u32, u32) {
        (self.width, self.height, self.stride)
    }

    /// Feeds an Annex-B H.264 chunk into the MFT and returns any decoded NV12 frames.
    pub fn decode_chunk(&mut self, bytes: &[u8]) -> Result<Vec<Nv12Frame>> {
        let mut frames = Vec::new();
        if bytes.is_empty() {
            return Ok(frames);
        }

        unsafe {
            let sample = create_sample_from_slice(bytes)?;
            if let Err(err) = self.transform.ProcessInput(0, &sample, 0) {
                self.drain_outputs(&mut frames)?;
                if let Err(err2) = self.transform.ProcessInput(0, &sample, 0) {
                    self.last_debug = Some(format!("ProcessInput err: {err} / retry: {err2}"));
                }
            }
            self.drain_outputs(&mut frames)?;
        }

        Ok(frames)
    }

    /// Drains any buffered frames remaining in the decoder.
    pub fn drain(&mut self) -> Result<Vec<Nv12Frame>> {
        let mut frames = Vec::new();
        unsafe {
            let _ = self.transform.ProcessMessage(MFT_MESSAGE_COMMAND_DRAIN, 0);
            self.drain_outputs(&mut frames)?;
        }
        Ok(frames)
    }

    pub fn flush(&mut self) {
        unsafe {
            let _ = self.transform.ProcessMessage(MFT_MESSAGE_COMMAND_FLUSH, 0);
        }
    }

    unsafe fn select_nv12_output(&mut self) -> Result<()> {
        let mut idx = 0u32;
        loop {
            let media_type = match unsafe { self.transform.GetOutputAvailableType(0, idx) } {
                Ok(mt) => mt,
                Err(_) => break,
            };
            if let Ok(subtype) = unsafe { media_type.GetGUID(&MF_MT_SUBTYPE) } {
                if subtype == MFVideoFormat_NV12 {
                    unsafe {
                        self.transform.SetOutputType(0, &media_type, 0)?;
                        self.read_output_format(&media_type)?;
                    }
                    return Ok(());
                }
            }
            idx += 1;
        }
        Err(windows::core::Error::from_hresult(
            windows::Win32::Foundation::E_FAIL,
        ))
    }

    unsafe fn read_output_format(&mut self, media_type: &IMFMediaType) -> Result<()> {
        if let Ok(packed_size) = unsafe { media_type.GetUINT64(&MF_MT_FRAME_SIZE) } {
            self.width = (packed_size >> 32) as u32;
            self.height = (packed_size & 0xFFFF_FFFF) as u32;
        }
        let stride = unsafe { media_type.GetUINT32(&MF_MT_DEFAULT_STRIDE) }
            .map(|s| s as i32)
            .unwrap_or(self.width as i32);
        self.stride = stride.unsigned_abs().max(self.width);

        let info: MFT_OUTPUT_STREAM_INFO = unsafe { self.transform.GetOutputStreamInfo(0)? };
        self.output_sample_size = info.cbSize;
        self.output_provides_samples = (info.dwFlags & 0x100) != 0; // MFT_OUTPUT_STREAM_PROVIDES_SAMPLES
        Ok(())
    }

    unsafe fn drain_outputs(&mut self, frames: &mut Vec<Nv12Frame>) -> Result<()> {
        loop {
            let out_sample = if self.output_provides_samples {
                None
            } else {
                let sample: IMFSample = unsafe { MFCreateSample()? };
                let size = self
                    .output_sample_size
                    .max(self.stride * self.height * 3 / 2)
                    .max(1024);
                let buffer: IMFMediaBuffer = unsafe { MFCreateMemoryBuffer(size)? };
                unsafe {
                    sample.AddBuffer(&buffer)?;
                }
                Some(sample)
            };

            let mut output_buffers = [MFT_OUTPUT_DATA_BUFFER {
                dwStreamID: 0,
                pSample: std::mem::ManuallyDrop::new(out_sample),
                dwStatus: 0,
                pEvents: std::mem::ManuallyDrop::new(None),
            }];
            let mut status = 0u32;

            let hr = unsafe { self.transform.ProcessOutput(0, &mut output_buffers, &mut status) };

            let sample_opt = unsafe { std::mem::ManuallyDrop::take(&mut output_buffers[0].pSample) };
            let _ = unsafe { std::mem::ManuallyDrop::take(&mut output_buffers[0].pEvents) };

            match hr {
                Ok(()) => {
                    if let Some(sample) = sample_opt {
                        if let Some(frame) = unsafe { self.extract_nv12(&sample) } {
                            frames.push(frame);
                        }
                    }
                }
                Err(err) if err.code() == MF_E_TRANSFORM_STREAM_CHANGE => {
                    unsafe {
                        self.select_nv12_output()?;
                    }
                }
                Err(err) if err.code() == MF_E_TRANSFORM_NEED_MORE_INPUT => {
                    break;
                }
                Err(err) => {
                    self.last_debug = Some(format!("ProcessOutput err: {err}"));
                    break;
                }
            }
        }
        Ok(())
    }

    unsafe fn extract_nv12(&mut self, sample: &IMFSample) -> Option<Nv12Frame> {
        if self.width == 0 || self.height == 0 {
            self.last_debug = Some("extract_nv12: width or height is 0".into());
            return None;
        }
        let buffer: IMFMediaBuffer = unsafe { sample.ConvertToContiguousBuffer().ok()? };
        let mut ptr_data: *mut u8 = ptr::null_mut();
        let mut cur_len: u32 = 0;
        let mut max_len: u32 = 0;
        unsafe {
            buffer
                .Lock(&mut ptr_data, Some(&mut max_len), Some(&mut cur_len))
                .ok()?;
        }

        let stride = self.stride.max(self.width) as usize;
        let expected = stride * self.height as usize * 3 / 2;
        if ptr_data.is_null() || (cur_len as usize) < expected {
            self.last_debug = Some(format!(
                "extract_nv12 size mismatch: cur_len={cur_len}, expected={expected}, {}x{} stride={stride}",
                self.width, self.height
            ));
            unsafe {
                let _ = buffer.Unlock();
            }
            return None;
        }

        // Compute actual packed Y + UV layout in case MFT padded height to macroblock boundary.
        let total = cur_len as usize;
        let data = unsafe { std::slice::from_raw_parts(ptr_data, total).to_vec() };
        unsafe {
            let _ = buffer.Unlock();
        }

        // Note: if MFT padded the Y plane vertically (common: 1640 -> 1648), infer padded height
        // so the UV plane starts at the exact byte offset rather than inside Y padding.
        let actual_data = if total > expected && stride > 0 {
            let inferred_h = (total * 2 / 3) / stride;
            let y_bytes = stride * self.height as usize;
            let uv_offset = stride * inferred_h;
            let uv_bytes = stride * (self.height as usize / 2);
            if uv_offset + uv_bytes <= total {
                let mut packed = Vec::with_capacity(y_bytes + uv_bytes);
                packed.extend_from_slice(&data[..y_bytes]);
                packed.extend_from_slice(&data[uv_offset..uv_offset + uv_bytes]);
                packed
            } else {
                data[..expected].to_vec()
            }
        } else {
            data[..expected].to_vec()
        };

        Some(Nv12Frame {
            width: self.width,
            height: self.height,
            stride: self.stride,
            data: actual_data,
        })
    }
}

/// Creates and binds an `IMFDXGIDeviceManager` to an existing Direct3D 11 device so hardware
/// Media Foundation decoders can share textures directly with `D3d11Renderer`.
pub fn create_dxgi_device_manager(device: &ID3D11Device) -> Result<IMFDXGIDeviceManager> {
    unsafe {
        let mut reset_token = 0u32;
        let mut manager: Option<IMFDXGIDeviceManager> = None;
        MFCreateDXGIDeviceManager(&mut reset_token, &mut manager)?;
        let manager = manager.ok_or_else(|| {
            windows::core::Error::from_hresult(windows::Win32::Foundation::E_FAIL)
        })?;
        manager.ResetDevice(device, reset_token)?;
        Ok(manager)
    }
}

fn codec_to_mf_subtype(codec: VideoCodec) -> GUID {
    match codec {
        VideoCodec::H264 => MFVideoFormat_H264,
        VideoCodec::H265 => MFVideoFormat_HEVC,
        VideoCodec::Av1 => MFVideoFormat_AV1,
    }
}

unsafe fn create_video_decoder_mft(codec: VideoCodec, subtype: &GUID) -> Result<IMFTransform> {
    let input = MFT_REGISTER_TYPE_INFO {
        guidMajorType: MFMediaType_Video,
        guidSubtype: *subtype,
    };
    let output = MFT_REGISTER_TYPE_INFO {
        guidMajorType: MFMediaType_Video,
        guidSubtype: MFVideoFormat_NV12,
    };

    let mut activates = std::ptr::null_mut();
    let mut count = 0u32;
    let flags = MFT_ENUM_FLAG_HARDWARE
        | MFT_ENUM_FLAG_SYNCMFT
        | MFT_ENUM_FLAG_ASYNCMFT
        | MFT_ENUM_FLAG_SORTANDFILTER;

    let enum_res = unsafe {
        MFTEnumEx(
            MFT_CATEGORY_VIDEO_DECODER,
            flags,
            Some(&input),
            Some(&output),
            &mut activates,
            &mut count,
        )
    };

    if enum_res.is_ok() && count > 0 && !activates.is_null() {
        let slice = unsafe { std::slice::from_raw_parts(activates, count as usize) };
        let mut chosen: Option<IMFTransform> = None;
        for act_opt in slice {
            if let Some(act) = act_opt {
                if chosen.is_none() {
                    if let Ok(mft) = unsafe { act.ActivateObject::<IMFTransform>() } {
                        chosen = Some(mft);
                    }
                }
            }
        }
        unsafe {
            // Drop each COM pointer in the array before freeing the array itself.
            std::ptr::drop_in_place(std::ptr::slice_from_raw_parts_mut(activates, count as usize));
            CoTaskMemFree(Some(activates.cast()));
        }
        if let Some(mft) = chosen {
            return Ok(mft);
        }
    }

    if matches!(codec, VideoCodec::H264) {
        return unsafe { CoCreateInstance(&CLSID_MSH264DecoderMFT, None, CLSCTX_INPROC_SERVER) };
    }

    Err(windows::core::Error::from_hresult(
        windows::Win32::Foundation::E_FAIL,
    ))
}

unsafe fn create_sample_from_slice(bytes: &[u8]) -> Result<IMFSample> {
    let sample: IMFSample = unsafe { MFCreateSample()? };
    let buffer: IMFMediaBuffer = unsafe { MFCreateMemoryBuffer(bytes.len() as u32)? };
    let mut dst: *mut u8 = ptr::null_mut();
    unsafe {
        buffer.Lock(&mut dst, None, None)?;
        ptr::copy_nonoverlapping(bytes.as_ptr(), dst, bytes.len());
        buffer.Unlock()?;
        buffer.SetCurrentLength(bytes.len() as u32)?;
        sample.AddBuffer(&buffer)?;
    }
    Ok(sample)
}
