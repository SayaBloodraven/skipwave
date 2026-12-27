//! The app's saved settings (app.json), turned into xara's options. On Linux and macOS they live in
//! ~/.config/skipwave, on Windows in %APPDATA%\skipwave (beside, never in, the command's skipwave.conf).

use std::net::{SocketAddr, TcpStream, UdpSocket};
use std::path::PathBuf;
use std::time::Duration;

use serde::{Deserialize, Serialize};

pub const MODES: [(&str, &str); 5] = [
    ("hf500", "HF 500 Hz"),
    ("hf2300", "HF 2300 Hz"),
    ("hf2750", "HF 2750 Hz"),
    ("fm-narrow", "FM narrow"),
    ("fm-wide", "FM wide"),
];

/// PTT methods xara has here. CM108/CM119 is by its /dev/hidraw* device on Linux and by its
/// USB ids on Windows and macOS. PTT by a tone (Digirig Lite) is its own tick box, `tone_ptt`.
pub const PTTS: [(&str, &str); 5] = [
    ("vox", "VOX / CAT by the client"),
    ("rts", "Serial RTS"),
    ("dtr", "Serial DTR"),
    ("cm108", "CM108 / CM119 GPIO"),
    ("rigctld", "rigctld (hamlib CAT)"),
];

/// PTT by a tone on the right channel needs WASAPI, so Windows only.
pub const TONE_PTT: bool = cfg!(windows);

/// The audio backend the app uses.
#[cfg(not(any(windows, target_os = "macos")))]
pub const AUDIO: &str = "pulse";
#[cfg(target_os = "macos")]
pub const AUDIO: &str = "coreaudio";
#[cfg(windows)]
pub const AUDIO: &str = "wasapi";

pub fn backend() -> xara::audio::Backend {
    #[cfg(not(any(windows, target_os = "macos")))]
    return xara::audio::Backend::Pulse;
    #[cfg(target_os = "macos")]
    return xara::audio::Backend::CoreAudio;
    #[cfg(windows)]
    return xara::audio::Backend::Wasapi;
}

/// Whether this build of the app can use ASIO (a Windows build made with the asio feature).
pub fn asio_built() -> bool {
    xara::audio::Backend::Asio.built()
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    pub call: String,
    pub mode: String,
    /// The capture and playback devices, as xara names them (or "default" for capture on Linux).
    pub capture: String,
    pub playback: String,
    pub radio: bool,
    /// ASIO instead of the usual audio: one ASIO device for both directions, kept apart
    /// from `capture` and `playback` so switching back finds them as they were.
    pub asio: bool,
    pub asio_device: String,
    pub ptt: String,
    pub serial: String,
    /// The CM108 / CM119 device: /dev/hidraw* on Linux, VID:PID[:GPIO] on Windows and macOS
    pub hidraw: String,
    pub rigctld: String,
    /// PTT by a tone on the right channel (Digirig Lite) instead of `ptt`
    pub tone_ptt: bool,
    /// The PTT tone's frequency, Hz
    pub tone_hz: u32,
    pub drive_db: f32,
    pub tail_ms: u32,
    pub port: u16,
    pub kiss_port: u16,
    /// Answer VarAC's VARA monitor on this port (8350), so no second VARA is needed for it.
    pub vara_monitor: bool,
    pub vara_monitor_port: u16,
    pub ui_port: u16,
    pub lan: bool,
    /// Off: no browser can open the web UI; this window's own feed stays.
    pub web_page: bool,
    pub ui_control: bool,
    pub monitor: bool,
    pub monitor_calls: String,
    pub auto_start: bool,
    /// Registered VARA speeds, for a user with a VARA licence.
    pub registered: bool,
    /// Delay in the audio path that xara does not add (SDR software, network audio).
    pub audio_latency_ms: u32,
    pub debug_log: bool,
    pub record_audio: bool,
    /// Kept across launches, so a bookmarked controlling web UI keeps working.
    pub ui_token: String,
    /// The receive level as a bar rather than a needle.
    pub bar_meter: bool,
    /// The AFC and speed figures as numbers rather than gauges.
    pub no_link_gauges: bool,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            call: String::new(),
            mode: "hf2300".into(),
            capture: String::new(),
            playback: String::new(),
            radio: false,
            asio: false,
            asio_device: String::new(),
            ptt: "vox".into(),
            serial: String::new(),
            hidraw: String::new(),
            rigctld: "127.0.0.1:4532".into(),
            tone_ptt: false,
            tone_hz: 1000,
            drive_db: -5.0,
            tail_ms: 100,
            port: 8300,
            kiss_port: 8100,
            vara_monitor: false,
            vara_monitor_port: 8350,
            ui_port: 8080,
            lan: false,
            web_page: true,
            ui_control: false,
            monitor: false,
            monitor_calls: String::new(),
            auto_start: false,
            registered: false,
            audio_latency_ms: 0,
            debug_log: false,
            record_audio: false,
            ui_token: String::new(),
            bar_meter: false,
            no_link_gauges: false,
        }
    }
}

fn home() -> PathBuf {
    std::env::var_os("HOME")
        .or_else(|| std::env::var_os("USERPROFILE"))
        .map_or_else(|| PathBuf::from("."), PathBuf::from)
}

/// Where app.json lives.
fn app_dir() -> PathBuf {
    #[cfg(windows)]
    return std::env::var_os("APPDATA")
        .map_or_else(|| home().join("AppData\\Roaming"), PathBuf::from)
        .join(xara::rename::NAME);
    #[cfg(not(windows))]
    return std::env::var_os("XDG_CONFIG_HOME")
        .map_or_else(|| home().join(".config"), PathBuf::from)
        .join(xara::rename::NAME);
}

/// Where the app keeps the web UI's settings, the debug log and recordings.
fn data_dir() -> PathBuf {
    #[cfg(windows)]
    return std::env::var_os("LOCALAPPDATA")
        .map_or_else(|| home().join("AppData\\Local"), PathBuf::from)
        .join(xara::rename::NAME)
        .join("app");
    #[cfg(not(windows))]
    return std::env::var_os("XDG_STATE_HOME")
        .map_or_else(|| home().join(".local/state"), PathBuf::from)
        .join(xara::rename::NAME);
}

/// The web UI's settings and token (private: xara warns about a directory others can write).
pub fn state_dir() -> PathBuf {
    let d = data_dir().join("state");
    if std::fs::create_dir_all(&d).is_ok() {
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let _ = std::fs::set_permissions(&d, std::fs::Permissions::from_mode(0o700));
        }
    }
    d
}

/// The debug log and recordings.
pub fn logs_dir() -> PathBuf {
    let d = data_dir().join("logs");
    let _ = std::fs::create_dir_all(&d);
    d
}

impl Settings {
    fn path() -> PathBuf {
        app_dir().join("app.json")
    }

    pub fn load() -> Self {
        // Settings from before the rename, in the xara folders, come over the first time.
        xara::rename::migrate();
        let text = std::fs::read_to_string(Self::path()).ok();
        // (Windows editors may start the file with a byte order mark)
        let parsed = text.as_deref().map(|t| serde_json::from_str::<Self>(t.trim_start_matches('\u{feff}')));
        let mut s = match parsed {
            Some(Ok(s)) => s,
            // Kept aside rather than overwritten with the defaults.
            Some(Err(_)) => {
                let _ = std::fs::rename(Self::path(), Self::path().with_extension("json.bad"));
                Self::default()
            }
            None => Self::default(),
        };
        // The tone was once a choice in the PTT list; it is a tick box now.
        if s.ptt == "tone" {
            (s.ptt, s.tone_ptt) = ("vox".into(), true);
        }
        if s.ui_token.len() < 16 {
            s.ui_token = new_token();
            let _ = s.save();
        }
        s
    }

    pub fn save(&self) -> Result<(), String> {
        std::fs::create_dir_all(app_dir()).map_err(|e| e.to_string())?;
        let text = serde_json::to_string_pretty(self).map_err(|e| e.to_string())?;
        std::fs::write(Self::path(), text).map_err(|e| e.to_string())
    }

    pub fn call_valid(&self) -> bool {
        let c = self.call.to_uppercase();
        let (base, ssid) = c.split_once('-').map_or((c.as_str(), None), |(b, s)| (b, Some(s)));
        (3..=7).contains(&base.len())
            && base.bytes().all(|b| b.is_ascii_alphanumeric())
            && ssid.is_none_or(|s| (1..=2).contains(&s.len()) && s.bytes().all(|b| b.is_ascii_digit()))
            && !c.starts_with("N0CALL")
    }

    pub fn is_hf(&self) -> bool {
        self.mode.starts_with("hf")
    }

    pub fn mode_label(&self) -> &'static str {
        MODES.iter().find(|(k, _)| *k == self.mode).map_or("HF 2300 Hz", |(_, l)| l)
    }

    /// PTT by tone is chosen, and can run: it needs the usual Windows audio.
    pub fn uses_tone_ptt(&self) -> bool {
        TONE_PTT && self.tone_ptt && !self.uses_asio()
    }

    fn ptt_option(&self) -> String {
        if self.uses_tone_ptt() {
            return format!("tone:{}", self.tone_hz);
        }
        match self.ptt.as_str() {
            "rts" | "dtr" => format!("{}:{}", self.ptt, self.serial),
            "cm108" => format!("cm108:{}", self.hidraw),
            "rigctld" => format!("rigctld:{}", self.rigctld),
            _ => "vox".into(),
        }
    }

    /// ASIO is chosen, and this build has it.
    pub fn uses_asio(&self) -> bool {
        self.asio && asio_built()
    }

    pub fn arguments(&self) -> Vec<String> {
        let bind = if self.lan { "0.0.0.0" } else { "127.0.0.1" };
        let mut a: Vec<String> = vec!["--call".into(), self.call.to_uppercase()];
        a.extend(
            match self.mode.as_str() {
                "hf500" => ["--hf", "500"],
                "hf2750" => ["--hf", "2750"],
                "fm-narrow" => ["--fm", "narrow"],
                "fm-wide" => ["--fm", "wide"],
                _ => ["--hf", "2300"],
            }
            .map(String::from),
        );
        if self.uses_asio() {
            a.extend(
                ["--audio", "asio", "--capture", &self.asio_device, "--playback", &self.asio_device].map(String::from),
            );
        } else {
            let capture = if self.capture.is_empty() { "default" } else { &self.capture };
            a.extend(["--audio", AUDIO, "--capture", capture, "--playback", &self.playback].map(String::from));
        }
        if self.radio {
            a.extend(["--radio".into(), "--ptt".into(), self.ptt_option()]);
            a.extend(["--ptt-tail-ms".into(), self.tail_ms.to_string()]);
        }
        a.extend(["--drive-db".into(), format!("{:.1}", self.drive_db)]);
        a.extend(["--addr".into(), bind.into(), "--port".into(), self.port.to_string()]);
        a.extend(["--kiss-port".into(), self.kiss_port.to_string()]);
        if self.vara_monitor && self.is_hf() {
            a.extend(["--vara-monitor-port".into(), self.vara_monitor_port.to_string()]);
        }
        let ui_bind = if self.web_page { bind } else { "127.0.0.1" };
        a.extend(["--ui-port".into(), self.ui_port.to_string(), "--ui-addr".into(), ui_bind.into()]);
        if !self.web_page {
            a.push("--ui-no-page".into());
        } else if self.ui_control {
            a.extend(["--ui-control".into(), "--ui-token".into(), self.ui_token.clone()]);
        }
        if self.monitor && self.is_hf() {
            a.push("--monitor".into());
            for c in self.monitor_calls.to_uppercase().split([' ', ',']).filter(|c| !c.is_empty()) {
                a.extend(["--monitor-call".into(), c.into()]);
            }
        }
        // Always say which: skipwave also reads skipwave.conf, and a `registered`
        // line there would otherwise win over an unticked "High Speed".
        a.push(if self.registered { "--registered" } else { "--no-registered" }.into());
        if self.audio_latency_ms > 0 {
            a.extend(["--audio-latency-ms".into(), self.audio_latency_ms.to_string()]);
        }
        if self.debug_log {
            a.extend(["--log".into(), logs_dir().join("skipwave.log").to_string_lossy().into_owned()]);
        }
        if self.record_audio {
            let stamp = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_secs());
            let f = logs_dir().join(format!("skipwave-{stamp}.flac"));
            a.extend(["--record".into(), f.to_string_lossy().into_owned()]);
        }
        a.extend(["--state-dir".into(), state_dir().to_string_lossy().into_owned()]);
        a
    }

    /// The equivalent `skipwave` command, for running it from a terminal instead.
    pub fn command_line(&self) -> String {
        std::iter::once("skipwave".to_string())
            .chain(self.arguments())
            .map(|a| if a.is_empty() || a.contains(' ') { format!("\"{a}\"") } else { a })
            .collect::<Vec<_>>()
            .join(" ")
    }

    pub fn web_url(&self) -> String {
        let token = if self.ui_control { format!("?token={}", self.ui_token) } else { String::new() };
        format!("http://127.0.0.1:{}/{token}", self.ui_port)
    }
}

fn new_token() -> String {
    // Random enough for a local UI token: std's hasher keys come from the OS's random source.
    use std::hash::{BuildHasher, Hasher};
    let mut out = String::new();
    while out.len() < 32 {
        let mut h = std::collections::hash_map::RandomState::new().build_hasher();
        h.write_usize(out.len());
        out.push_str(&format!("{:016x}", h.finish()));
    }
    out.truncate(32);
    out
}

/// True once something accepts connections on `port` on this PC.
pub fn port_open(port: u16) -> bool {
    let addr = SocketAddr::from(([127, 0, 0, 1], port));
    TcpStream::connect_timeout(&addr, Duration::from_millis(200)).is_ok()
}

/// This PC's address on the local network, for clients elsewhere (no packet is sent).
pub fn local_addresses() -> Vec<String> {
    UdpSocket::bind("0.0.0.0:0")
        .and_then(|s| {
            s.connect("192.0.2.1:9")?;
            s.local_addr()
        })
        .map(|a| vec![a.ip().to_string()])
        .unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn call_signs() {
        let ok = |c: &str| Settings { call: c.into(), ..Default::default() }.call_valid();
        assert!(ok("NR5P") && ok("w5tst-1") && ok("K1ABC-15"));
        assert!(!ok("") && !ok("AB") && !ok("N0CALL") && !ok("K1ABC-") && !ok("K1ABC-123") && !ok("K1 ABC"));
    }

    /// With ASIO ticked, one ASIO device carries both directions; the usual devices are kept
    /// for when it is unticked. A build without ASIO ignores the tick.
    #[test]
    fn asio_sends_one_device_both_ways() {
        let s = Settings {
            capture: "VBMatrix Out 1".into(),
            playback: "VBMatrix In 1".into(),
            asio: true,
            asio_device: "VASIO-64B".into(),
            ..Settings::default()
        };
        let a = s.arguments();
        let has = |pair: [&str; 2]| a.windows(2).any(|w| w[0] == pair[0] && w[1] == pair[1]);
        if asio_built() {
            assert!(has(["--audio", "asio"]) && has(["--capture", "VASIO-64B"]) && has(["--playback", "VASIO-64B"]));
        } else {
            assert!(has(["--audio", AUDIO]) && has(["--capture", "VBMatrix Out 1"]), "{a:?}");
        }
        let off = Settings { asio: false, ..s }.arguments();
        let has = |pair: [&str; 2]| off.windows(2).any(|w| w[0] == pair[0] && w[1] == pair[1]);
        assert!(
            has(["--audio", AUDIO]) && has(["--capture", "VBMatrix Out 1"]) && has(["--playback", "VBMatrix In 1"])
        );
    }

    /// Without the web page the window's feed stays, on this computer only and with no token.
    #[test]
    fn the_web_page_can_be_off() {
        let s = Settings { lan: true, ui_control: true, ui_token: "token-1234".into(), ..Default::default() };
        let has = |a: &[String], x: &str| a.iter().any(|y| y == x);
        let addr = |a: &[String]| a[a.iter().position(|x| x == "--ui-addr").unwrap() + 1].clone();
        let on = s.arguments();
        assert!(!has(&on, "--ui-no-page") && has(&on, "--ui-control") && addr(&on) == "0.0.0.0");
        let off = Settings { web_page: false, ..s }.arguments();
        assert!(has(&off, "--ui-no-page") && has(&off, "--ui-port") && addr(&off) == "127.0.0.1");
        assert!(!has(&off, "--ui-control") && !has(&off, "--ui-token"));
        assert!(serde_json::from_str::<Settings>("{}").unwrap().web_page, "on for settings saved before it");
    }

    #[test]
    fn arguments_carry_the_settings() {
        let s = Settings {
            call: "nr5p".into(),
            capture: "USB Audio CODEC".into(),
            playback: "USB Audio CODEC".into(),
            radio: true,
            ptt: "rts".into(),
            serial: "/dev/ttyUSB1".into(),
            ..Default::default()
        };
        let a = s.arguments();
        let has = |pair: [&str; 2]| a.windows(2).any(|w| w[0] == pair[0] && w[1] == pair[1]);
        assert!(has(["--call", "NR5P"]) && has(["--hf", "2300"]) && has(["--audio", AUDIO]));
        assert!(has(["--ptt", "rts:/dev/ttyUSB1"]) && has(["--port", "8300"]) && has(["--addr", "127.0.0.1"]));
        let cm = Settings { ptt: "cm108".into(), hidraw: "/dev/hidraw0".into(), ..s.clone() };
        assert!(cm.arguments().windows(2).any(|w| w[0] == "--ptt" && w[1] == "cm108:/dev/hidraw0"));
        let tone = Settings { tone_ptt: true, ..s.clone() };
        let toned = |s: &Settings| s.arguments().windows(2).any(|w| w[0] == "--ptt" && w[1] == "tone:1000");
        assert_eq!(toned(&tone), TONE_PTT);
        // The tone needs the usual Windows audio: with ASIO the PTT list's choice applies.
        let asio = Settings { asio: true, asio_device: "VASIO".into(), ..tone.clone() };
        assert_eq!(toned(&asio), TONE_PTT && !asio_built());
    }
}
