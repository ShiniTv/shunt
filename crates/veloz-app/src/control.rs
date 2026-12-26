//! Ultra-low-latency persistent binary control client talking to `veloz-server.jar --control`
//! over loopback (`127.0.0.1:27183`) tunneled through ADB (`localabstract:veloz_ctrl`).

use std::io::Write;
use std::net::TcpStream;
use std::process::Child;
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::Duration;

use veloz_adb::AdbClient;

pub const CONTROL_LOCAL_PORT: u16 = 27183;

const CMD_TOUCH: u8 = 1;
const CMD_KEY: u8 = 2;
const CMD_TEXT: u8 = 3;
const CMD_SET_SCREEN_POWER: u8 = 4;
const CMD_SCROLL: u8 = 6;

pub const ACTION_DOWN: u8 = 0;
pub const ACTION_UP: u8 = 1;
pub const ACTION_MOVE: u8 = 2;

/// Thread-safe handle to the persistent `127.0.0.1:27183` control socket.
#[derive(Clone)]
pub struct ControlClient {
    stream: Arc<Mutex<Option<TcpStream>>>,
}

impl ControlClient {
    pub fn disconnected() -> Self {
        Self {
            stream: Arc::new(Mutex::new(None)),
        }
    }

    /// Starts `veloz-server.jar --control`, forwards `127.0.0.1:27183`, and connects with `TCP_NODELAY`.
    pub fn start(
        adb: AdbClient,
        serial: String,
        active_child: Arc<Mutex<Option<Child>>>,
    ) -> Self {
        let client = Self::disconnected();
        let stream_slot = Arc::clone(&client.stream);

        thread::spawn(move || {
            let _ = adb.forward_control_socket(&serial, CONTROL_LOCAL_PORT);
            let child = match adb.spawn_control_server(&serial) {
                Ok(c) => c,
                Err(err) => {
                    eprintln!("ControlServer no disponible (usando fallback ADB): {err}");
                    return;
                }
            };
            if let Ok(mut slot) = active_child.lock() {
                *slot = Some(child);
            }

            // Wait briefly for LocalServerSocket("veloz_ctrl") to bind, then connect over loopback.
            let addr = format!("127.0.0.1:{CONTROL_LOCAL_PORT}");
            for _ in 0..16 {
                thread::sleep(Duration::from_millis(120));
                if let Ok(tcp) = TcpStream::connect(&addr) {
                    let _ = tcp.set_nodelay(true);
                    if let Ok(mut slot) = stream_slot.lock() {
                        *slot = Some(tcp);
                    }
                    println!("Control táctil 1:1 activo (socket persistente TCP_NODELAY).");
                    return;
                }
            }
            eprintln!("ControlServer no respondió a tiempo (usando fallback ADB).");
        });

        client
    }

    pub fn send_touch(&self, action: u8, x: f32, y: f32, pressure: f32) -> bool {
        let mut buf = [0u8; 14];
        buf[0] = CMD_TOUCH;
        buf[1] = action;
        buf[2..6].copy_from_slice(&x.to_be_bytes());
        buf[6..10].copy_from_slice(&y.to_be_bytes());
        buf[10..14].copy_from_slice(&pressure.to_be_bytes());
        self.write_all(&buf)
    }

    pub fn send_key(&self, keycode: u32) -> bool {
        let mut buf = [0u8; 5];
        buf[0] = CMD_KEY;
        buf[1..5].copy_from_slice(&keycode.to_be_bytes());
        self.write_all(&buf)
    }

    pub fn send_text(&self, text: &str) -> bool {
        let bytes = text.as_bytes();
        if bytes.is_empty() || bytes.len() > 4096 {
            return false;
        }
        let mut buf = Vec::with_capacity(3 + bytes.len());
        buf.push(CMD_TEXT);
        buf.extend_from_slice(&(bytes.len() as u16).to_be_bytes());
        buf.extend_from_slice(bytes);
        self.write_all(&buf)
    }

    pub fn send_screen_power(&self, on: bool) -> bool {
        self.write_all(&[CMD_SET_SCREEN_POWER, u8::from(on)])
    }

    pub fn send_scroll(&self, x: f32, y: f32, h_scroll: f32, v_scroll: f32) -> bool {
        let mut buf = [0u8; 17];
        buf[0] = CMD_SCROLL;
        buf[1..5].copy_from_slice(&x.to_be_bytes());
        buf[5..9].copy_from_slice(&y.to_be_bytes());
        buf[9..13].copy_from_slice(&h_scroll.to_be_bytes());
        buf[13..17].copy_from_slice(&v_scroll.to_be_bytes());
        self.write_all(&buf)
    }

    fn write_all(&self, bytes: &[u8]) -> bool {
        let Ok(mut guard) = self.stream.lock() else {
            return false;
        };
        let Some(tcp) = guard.as_mut() else {
            return false;
        };
        if tcp.write_all(bytes).is_ok() {
            true
        } else {
            *guard = None;
            false
        }
    }
}
