//! Windows Media Foundation H.264 Annex-B decoder outputting CPU-readable NV12 frames.

use std::ptr;

use windows::Win32::Media::MediaFoundation::{
    CLSID_MSH264DecoderMFT, IMFMediaBuffer, IMFMediaType, IMFSample, IMFTransform,
    MF_E_TRANSFORM_NEED_MORE_INPUT, MF_E_TRANSFORM_STREAM_CHANGE, MF_MT_DEFAULT_STRIDE,
    MF_MT_FRAME_SIZE, MF_MT_MAJOR_TYPE, MF_MT_SUBTYPE, MF_VERSION, MFCreateMediaType,
    MFCreateMemoryBuffer, MFCreateSample, MFMediaType_Video, MFT_MESSAGE_COMMAND_DRAIN,
    MFT_MESSAGE_COMMAND_FLUSH, MFT_MESSAGE_NOTIFY_BEGIN_STREAMING,
    MFT_MESSAGE_NOTIFY_START_OF_STREAM, MFT_OUTPUT_DATA_BUFFER, MFT_OUTPUT_STREAM_INFO,
    MFStartup, MFSTARTUP_NOSOCKET, MFVideoFormat_H264, MFVideoFormat_NV12,
};
use windows::Win32::System::Com::{
    CLSCTX_INPROC_SERVER, COINIT_MULTITHREADED, CoCreateInstance, CoInitializeEx,
};
use windows::core::{GUID, Result};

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

/// Low-latency Windows Media Foundation H.264 decoder (built into Windows 10/11).
pub struct MfH264Decoder {
    transform: IMFTransform,
    width: u32,
    height: u32,
    stride: u32,
    output_sample_size: u32,
    output_provides_samples: bool,
    pub last_debug: Option<String>,
}

impl MfH264Decoder {
    pub fn new() -> Result<Self> {
        unsafe {
            let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
            MFStartup(MF_VERSION, MFSTARTUP_NOSOCKET)?;

            let transform: IMFTransform =
                CoCreateInstance(&CLSID_MSH264DecoderMFT, None, CLSCTX_INPROC_SERVER)?;

            // Enable low-latency mode on the decoder attributes store so frames emit immediately
            // instead of buffering 8–16 frames internally (critical for live screen mirroring).
            if let Ok(attrs) = transform.GetAttributes() {
                let _ = attrs.SetUINT32(&MF_LOW_LATENCY_ATTR, 1);
            }

            let input_type: IMFMediaType = MFCreateMediaType()?;
            input_type.SetGUID(&MF_MT_MAJOR_TYPE, &MFMediaType_Video)?;
            input_type.SetGUID(&MF_MT_SUBTYPE, &MFVideoFormat_H264)?;
            transform.SetInputType(0, &input_type, 0)?;

            let mut decoder = Self {
                transform,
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
