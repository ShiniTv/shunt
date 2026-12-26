//! Real ADB client wrapper for discovering, pairing, and connecting Android devices.

use std::ffi::OsStr;
use std::path::PathBuf;
use std::process::{Child, Command, Stdio};

#[cfg(windows)]
const CREATE_NO_WINDOW: u32 = 0x0800_0000;

/// Creates a `Command` that never flashes a black console window when invoked from a GUI app.
fn hidden_command(program: impl AsRef<OsStr>) -> Command {
    let mut cmd = Command::new(program);
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(CREATE_NO_WINDOW);
    }
    cmd
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DeviceTransport {
    Usb,
    Wifi,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AdbDevice {
    pub serial: String,
    pub state: String,
    pub model: Option<String>,
    pub transport: DeviceTransport,
}

impl AdbDevice {
    pub fn display_name(&self) -> &str {
        self.model.as_deref().unwrap_or(&self.serial)
    }

    pub fn is_online(&self) -> bool {
        self.state == "device"
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MdnsService {
    pub instance: String,
    pub service_type: String,
    pub addr: String,
}

#[derive(Debug, Clone)]
pub struct AdbClient {
    adb_path: PathBuf,
}

impl AdbClient {
    /// Creates a client using `adb` from `PATH`, falling back to standard Windows install locations.
    pub fn locate() -> Result<Self, String> {
        if let Ok(output) = hidden_command("adb").arg("version").output() {
            if output.status.success() {
                return Ok(Self {
                    adb_path: PathBuf::from("adb"),
                });
            }
        }

        if let Some(path) = find_adb_on_windows() {
            return Ok(Self { adb_path: path });
        }

        Err("No se encontró `adb.exe`. Instala Android Platform-Tools.".to_string())
    }

    pub fn adb_path(&self) -> &PathBuf {
        &self.adb_path
    }

    pub fn start_server(&self) -> Result<(), String> {
        self.run(&["start-server"]).map(|_| ())
    }

    pub fn mdns_services(&self) -> Result<Vec<MdnsService>, String> {
        let output = self.run(&["mdns", "services"])?;
        Ok(parse_mdns_services(&output))
    }

    pub fn list_devices(&self) -> Result<Vec<AdbDevice>, String> {
        let output = self.run(&["devices", "-l"])?;
        Ok(parse_adb_devices(&output))
    }

    pub fn pair(&self, addr: &str, code: &str) -> Result<String, String> {
        self.run(&["pair", addr, code])
    }

    pub fn connect(&self, addr: &str) -> Result<String, String> {
        self.run(&["connect", addr])
    }

    pub fn disconnect(&self, target: Option<&str>) -> Result<String, String> {
        match target {
            Some(serial) => self.run(&["disconnect", serial]),
            None => self.run(&["disconnect"]),
        }
    }

    /// Switches `adbd` to listen on fixed TCP port `5555` until the phone reboots.
    pub fn enable_tcpip_5555(&self, serial: &str) -> Result<String, String> {
        self.run(&["-s", serial, "tcpip", "5555"])
    }

    /// Returns the device's Wi-Fi IP (`wlan0`) if available.
    pub fn device_wifi_ip(&self, serial: &str) -> Option<String> {
        let out = self
            .run(&["-s", serial, "shell", "ip", "-f", "inet", "addr", "show", "wlan0"])
            .ok()?;
        for line in out.lines() {
            let trimmed = line.trim();
            if let Some(rest) = trimmed.strip_prefix("inet ") {
                if let Some((ip, _)) = rest.split_once('/') {
                    let ip = ip.trim();
                    if !ip.is_empty() {
                        return Some(ip.to_string());
                    }
                }
            }
        }
        None
    }

    /// Wakes the device screen if it is currently asleep/dozing (`KEYCODE_WAKEUP = 224`).
    pub fn wake_if_asleep(&self, serial: &str) -> Result<bool, String> {
        let out = self.run(&[
            "-s",
            serial,
            "shell",
            "dumpsys power | grep -m1 mWakefulness=",
        ])?;
        if out.contains("Asleep") || out.contains("Dozing") {
            self.input_keyevent(serial, 224)?;
            return Ok(true);
        }
        Ok(false)
    }

    /// Queries the device's physical screen resolution via `wm size`.
    pub fn screen_size(&self, serial: &str) -> Result<(u32, u32), String> {
        let output = self.run(&["-s", serial, "shell", "wm", "size"])?;
        parse_wm_size(&output)
            .ok_or_else(|| format!("No se pudo interpretar `wm size`: {}", output.trim()))
    }

    /// Returns whether the phone is currently in landscape orientation (`true` for 90°/270°).
    pub fn is_landscape(&self, serial: &str) -> Result<bool, String> {
        let output = self.run(&[
            "-s",
            serial,
            "shell",
            "dumpsys input | grep -m1 SurfaceOrientation",
        ])?;
        Ok(parse_is_landscape(&output))
    }

    /// Starts streaming persistent Annex-B H.264 from `shunt-server.jar --video` (MediaCodec).
    /// Eliminates Android `screenrecord`'s 180-second hard cutoff.
    pub fn spawn_h264_stream(
        &self,
        serial: &str,
        width: u32,
        height: u32,
        bitrate: u32,
    ) -> Result<Child, String> {
        self.spawn_video_stream(serial, width, height, bitrate, "h264")
    }

    /// Streams raw Annex-B video from `shunt-server.jar --video <w> <h> <bitrate> 60 <codec>`.
    /// Valid `codec` values: `"h264"` or `"hevc"` (Android falls back to H.264 if unavailable).
    pub fn spawn_video_stream(
        &self,
        serial: &str,
        width: u32,
        height: u32,
        bitrate: u32,
        codec: &str,
    ) -> Result<Child, String> {
        let cmd = format!(
            "CLASSPATH=/data/local/tmp/shunt-server.jar app_process / com.shunt.Server --video {width} {height} {bitrate} 60 {codec}"
        );
        hidden_command(&self.adb_path)
            .args(["-s", serial, "exec-out", &cmd])
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .map_err(|e| format!("Error iniciando stream {codec}: {e}"))
    }

    pub fn input_tap(&self, serial: &str, x: u32, y: u32) -> Result<(), String> {
        let xs = x.to_string();
        let ys = y.to_string();
        self.run(&["-s", serial, "shell", "input", "tap", &xs, &ys])
            .map(|_| ())
    }

    pub fn input_swipe(
        &self,
        serial: &str,
        x1: u32,
        y1: u32,
        x2: u32,
        y2: u32,
        duration_ms: u32,
    ) -> Result<(), String> {
        let xs1 = x1.to_string();
        let ys1 = y1.to_string();
        let xs2 = x2.to_string();
        let ys2 = y2.to_string();
        let dur = duration_ms.to_string();
        self.run(&[
            "-s", serial, "shell", "input", "swipe", &xs1, &ys1, &xs2, &ys2, &dur,
        ])
        .map(|_| ())
    }

    pub fn input_keyevent(&self, serial: &str, keycode: u32) -> Result<(), String> {
        let code = keycode.to_string();
        self.run(&["-s", serial, "shell", "input", "keyevent", &code])
            .map(|_| ())
    }

    pub fn input_text(&self, serial: &str, text: &str) -> Result<(), String> {
        let escaped = escape_android_input_text(text);
        if escaped.is_empty() {
            return Ok(());
        }
        self.run(&["-s", serial, "shell", "input", "text", &escaped])
            .map(|_| ())
    }

    pub fn expand_notifications(&self, serial: &str) -> Result<(), String> {
        self.run(&["-s", serial, "shell", "cmd", "statusbar", "expand-notifications"])
            .map(|_| ())
    }

    /// Reads the current battery percentage (0..=100) from Android `dumpsys battery`.
    pub fn battery_level(&self, serial: &str) -> Result<u8, String> {
        let out = self.run(&["-s", serial, "shell", "dumpsys", "battery"])?;
        parse_battery_level(&out).ok_or_else(|| "no battery level in dumpsys output".to_string())
    }

    /// Expands the Quick Settings / Control Center shade (Wi-Fi, Mobile Data, Bluetooth, etc.).
    pub fn expand_quick_settings(&self, serial: &str) -> Result<(), String> {
        self.run(&["-s", serial, "shell", "cmd", "statusbar", "expand-settings"])
            .map(|_| ())
    }

    pub fn collapse_notifications(&self, serial: &str) -> Result<(), String> {
        self.run(&["-s", serial, "shell", "cmd", "statusbar", "collapse"])
            .map(|_| ())
    }

    /// Launches an installed Android app cleanly by package name (e.g. `com.whatsapp`).
    pub fn launch_package(&self, serial: &str, package: &str) -> Result<(), String> {
        self.run(&[
            "-s",
            serial,
            "shell",
            "monkey",
            "-p",
            package,
            "-c",
            "android.intent.category.LAUNCHER",
            "1",
        ])
        .map(|_| ())
    }

    /// Fires a standard Android intent action (e.g. `android.settings.SETTINGS`).
    pub fn launch_intent_action(&self, serial: &str, action: &str) -> Result<(), String> {
        self.run(&["-s", serial, "shell", "am", "start", "-a", action])
            .map(|_| ())
    }

    /// Pushes `shunt-server.jar` to `/data/local/tmp/shunt-server.jar` on the device.
    pub fn push_server(&self, serial: &str, local_jar: &str) -> Result<(), String> {
        self.run(&["-s", serial, "push", local_jar, "/data/local/tmp/shunt-server.jar"])
            .map(|_| ())
    }

    /// Pushes any file dropped onto Shunt into `/sdcard/Download/`.
    pub fn push_file_to_downloads(&self, serial: &str, local_path: &str) -> Result<String, String> {
        self.run(&["-s", serial, "push", local_path, "/sdcard/Download/"])
    }

    /// Installs an APK dropped onto Shunt (`adb install -r`).
    pub fn install_apk(&self, serial: &str, local_apk: &str) -> Result<String, String> {
        self.run(&["-s", serial, "install", "-r", local_apk])
    }

    /// Captures a lossless PNG screenshot directly from Android (`exec-out screencap -p`).
    pub fn screenshot_png(&self, serial: &str) -> Result<Vec<u8>, String> {
        let output = hidden_command(&self.adb_path)
            .args(["-s", serial, "exec-out", "screencap", "-p"])
            .output()
            .map_err(|e| format!("Error capturando pantalla: {e}"))?;
        if !output.status.success() || output.stdout.len() < 8 {
            return Err("No se pudo capturar la pantalla del teléfono.".to_string());
        }
        Ok(output.stdout)
    }

    /// Turns the physical phone display panel off or on while mirroring/control stay active.
    pub fn set_screen_power(&self, serial: &str, on: bool) -> Result<(), String> {
        let mode = if on { "--screen-on" } else { "--screen-off" };
        let cmd = format!(
            "CLASSPATH=/data/local/tmp/shunt-server.jar app_process / com.shunt.Server {mode}"
        );
        self.run(&["-s", serial, "shell", &cmd]).map(|_| ())
    }

    /// Streams raw 48 kHz stereo 16-bit PCM internal audio from `shunt-server.jar --audio-pcm`.
    pub fn spawn_audio_pcm_stream(&self, serial: &str) -> Result<Child, String> {
        hidden_command(&self.adb_path)
            .args([
                "-s",
                serial,
                "exec-out",
                "CLASSPATH=/data/local/tmp/shunt-server.jar app_process / com.shunt.Server --audio-pcm",
            ])
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .map_err(|e| format!("Error iniciando stream de audio: {e}"))
    }

    /// Sets up `adb forward tcp:<local_port> localabstract:shunt_ctrl` strictly on loopback.
    pub fn forward_control_socket(&self, serial: &str, local_port: u16) -> Result<(), String> {
        let local = format!("tcp:{local_port}");
        self.run(&["-s", serial, "forward", &local, "localabstract:shunt_ctrl"])
            .map(|_| ())
    }

    /// Removes the local forwarded control port.
    pub fn remove_control_forward(&self, serial: &str, local_port: u16) {
        let local = format!("tcp:{local_port}");
        let _ = self.run(&["-s", serial, "forward", "--remove", &local]);
    }

    /// Spawns the persistent `ControlServer` process inside Android under UID `shell`.
    pub fn spawn_control_server(&self, serial: &str) -> Result<Child, String> {
        hidden_command(&self.adb_path)
            .args([
                "-s",
                serial,
                "shell",
                "CLASSPATH=/data/local/tmp/shunt-server.jar app_process / com.shunt.Server --control",
            ])
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .map_err(|e| format!("Error iniciando control server: {e}"))
    }

    fn run(&self, args: &[&str]) -> Result<String, String> {
        let output = hidden_command(&self.adb_path)
            .args(args)
            .output()
            .map_err(|e| format!("Error ejecutando adb: {e}"))?;

        let stdout = String::from_utf8_lossy(&output.stdout).to_string();
        let stderr = String::from_utf8_lossy(&output.stderr).to_string();

        if !output.status.success() {
            let msg = if stderr.trim().is_empty() {
                stdout.trim()
            } else {
                stderr.trim()
            };
            return Err(format!("adb {} falló: {msg}", args.join(" ")));
        }

        Ok(stdout)
    }
}

/// Extracts the IPv4 host part from an `IP:PORT` string.
pub fn extract_ip(addr: &str) -> Option<&str> {
    let (ip, port) = addr.split_once(':')?;
    if !ip.is_empty() && port.bytes().all(|b| b.is_ascii_digit()) {
        Some(ip)
    } else {
        None
    }
}

fn last_ip_file() -> Option<PathBuf> {
    let local = std::env::var_os("LOCALAPPDATA")?;
    Some(PathBuf::from(local).join("Shunt").join("last_device.txt"))
}

pub fn save_last_ip(ip: &str) {
    let trimmed = ip.trim();
    if trimmed.is_empty() {
        return;
    }
    if let Some(path) = last_ip_file() {
        if let Some(parent) = path.parent() {
            let _ = std::fs::create_dir_all(parent);
        }
        let _ = std::fs::write(path, trimmed);
    }
}

pub fn load_last_ip() -> Option<String> {
    let path = last_ip_file()?;
    let text = std::fs::read_to_string(path).ok()?;
    let ip = text.trim();
    if ip.is_empty() {
        None
    } else {
        Some(ip.to_string())
    }
}

/// Parses `adb mdns services` output into structured entries.
pub fn parse_mdns_services(output: &str) -> Vec<MdnsService> {
    output
        .lines()
        .map(str::trim)
        .filter(|line| !line.is_empty() && !line.starts_with("List of discovered"))
        .filter_map(|line| {
            let mut parts = line.split_whitespace();
            let instance = parts.next()?.to_string();
            let service_type = parts.next()?.to_string();
            let addr = parts.next()?.to_string();
            Some(MdnsService {
                instance,
                service_type,
                addr,
            })
        })
        .collect()
}

/// Parses `adb devices -l` output into structured `AdbDevice` records.
pub fn parse_adb_devices(output: &str) -> Vec<AdbDevice> {
    output
        .lines()
        .map(str::trim)
        .filter(|line| !line.is_empty() && !line.starts_with("List of devices"))
        .filter_map(|line| {
            let mut parts = line.split_whitespace();
            let serial = parts.next()?.to_string();
            let state = parts.next()?.to_string();
            let model = parts
                .find_map(|token| token.strip_prefix("model:"))
                .map(|m| m.replace('_', " "));
            let transport = if serial.contains(':') || serial.contains("_adb-tls-connect") {
                DeviceTransport::Wifi
            } else {
                DeviceTransport::Usb
            };
            Some(AdbDevice {
                serial,
                state,
                model,
                transport,
            })
        })
        .collect()
}

/// Parses `wm size` output such as `Physical size: 1080x2400` or `Override size: 720x1600`.
pub fn parse_wm_size(output: &str) -> Option<(u32, u32)> {
    // Prefer Override size if present since that reflects the active logical display.
    let mut physical = None;
    for line in output.lines() {
        let trimmed = line.trim();
        if let Some(dim) = trimmed.strip_prefix("Override size:") {
            return parse_dimensions(dim.trim());
        }
        if let Some(dim) = trimmed.strip_prefix("Physical size:") {
            physical = parse_dimensions(dim.trim());
        }
    }
    physical
}

fn parse_dimensions(text: &str) -> Option<(u32, u32)> {
    let (w, h) = text.split_once('x')?;
    Some((w.trim().parse().ok()?, h.trim().parse().ok()?))
}

/// Parses `SurfaceOrientation: N` (`1` or `3` = landscape).
pub fn parse_is_landscape(output: &str) -> bool {
    output
        .lines()
        .find_map(|line| {
            let (_, val) = line.split_once("SurfaceOrientation:")?;
            val.trim().parse::<u32>().ok()
        })
        .is_some_and(|orientation| orientation == 1 || orientation == 3)
}

/// Escapes shell metacharacters and spaces for Android's `input text` command.
pub fn escape_android_input_text(input: &str) -> String {
    let mut out = String::with_capacity(input.len() * 2);
    for ch in input.chars() {
        match ch {
            ' ' => out.push_str("%s"),
            '\\' | '"' | '\'' | '`' | '$' | '&' | '|' | ';' | '<' | '>' | '(' | ')' | '{' | '}'
            | '[' | ']' | '*' | '?' | '!' | '#' | '~' => {
                out.push('\\');
                out.push(ch);
            }
            '\n' | '\r' | '\t' => {}
            c if c.is_ascii() && !c.is_ascii_control() => out.push(c),
            _ => {}
        }
    }
    out
}

fn find_adb_on_windows() -> Option<PathBuf> {
    let local_app_data = std::env::var_os("LOCALAPPDATA")?;
    let local = PathBuf::from(local_app_data);

    let sdk_adb = local.join("Android").join("Sdk").join("platform-tools").join("adb.exe");
    if sdk_adb.is_file() {
        return Some(sdk_adb);
    }

    let winget_alias = local
        .join("Microsoft")
        .join("WinGet")
        .join("Links")
        .join("adb.exe");
    if winget_alias.is_file() {
        return Some(winget_alias);
    }

    let winget_packages = local.join("Microsoft").join("WinGet").join("Packages");
    if let Ok(entries) = std::fs::read_dir(winget_packages) {
        for entry in entries.flatten() {
            let name = entry.file_name();
            if name.to_string_lossy().starts_with("Google.PlatformTools") {
                let candidate = entry.path().join("platform-tools").join("adb.exe");
                if candidate.is_file() {
                    return Some(candidate);
                }
            }
        }
    }

    None
}

/// Parses the battery percentage (`0..=100`) from `adb shell dumpsys battery` output.
pub fn parse_battery_level(output: &str) -> Option<u8> {
    for raw in output.lines() {
        let line = raw.trim();
        if let Some(rest) = line.strip_prefix("level:") {
            let val = rest.trim().parse::<u8>().ok()?;
            return Some(val.min(100));
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_usb_and_wifi_adb_devices() {
        let sample = "\
List of devices attached
R5CT12345AB            device product:dm1q model:SM_S911B device:dm1q transport_id:1
192.168.1.42:41235     device product:komodo model:Pixel_9_Pro device:komodo transport_id:2
";
        let devices = parse_adb_devices(sample);
        assert_eq!(devices.len(), 2);
        assert_eq!(devices[0].transport, DeviceTransport::Usb);
        assert_eq!(devices[0].display_name(), "SM S911B");
        assert!(devices[0].is_online());
        assert_eq!(devices[1].transport, DeviceTransport::Wifi);
        assert_eq!(devices[1].display_name(), "Pixel 9 Pro");
    }

    #[test]
    fn parses_wm_size_preferring_override() {
        let sample = "Physical size: 1440x3120\nOverride size: 1080x2340\n";
        assert_eq!(parse_wm_size(sample), Some((1080, 2340)));
        assert_eq!(parse_wm_size("Physical size: 1080x2400\n"), Some((1080, 2400)));
    }

    #[test]
    fn detects_landscape_from_surface_orientation() {
        assert!(!parse_is_landscape("  SurfaceOrientation: 0\n"));
        assert!(parse_is_landscape("  SurfaceOrientation: 1\n"));
        assert!(!parse_is_landscape("  SurfaceOrientation: 2\n"));
        assert!(parse_is_landscape("  SurfaceOrientation: 3\n"));
    }

    #[test]
    fn parses_mdns_pairing_and_connect_services() {
        let sample = "\
List of discovered mdns services
adb-080203328A005265-JyaMAm\t_adb-tls-connect._tcp\t192.168.1.100:45291
shunt-9f2a\t_adb-tls-pairing._tcp\t192.168.1.100:39123
";
        let services = parse_mdns_services(sample);
        assert_eq!(services.len(), 2);
        assert_eq!(services[0].service_type, "_adb-tls-connect._tcp");
        assert_eq!(services[0].addr, "192.168.1.100:45291");
        assert_eq!(services[1].service_type, "_adb-tls-pairing._tcp");
        assert_eq!(services[1].addr, "192.168.1.100:39123");
    }

    #[test]
    fn extracts_ip_from_addr() {
        assert_eq!(extract_ip("192.168.1.100:45291"), Some("192.168.1.100"));
        assert_eq!(extract_ip("192.168.1.100:5555"), Some("192.168.1.100"));
        assert_eq!(extract_ip("invalid"), None);
    }

    #[test]
    fn parses_android_battery_level() {
        let sample = "\
Current Battery Service state:
  AC powered: false
  USB powered: true
  level: 84
  scale: 100
";
        assert_eq!(parse_battery_level(sample), Some(84));
        assert_eq!(parse_battery_level("level: 100\n"), Some(100));
        assert_eq!(parse_battery_level("scale: 100\n"), None);
    }
}
