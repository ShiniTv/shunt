//! Native Windows WASAPI low-latency PCM audio player (48 kHz stereo 16-bit LE).
//! Streams raw audio bytes received from `veloz-server.jar --audio-pcm` straight to the speakers.

use std::io::Read;
use std::ptr;
use std::process::Child;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::Duration;

use shunt_adb::AdbClient;
use windows::Win32::Media::Audio::{
    AUDCLNT_SHAREMODE_SHARED, AUDCLNT_STREAMFLAGS_AUTOCONVERTPCM,
    AUDCLNT_STREAMFLAGS_SRC_DEFAULT_QUALITY, IAudioClient, IAudioRenderClient, IMMDeviceEnumerator,
    MMDeviceEnumerator, WAVEFORMATEX, eConsole, eRender,
};
use windows::Win32::System::Com::{
    CLSCTX_ALL, COINIT_MULTITHREADED, CoCreateInstance, CoInitializeEx, CoUninitialize,
};

const SAMPLE_RATE: u32 = 48_000;
const CHANNELS: u16 = 2;
const BITS_PER_SAMPLE: u16 = 16;
const BLOCK_ALIGN: u16 = CHANNELS * (BITS_PER_SAMPLE / 8); // 4 bytes/frame
const BYTES_PER_SEC: u32 = SAMPLE_RATE * BLOCK_ALIGN as u32;
const BUFFER_DURATION_HNS: i64 = 1_000_000;

/// Spawns a background thread that captures Android internal audio via `veloz-server.jar`
/// and plays it in real time through Windows default audio output (WASAPI).
/// Writes the active `Child` into `active_child` so shutdown can kill it immediately.
pub fn spawn_audio_worker(
    client: AdbClient,
    serial: String,
    running: Arc<AtomicBool>,
    muted: Arc<AtomicBool>,
    active_child: Arc<Mutex<Option<Child>>>,
) {
    thread::spawn(move || {
        unsafe {
            let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
        }
        let mut pcm_buf = vec![0u8; 1920 * 2]; // 20 ms chunks
        while running.load(Ordering::Relaxed) {
            let player = match WasapiPlayer::new() {
                Ok(p) => p,
                Err(err) => {
                    eprintln!("WASAPI audio no disponible: {err}");
                    break;
                }
            };

            let mut child = match client.spawn_audio_pcm_stream(&serial) {
                Ok(c) => c,
                Err(err) => {
                    eprintln!("No se pudo iniciar audio Android: {err}");
                    thread::sleep(Duration::from_secs(2));
                    continue;
                }
            };

            let stdout_opt = child.stdout.take();
            if let Ok(mut slot) = active_child.lock() {
                *slot = Some(child);
            }

            if let Some(mut stdout) = stdout_opt {
                let mut got_any = false;
                while running.load(Ordering::Relaxed) {
                    match stdout.read(&mut pcm_buf) {
                        Ok(0) => break,
                        Ok(n) => {
                            if !got_any {
                                got_any = true;
                                println!("Audio del teléfono en vivo (48 kHz estéreo → WASAPI).");
                            }
                            if !muted.load(Ordering::Relaxed) {
                                let usable = (n / BLOCK_ALIGN as usize) * BLOCK_ALIGN as usize;
                                if usable > 0 && player.write_pcm(&pcm_buf[..usable], &running).is_err() {
                                    // Re-initialize WASAPI on device change / invalidation.
                                    break;
                                }
                            }
                        }
                        Err(_) => break,
                    }
                }
            }

            if let Ok(mut slot) = active_child.lock() {
                if let Some(mut c) = slot.take() {
                    let _ = c.kill();
                    let _ = c.wait();
                }
            }
            if running.load(Ordering::Relaxed) {
                thread::sleep(Duration::from_millis(1200));
            }
        }
        unsafe {
            CoUninitialize();
        }
    });
}

struct WasapiPlayer {
    client: IAudioClient,
    render: IAudioRenderClient,
    buffer_frames: u32,
}

impl WasapiPlayer {
    fn new() -> windows::core::Result<Self> {
        unsafe {
            let enumerator: IMMDeviceEnumerator =
                CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL)?;
            let device = enumerator.GetDefaultAudioEndpoint(eRender, eConsole)?;
            let client: IAudioClient = device.Activate(CLSCTX_ALL, None)?;

            let format = WAVEFORMATEX {
                wFormatTag: 1, // WAVE_FORMAT_PCM
                nChannels: CHANNELS,
                nSamplesPerSec: SAMPLE_RATE,
                nAvgBytesPerSec: BYTES_PER_SEC,
                nBlockAlign: BLOCK_ALIGN,
                wBitsPerSample: BITS_PER_SAMPLE,
                cbSize: 0,
            };

            client.Initialize(
                AUDCLNT_SHAREMODE_SHARED,
                AUDCLNT_STREAMFLAGS_AUTOCONVERTPCM | AUDCLNT_STREAMFLAGS_SRC_DEFAULT_QUALITY,
                BUFFER_DURATION_HNS,
                0,
                &format,
                None,
            )?;

            let buffer_frames = client.GetBufferSize()?;
            let render: IAudioRenderClient = client.GetService()?;
            client.Start()?;

            Ok(Self {
                client,
                render,
                buffer_frames,
            })
        }
    }

    fn write_pcm(&self, pcm_bytes: &[u8], running: &AtomicBool) -> windows::core::Result<()> {
        let mut offset = 0usize;
        let total_frames = pcm_bytes.len() / BLOCK_ALIGN as usize;
        let mut remaining_frames = total_frames;

        while remaining_frames > 0 && running.load(Ordering::Relaxed) {
            let padding = unsafe { self.client.GetCurrentPadding()? };
            let available = self.buffer_frames.saturating_sub(padding) as usize;
            if available == 0 {
                thread::sleep(Duration::from_millis(2));
                continue;
            }

            let to_write = available.min(remaining_frames);
            let byte_count = to_write * BLOCK_ALIGN as usize;
            unsafe {
                let dst = self.render.GetBuffer(to_write as u32)?;
                ptr::copy_nonoverlapping(pcm_bytes.as_ptr().add(offset), dst, byte_count);
                self.render.ReleaseBuffer(to_write as u32, 0)?;
            }

            offset += byte_count;
            remaining_frames -= to_write;
        }
        Ok(())
    }
}

impl Drop for WasapiPlayer {
    fn drop(&mut self) {
        unsafe {
            let _ = self.client.Stop();
        }
    }
}
