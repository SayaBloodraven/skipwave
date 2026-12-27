//! Skipwave with a window, for Windows, Linux and macOS: the modem (crates/xara, through xara-ffi), its
//! settings, live status, received text and log. After the NR5P fork's Linux app.
//!
//! Tabs: Modem (live status, settings, start/stop), Web UI, Received and Log. Closing the
//! window stops the modem (releasing PTT first) and quits.

// No console window behind the app on Windows.
#![cfg_attr(windows, windows_subsystem = "windows")]

#[cfg(target_os = "linux")]
mod desktop;
mod icon;
mod settings;
mod status;

/// The applications menu entry and open-at-login are Linux's XDG desktop files. Elsewhere the
/// app is started as any other program.
#[cfg(not(target_os = "linux"))]
mod desktop {
    pub const AVAILABLE: bool = false;
    pub fn install() {}
    pub fn login_item() -> bool {
        false
    }
    pub fn set_login_item(_on: bool) {}
}

use std::collections::VecDeque;
use std::ops::RangeInclusive;
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use eframe::egui::{self, Color32, RichText};
use settings::{MODES, PTTS, Settings};
use status::{Feed, Latest, Mark};

const LOG_LINES: usize = 5000;
const RECEIVED_LIMIT: usize = 500_000;

/// The modem and what it has said, shared by the window and its background tick.
struct Modem {
    handle: Option<xara_ffi::XaraModem>,
    status: String,
    log: VecDeque<String>,
    received: String,
}

impl Modem {
    fn running(&self) -> bool {
        self.handle.is_some()
    }

    fn start(&mut self, s: &Settings) {
        if self.handle.is_some() {
            return;
        }
        if !s.call_valid() {
            self.status = "Set your call sign first.".into();
            return;
        }
        if s.playback.is_empty() {
            self.status = "Choose the audio out first.".into();
            return;
        }
        if settings::port_open(s.port) {
            self.status = format!("Port {} is already in use (is VARA or another modem running?)", s.port);
            return;
        }
        if let Some(what) = devices_missing(s) {
            self.status = what;
            return;
        }
        status::PORT.store(s.ui_port, std::sync::atomic::Ordering::Relaxed);
        let args = s.arguments();
        match xara_ffi::start(args) {
            Some(m) => {
                self.handle = Some(m);
                self.status = format!("Running {} as {}", s.mode_label(), s.call.to_uppercase());
            }
            None => self.status = "The modem is already running.".into(),
        }
    }

    /// Stops the modem and waits for it: it releases PTT and closes its ports first.
    fn stop(&mut self) {
        let Some(m) = self.handle.take() else { return };
        let code = m.stop();
        self.drain();
        self.status =
            if code == 0 { "Stopped".into() } else { format!("Stopped (exit {code}): {}", self.last_error()) };
    }

    fn last_error(&self) -> String {
        self.log.iter().rev().find_map(|l| l.strip_prefix("skipwave: ")).unwrap_or("see Log").to_string()
    }

    /// Takes in the modem's log and received text, and notices it stopping on its own.
    fn drain(&mut self) {
        while let Some(line) = xara_ffi::next_log() {
            if self.log.len() == LOG_LINES {
                self.log.pop_front();
            }
            self.log.push_back(line);
        }
        while let Some(piece) = xara_ffi::next_received() {
            self.received.push_str(&piece);
        }
        if self.received.len() > RECEIVED_LIMIT {
            let mut cut = self.received.len() - RECEIVED_LIMIT;
            while !self.received.is_char_boundary(cut) {
                cut += 1;
            }
            self.received.drain(..cut);
        }
        if self.handle.as_ref().is_some_and(|m| !m.running()) {
            let code = self.handle.take().map_or(0, |m| m.stop());
            self.status = format!("Stopped (exit {code}): {}", self.last_error());
            let line = format!("skipwave-app: the modem stopped by itself (exit {code}): {}", self.last_error());
            log_line(self, line);
        }
    }
}

/// What to say when a saved audio device isn't on this computer now; None when all are there, or
/// when the devices can't be listed (the modem then says what is wrong).
fn devices_missing(s: &Settings) -> Option<String> {
    let names = |v: Vec<(String, String)>| v.into_iter().map(|(n, _)| n).collect::<Vec<_>>();
    if s.uses_asio() {
        let (devs, _) = xara::audio::list(xara::audio::Backend::Asio).ok()?;
        return missing("ASIO device", &s.asio_device, &names(devs));
    }
    let (ins, outs) = xara::audio::list(settings::backend()).ok()?;
    missing("audio out", &s.playback, &names(outs)).or_else(|| missing("audio in", &s.capture, &names(ins)))
}

/// Another device is never taken instead of a missing one: a transmission meant for the radio
/// would go to the speakers or a stream, or the computer's own sounds on the air.
fn missing(what: &str, name: &str, there: &[String]) -> Option<String> {
    let low = name.to_lowercase();
    // (part of a name will do, as it does for the modem)
    let found = low.is_empty() || low == "default" || there.iter().any(|n| n.to_lowercase().contains(&low));
    (!found).then(|| {
        format!("Not started: the {what}, {name}, isn't connected. Plug it in, or choose another in Settings.")
    })
}

type Shared = Arc<Mutex<Modem>>;

/// How long the program that started the app may stay disconnected before the app closes: a
/// client reconnecting (or opening its two ports one after the other) is not letting go.
/// Short: VarAC closes VARA while it is still disconnecting, and reports its KISS connection
/// breaking ("Unable to read data from KISS stream") if the modem goes only after that.
const LET_GO_AFTER: Duration = Duration::from_millis(500);
/// How long an app started by another program keeps trying to start the modem while the port
/// is taken: by the app that program just let go of, which closes [`LET_GO_AFTER`] later.
const RETRY_START_FOR: Duration = Duration::from_secs(15);

/// Follows the program that started the app (VarAC): it lets go of the modem, as with
/// "Disconnect modem", when its connections close and stay closed.
struct Follow {
    name: String,
    connected: bool,
    empty_since: Option<std::time::Instant>,
}

impl Follow {
    fn new(name: String) -> Self {
        Self { name, connected: false, empty_since: None }
    }

    /// True once, when a client that had connected has been gone for [`LET_GO_AFTER`].
    fn let_go(&mut self, running: bool, connections: usize) -> bool {
        self.let_go_at(running, connections, std::time::Instant::now())
    }

    fn let_go_at(&mut self, running: bool, connections: usize, now: std::time::Instant) -> bool {
        if !running || connections > 0 {
            // (the modem stopped by hand starts afresh: nothing to let go of yet)
            self.connected = running;
            self.empty_since = None;
            return false;
        }
        if !self.connected {
            return false;
        }
        now.duration_since(*self.empty_since.get_or_insert(now)) >= LET_GO_AFTER
    }
}

/// The window's icon: with its waves while the modem runs, a bare mast when it is stopped.
fn window_icon(on: bool) -> egui::IconData {
    let size = 64;
    egui::IconData { rgba: icon::icon_rgba(size, on), width: size, height: size }
}

/// Puts a line in the modem's log file (when it has one) as well as the Log tab.
fn log_line(modem: &mut Modem, line: String) {
    xara::log::line(false, format_args!("{line}"));
    modem.log.push_back(line);
}

/// Whether the reason for closing is in the log already, so quitting does not add a second.
static CLOSING_NOTED: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// Stops the modem (PTT released, ports closed) and closes the window, saying why in the log.
fn close(ctx: &egui::Context, modem: &Shared, why: &str) {
    CLOSING_NOTED.store(true, std::sync::atomic::Ordering::SeqCst);
    let mut m = lock(modem);
    log_line(&mut m, format!("skipwave-app: closing: {why}"));
    m.stop();
    drop(m);
    ctx.send_viewport_cmd(egui::ViewportCommand::Close);
    ctx.request_repaint();
}

fn lock(m: &Shared) -> std::sync::MutexGuard<'_, Modem> {
    m.lock().unwrap_or_else(PoisonError::into_inner)
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Tab {
    Modem,
    Monitor,
    Received,
    Log,
    Settings,
}

struct App {
    modem: Shared,
    settings: Arc<Mutex<Settings>>,
    tab: Tab,
    inputs: Vec<(String, String)>,
    outputs: Vec<(String, String)>,
    /// The outputs xara plays into without radio mode: virtual devices (a PipeWire null sink,
    /// a virtual cable), never a sound card that could reach a transmitter.
    virtual_outs: Vec<String>,
    /// The ASIO devices (drivers), when this build has ASIO, and those usable without radio
    /// mode (VB-Audio's virtual ones).
    asio_devices: Vec<(String, String)>,
    asio_virtual: Vec<String>,
    /// The TX drive slider's value while it is held, and the last value sent to the modem.
    drive_held: std::cell::Cell<Option<f32>>,
    drive_sent: std::cell::Cell<Option<f32>>,
    serial_ports: Vec<String>,
    hidraw: Vec<String>,
    login_item: bool,
    status: Latest,
    /// The waterfall, S/N history, constellation and monitor, from the same feed
    feed: Feed,
    /// The waterfall's texture and the row count it was made at
    wf_texture: Option<(u64, egui::TextureHandle)>,
    /// The monitor shows every frame, not only links, CQs and beacons
    monitor_all: bool,
    /// The window's size and place as last saved while it was not minimized
    window: Option<String>,
}

impl App {
    fn new(cc: &eframe::CreationContext<'_>, start: bool) -> Self {
        let settings = Arc::new(Mutex::new(Settings::load()));
        let modem: Shared = Arc::new(Mutex::new(Modem {
            handle: None,
            status: "Stopped".into(),
            log: VecDeque::new(),
            received: String::new(),
        }));
        let status: Latest = Arc::new(Mutex::new(None));
        let feed: Feed = Arc::new(Mutex::new(status::Live::default()));
        {
            // The port first: the reader stays with the modem it finds, and at the default port
            // that can be another Skipwave.
            let port = settings.lock().unwrap_or_else(PoisonError::into_inner).ui_port;
            status::PORT.store(port, std::sync::atomic::Ordering::Relaxed);
            let ctx = cc.egui_ctx.clone();
            status::spawn(status.clone(), feed.clone(), move || ctx.request_repaint());
        }
        let mut app = Self {
            modem,
            settings,
            tab: Tab::Modem,
            inputs: Vec::new(),
            outputs: Vec::new(),
            virtual_outs: Vec::new(),
            asio_devices: Vec::new(),
            asio_virtual: Vec::new(),
            drive_held: std::cell::Cell::new(None),
            drive_sent: std::cell::Cell::new(None),
            serial_ports: Vec::new(),
            hidraw: Vec::new(),
            login_item: desktop::login_item(),
            status,
            feed,
            wf_texture: None,
            monitor_all: false,
            window: cc.storage.and_then(|s| s.get_string(WINDOW_KEY)),
        };
        if app.window.take_if(|w| !window_usable(w)).is_some() {
            cc.egui_ctx.send_viewport_cmd(egui::ViewportCommand::InnerSize(WINDOW_SIZE.into()));
        }
        app.refresh_devices();
        app.pick_default_devices();
        let s = app.settings.lock().unwrap_or_else(PoisonError::into_inner).clone();
        if !s.call_valid() {
            app.tab = Tab::Settings; // first run: nothing to start until there is a call sign
        }
        if start || s.auto_start {
            lock(&app.modem).start(&s);
        }
        // Started by VarAC (or another program): close with it, and when it lets go of the
        // modem ("Disconnect modem"), as VARA does.
        #[cfg(windows)]
        let starter = {
            let (ctx, modem) = (cc.egui_ctx.clone(), app.modem.clone());
            let watched = xara::parent::watch(move || close(&ctx, &modem, "the program that started it quit"));
            xara_ffi::set_kiss_follows_host(watched.is_some());
            if let Some(name) = &watched {
                lock(&app.modem).log.push_back(format!(
                    "skipwave-app: started by {name}; closes when it does, or when it disconnects from the modem"
                ));
            }
            watched
        };
        #[cfg(not(windows))]
        let starter: Option<String> = None;
        // Keep the log drained while the window isn't drawing (covered or minimized).
        let (ctx, modem) = (cc.egui_ctx.clone(), app.modem.clone());
        std::thread::Builder::new()
            .name("app-tick".into())
            .spawn(move || {
                // VarAC may start a new app while the one it let go of still holds the port
                // (it closes LET_GO_AFTER later): keep trying for a while, not just once.
                let mut retry = (starter.is_some() && (start || s.auto_start))
                    .then(|| (s, std::time::Instant::now() + RETRY_START_FOR));
                let mut follow = starter.map(Follow::new);
                let mut tick = 0u32;
                let mut icon_on = true; // (as main sets it)
                loop {
                    std::thread::sleep(Duration::from_millis(250));
                    tick = tick.wrapping_add(1);
                    let mut m = lock(&modem);
                    m.drain();
                    if let Some((s, until)) = &retry {
                        if m.running() || std::time::Instant::now() > *until {
                            retry = None;
                        } else if tick % 4 == 0 && settings::port_open(s.port) {
                            m.status = format!("Waiting for port {} to come free…", s.port);
                        } else if tick % 4 == 0 {
                            m.start(s);
                        }
                    }
                    let running = m.running();
                    // The window's and taskbar's icon: its waves while the modem runs.
                    if running != icon_on {
                        icon_on = running;
                        ctx.send_viewport_cmd(egui::ViewportCommand::Icon(Some(Arc::new(window_icon(running)))));
                    }
                    let gone = follow.as_mut().is_some_and(|f| f.let_go(running, xara_ffi::host_connections()));
                    if let Some(f) = follow.take_if(|_| gone) {
                        drop(m);
                        close(&ctx, &modem, &format!("{} disconnected from the modem", f.name));
                    } else {
                        drop(m);
                    }
                    ctx.request_repaint();
                }
            })
            .ok();
        app
    }

    fn refresh_devices(&mut self) {
        let b = settings::backend();
        match xara::audio::list(b) {
            Ok((i, o)) => {
                // (a description reads better than a device name; keep the name when there is none)
                let named = |v: Vec<(String, String)>| {
                    v.into_iter()
                        .map(|(n, d)| {
                            let d = if d.is_empty() { n.clone() } else { d };
                            (n, d)
                        })
                        .collect()
                };
                self.inputs = named(i);
                self.outputs = named(o);
                // xara's own rule for playing without --radio.
                self.virtual_outs = self
                    .outputs
                    .iter()
                    .filter(|(n, _)| xara::audio::check_playback(b, n, false).is_ok())
                    .map(|(n, _)| n.clone())
                    .collect();
            }
            Err(e) => lock(&self.modem).status = format!("Can't list audio devices: {e}"),
        }
        if settings::asio_built() {
            let asio = xara::audio::Backend::Asio;
            // Names only, read from the registry: no driver is loaded to list them.
            self.asio_devices = xara::audio::list(asio).map(|l| l.0).unwrap_or_default();
            self.asio_virtual = self
                .asio_devices
                .iter()
                .filter(|(n, _)| xara::audio::check_playback(asio, n, false).is_ok())
                .map(|(n, _)| n.clone())
                .collect();
        }
        self.serial_ports = serial_ports();
        self.hidraw = hid_devices();
    }

    /// Without radio mode xara only plays into a virtual device, so that is all it offers.
    fn offered_outputs(&self, radio: bool) -> Vec<(String, String)> {
        self.outputs.iter().filter(|(n, _)| radio || self.virtual_outs.contains(n)).cloned().collect()
    }

    /// The first time only: a saved device that is missing stays chosen (see [`missing`]).
    fn pick_default_devices(&mut self) {
        let mut s = self.settings.lock().unwrap_or_else(PoisonError::into_inner);
        let outs = self.offered_outputs(s.radio);
        if s.capture.is_empty() {
            // A virtual cable's output is the usual partner of a virtual playback device.
            s.capture = self
                .inputs
                .iter()
                .find(|(n, _)| {
                    n.ends_with(".monitor") && self.virtual_outs.iter().any(|v| v == n.trim_end_matches(".monitor"))
                })
                .or(self.inputs.first())
                .map_or("default".into(), |(n, _)| n.clone());
        }
        if s.playback.is_empty() {
            s.playback = outs.first().map(|(n, _)| n.clone()).unwrap_or_default();
        }
    }

    fn modem_tab(&mut self, ui: &mut egui::Ui) {
        let running = lock(&self.modem).running();
        let s = self.settings.lock().unwrap_or_else(PoisonError::into_inner).clone();
        let status = match self.live_bw() {
            // The host program (VarAC's BW500, say) can change the bandwidth the modem started with.
            Some(bw) if running && s.mode.starts_with("hf") => {
                format!("Running HF {bw} Hz as {}", s.call.to_uppercase())
            }
            _ => lock(&self.modem).status.clone(),
        };

        egui::ScrollArea::vertical().auto_shrink(false).show(ui, |ui| {
            ui.group(|ui| {
                ui.set_width(ui.available_width());
                ui.horizontal(|ui| {
                    let color = if running { Color32::from_rgb(60, 180, 75) } else { Color32::GRAY };
                    let (rect, _) = ui.allocate_exact_size(egui::vec2(12.0, 12.0), egui::Sense::hover());
                    ui.painter().circle_filled(rect.center(), 6.0, color);
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        let label = if running { "Stop" } else { "Start" };
                        let ok = running || s.call_valid();
                        let b = egui::Button::new(RichText::new(label).size(16.0)).min_size(egui::vec2(90.0, 30.0));
                        if ui.add_enabled(ok, b).clicked() {
                            let mut m = lock(&self.modem);
                            if running { m.stop() } else { m.start(&s) }
                        }
                        // In what is left of the row: a long one wraps, clear of the button.
                        ui.with_layout(egui::Layout::left_to_right(egui::Align::Min), |ui| {
                            ui.add(egui::Label::new(RichText::new(&status).size(15.0)).wrap());
                        });
                    });
                });
                if running {
                    self.status_panel(ui);
                    ui.horizontal(|ui| {
                        ui.label(
                            RichText::new(format!(
                                "VARA command {}, data {}, KISS {}, web UI {}",
                                s.port,
                                s.port + 1,
                                s.kiss_port,
                                if s.web_page { s.ui_port.to_string() } else { "off".into() }
                            ))
                            .weak(),
                        );
                        if s.web_page && ui.link("Open the web UI").on_hover_text("The same, in your browser").clicked()
                        {
                            let _ = open::that(s.web_url());
                        }
                    });
                } else {
                    ui.horizontal(|ui| {
                        ui.label(RichText::new("Call sign, audio, PTT and ports are in").weak());
                        if ui.link("Settings").clicked() {
                            self.tab = Tab::Settings;
                        }
                    });
                }
            });
            if running && self.live() {
                self.waterfall(ui);
                ui.add_space(6.0);
                ui.horizontal_top(|ui| {
                    let cst = 170.0;
                    let chart = (ui.available_width() - cst - 24.0).max(200.0);
                    ui.vertical(|ui| {
                        ui.set_width(chart);
                        ui.label(RichText::new("S/N history · last 5 min").strong());
                        self.sn_chart(ui, chart);
                    });
                    ui.vertical(|ui| self.constellation(ui, cst));
                });
            }
        });
    }

    /// The modem's status is coming in.
    fn live(&self) -> bool {
        let latest = self.status.lock().unwrap_or_else(PoisonError::into_inner);
        latest.as_ref().is_some_and(|(t, _)| t.elapsed() < Duration::from_secs(5))
    }

    /// The waterfall, newest at the top, with the passband marked, moved to where the station
    /// being received is, and a frequency scale.
    fn waterfall(&mut self, ui: &mut egui::Ui) {
        let feed = self.feed.clone();
        let live = feed.lock().unwrap_or_else(PoisonError::into_inner);
        let width = live.rows.front().map_or(0, Vec::len);
        let stale = self.wf_texture.as_ref().is_none_or(|(seen, _)| *seen != live.rows_seen);
        if width > 0 && stale {
            let mut rgb = Vec::with_capacity(width * status::WF_ROWS * 3);
            for y in 0..status::WF_ROWS {
                match live.rows.get(y) {
                    Some(r) if r.len() == width => rgb.extend(r.iter().flatten()),
                    _ => rgb.extend(std::iter::repeat_n(0u8, width * 3)),
                }
            }
            let img = egui::ColorImage::from_rgb([width, status::WF_ROWS], &rgb);
            match &mut self.wf_texture {
                Some((seen, t)) => {
                    t.set(img, egui::TextureOptions::LINEAR);
                    *seen = live.rows_seen;
                }
                None => {
                    let t = ui.ctx().load_texture("waterfall", img, egui::TextureOptions::LINEAR);
                    self.wf_texture = Some((live.rows_seen, t));
                }
            }
        }
        ui.add_space(6.0);
        ui.label(RichText::new("Waterfall").strong());
        let (rect, resp) = ui.allocate_exact_size(egui::vec2(ui.available_width(), 170.0), egui::Sense::hover());
        let p = ui.painter_at(rect);
        p.rect_filled(rect, 2.0, Color32::BLACK);
        if let Some((_, t)) = self.wf_texture.as_ref().filter(|_| width > 0) {
            let uv = egui::Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(1.0, 1.0));
            p.image(t.id(), rect, uv, Color32::WHITE);
        } else {
            p.text(
                rect.center(),
                egui::Align2::CENTER_CENTER,
                "Waiting for audio…",
                egui::FontId::proportional(13.0),
                Color32::GRAY,
            );
        }
        let span = live.span;
        if span <= 0.0 {
            return;
        }
        let x = |hz: f64| rect.left() + rect.width() * (hz / span).clamp(0.0, 1.0) as f32;
        let band = Color32::from_rgb(90, 160, 255);
        band_lines(&p, rect, span, &live.marks, Mark { offset: None, ..live.mark() });
        if let Some(pos) = resp.hover_pos() {
            let hz = f64::from((pos.x - rect.left()) / rect.width()) * span;
            p.line_segment(
                [egui::pos2(pos.x, rect.top()), egui::pos2(pos.x, rect.bottom())],
                (1.0, Color32::from_white_alpha(90)),
            );
            p.text(
                egui::pos2(pos.x + 4.0, rect.top() + 2.0),
                egui::Align2::LEFT_TOP,
                format!("{hz:.0} Hz"),
                egui::FontId::monospace(12.0),
                Color32::WHITE,
            );
        }
        // The scale: a tick every 250 or 500 Hz, labelled every 500 or 1000
        let (axis, _) = ui.allocate_exact_size(egui::vec2(rect.width(), 20.0), egui::Sense::hover());
        let p = ui.painter_at(axis.expand2(egui::vec2(0.0, 0.0)));
        let dim = ui.visuals().weak_text_color();
        if let Some((lo, hi)) = live.passband {
            p.rect_filled(
                egui::Rect::from_x_y_ranges(x(lo)..=x(hi), axis.top()..=axis.top() + 4.0),
                0.0,
                band.gamma_multiply(0.45),
            );
        }
        let step = if span > 4000.0 { 1000.0 } else { 500.0 };
        let mut f = 0.0;
        while f <= span + 0.1 {
            let major = (f % step).abs() < 0.1;
            let fx = x(f).round() + 0.5;
            p.line_segment(
                [egui::pos2(fx, axis.top()), egui::pos2(fx, axis.top() + if major { 7.0 } else { 4.0 })],
                (1.0, dim),
            );
            if major {
                let align = if f == 0.0 {
                    egui::Align2::LEFT_TOP
                } else if f >= span {
                    egui::Align2::RIGHT_TOP
                } else {
                    egui::Align2::CENTER_TOP
                };
                p.text(
                    egui::pos2(fx, axis.top() + 8.0),
                    align,
                    format!("{f:.0}"),
                    egui::FontId::proportional(11.0),
                    dim,
                );
            }
            f += step / 2.0;
        }
    }

    /// The S/N of each frame received over the last five minutes, as the web UI draws it.
    fn sn_chart(&self, ui: &mut egui::Ui, width: f32) {
        let live = self.feed.lock().unwrap_or_else(PoisonError::into_inner);
        let (rect, _) = ui.allocate_exact_size(egui::vec2(width, 150.0), egui::Sense::hover());
        let p = ui.painter_at(rect);
        p.rect_filled(rect, 2.0, ui.visuals().extreme_bg_color);
        let (dim, grid, accent) = (
            ui.visuals().weak_text_color(),
            ui.visuals().widgets.noninteractive.bg_stroke.color,
            Color32::from_rgb(90, 160, 255),
        );
        let lo = live.sn.iter().map(|(_, v)| (v / 10.0).floor() * 10.0).fold(-10.0_f64, f64::min);
        let hi = live.sn.iter().map(|(_, v)| (v / 10.0).ceil() * 10.0).fold(30.0_f64, f64::max);
        let (left, top, bottom) = (rect.left() + 30.0, rect.top() + 6.0, rect.bottom() - 4.0);
        let x = |ts: f64| left + (rect.right() - 4.0 - left) * (1.0 - ((live.now - ts) / status::SN_WINDOW) as f32);
        let y = |v: f64| bottom - (bottom - top) * ((v - lo) / (hi - lo)) as f32;
        let mut v = lo;
        while v <= hi {
            p.line_segment([egui::pos2(left, y(v)), egui::pos2(rect.right(), y(v))], (1.0, grid));
            p.text(
                egui::pos2(rect.left() + 2.0, y(v)),
                egui::Align2::LEFT_CENTER,
                format!("{v:.0}"),
                egui::FontId::proportional(11.0),
                dim,
            );
            v += 10.0;
        }
        let pts: Vec<egui::Pos2> = live.sn.iter().map(|(t, v)| egui::pos2(x(*t), y(*v))).collect();
        if pts.len() > 1 {
            p.add(egui::Shape::line(pts.clone(), (1.5, accent)));
        }
        for q in pts {
            p.circle_filled(q, 2.5, accent);
        }
        if live.sn.is_empty() {
            p.text(
                rect.center(),
                egui::Align2::CENTER_CENTER,
                "No frames received yet",
                egui::FontId::proportional(12.0),
                dim,
            );
        }
    }

    /// The last data frame's symbols, drawn as VARA does: two bands for FSK, two blobs on a
    /// diagonal for BPSK, four squares for QPSK, a grid for QAM; coloured by the frame's S/N.
    fn constellation(&self, ui: &mut egui::Ui, size: f32) {
        let live = self.feed.lock().unwrap_or_else(PoisonError::into_inner);
        let c = live.constellation.as_ref();
        ui.label(RichText::new("Constellation").strong());
        let (rect, resp) = ui.allocate_exact_size(egui::vec2(size, size), egui::Sense::hover());
        let p = ui.painter_at(rect);
        p.rect_filled(rect, 2.0, ui.visuals().extreme_bg_color);
        let shape = c.map_or("grid", |c| c.shape.as_str());
        let line = (1.0, Color32::from_rgb(90, 160, 255).gamma_multiply(0.6));
        let (w, h, o) = (rect.width(), rect.height(), rect.min);
        if shape == "pair" {
            p.line_segment([egui::pos2(o.x, o.y + h), egui::pos2(o.x + w, o.y)], line);
        } else {
            p.line_segment([egui::pos2(o.x, rect.center().y), egui::pos2(o.x + w, rect.center().y)], line);
        }
        if shape == "grid" {
            p.line_segment([egui::pos2(rect.center().x, o.y), egui::pos2(rect.center().x, o.y + h)], line);
        }
        let Some(c) = c else {
            ui.label(RichText::new("No data frame yet").weak().size(11.0));
            return;
        };
        let colour = match c.sn {
            None if c.ok => Color32::from_rgb(60, 180, 75),
            None => Color32::from_rgb(210, 60, 60),
            Some(sn) if sn >= -10.0 => Color32::from_rgb(60, 180, 75),
            Some(sn) if sn >= -16.0 => Color32::from_rgb(220, 190, 40),
            Some(_) => Color32::from_rgb(210, 60, 60),
        };
        const RANGE: f32 = 1.5;
        let (sx, sy) = (if shape == "bands" { w / 2.0 * 0.96 } else { w / (2.0 * RANGE) }, h / (2.0 * RANGE));
        let r = std::f32::consts::FRAC_1_SQRT_2 / 100.0;
        for &(px, py) in &c.points {
            let (px, py) = if shape == "pair" { ((px + py) * r, (py - px) * r) } else { (px / 100.0, py / 100.0) };
            let q = egui::pos2(rect.center().x + px * sx, rect.center().y - py * sy);
            p.rect_filled(egui::Rect::from_center_size(q, egui::vec2(2.5, 2.5)), 0.0, colour);
        }
        let sn = c.sn.map_or(String::new(), |v| format!(" · SN {v:+.1}"));
        let from = if c.from.is_empty() { String::new() } else { format!("{} · ", c.from) };
        let text = format!("{from}{}{sn}", if c.ok { "decoded" } else { "failed" });
        resp.on_hover_text("The symbols of the last data frame received, coloured by its S/N: green, yellow, red");
        ui.label(RichText::new(text).weak().size(11.0));
    }

    /// The built-in monitor: the stations heard, and their frames.
    fn monitor_tab(&mut self, ui: &mut egui::Ui) {
        let running = lock(&self.modem).running();
        let feed = self.feed.clone();
        let live = feed.lock().unwrap_or_else(PoisonError::into_inner);
        let Some(heard) = live.heard.as_ref().filter(|_| running && self.live()) else {
            ui.vertical_centered(|ui| {
                ui.add_space(60.0);
                if running {
                    ui.heading("The monitor is off");
                    ui.label("Other stations' links, CQs and beacons show here with the built-in monitor on.");
                } else {
                    ui.heading("Modem stopped");
                    ui.label("Start the modem to hear other stations.");
                }
                ui.horizontal(|ui| {
                    ui.label(RichText::new("Turn it on with \"Show other stations' traffic\" in").weak());
                    if ui.link("Settings").clicked() {
                        self.tab = Tab::Settings;
                    }
                });
            });
            return;
        };
        // The modem's clock as UTC (its log's times are UTC too)
        let offset = live.utc_offset.unwrap_or(0.0);
        let utc = |ts: f64| {
            let t = (ts + offset).max(0.0) as u64 % 86_400;
            format!("{:02}:{:02}:{:02}", t / 3600, t / 60 % 60, t % 60)
        };
        ui.label(RichText::new("Stations heard").strong());
        if heard.is_empty() {
            note(ui, "Nobody yet: other stations' links, CQs and beacons show here.");
        } else {
            egui::ScrollArea::vertical().id_salt("heard").max_height(200.0).show(ui, |ui| {
                egui::Grid::new("heard").striped(true).num_columns(4).spacing([24.0, 3.0]).show(ui, |ui| {
                    for h in ["Station", "As", "Last (UTC)", "Frames"] {
                        ui.label(RichText::new(h).weak());
                    }
                    ui.end_row();
                    for h in heard {
                        ui.label(RichText::new(&h.name).monospace());
                        let bw = if h.bw.is_empty() { String::new() } else { format!(" {}", h.bw) };
                        ui.label(format!("{}{bw}", h.kinds.join(", ")));
                        ui.label(RichText::new(utc(h.last)).monospace());
                        ui.label(RichText::new(h.count.to_string()).monospace());
                        ui.end_row();
                    }
                });
            });
        }
        ui.add_space(8.0);
        ui.horizontal(|ui| {
            ui.label(RichText::new("Frames").strong());
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                egui::ComboBox::from_id_salt("monitor-detail")
                    .selected_text(if self.monitor_all { "Every frame" } else { "Links, CQs, beacons" })
                    .show_ui(ui, |ui| {
                        ui.selectable_value(&mut self.monitor_all, false, "Links, CQs, beacons");
                        ui.selectable_value(&mut self.monitor_all, true, "Every frame");
                    });
            });
        });
        ui.separator();
        egui::ScrollArea::vertical().id_salt("mlog").stick_to_bottom(true).auto_shrink(false).show(ui, |ui| {
            for m in live.monitor.iter().filter(|m| self.monitor_all || m.event) {
                let line = format!("{}  {:>4}  {}", utc(m.ts), m.bw, m.text);
                let mut t = RichText::new(line).monospace().size(12.0);
                if !m.event {
                    t = t.weak();
                }
                ui.add(egui::Label::new(t).selectable(true));
            }
        });
    }

    fn settings_tab(&mut self, ui: &mut egui::Ui) {
        let running = lock(&self.modem).running();
        let mut s = self.settings.lock().unwrap_or_else(PoisonError::into_inner).clone();
        let before = s.clone();

        egui::ScrollArea::vertical().auto_shrink(false).show(ui, |ui| {
            if running {
                ui.label(RichText::new("Stop the modem to change these; they apply when it starts.").weak());
            }
            ui.add_enabled_ui(!running, |ui| {
                section(ui, "Station", |ui| {
                    egui::Grid::new("station").num_columns(2).spacing([12.0, 6.0]).show(ui, |ui| {
                        ui.label("Call sign");
                        if ui.add(egui::TextEdit::singleline(&mut s.call).desired_width(140.0)).changed() {
                            s.call = s.call.to_uppercase();
                        }
                        ui.end_row();
                        ui.label("Mode");
                        combo(ui, "mode", &mut s.mode, &MODES);
                        ui.end_row();
                        ui.label("TX drive");
                        ui.add(egui::Slider::new(&mut s.drive_db, -30.0..=0.0).step_by(1.0).suffix(" dB"));
                        ui.end_row();
                    });
                    ui.checkbox(&mut s.registered, "High Speed");
                });

                section(ui, "Audio and radio", |ui| {
                    if settings::asio_built() {
                        ui.checkbox(&mut s.asio, "Use ASIO: low delay, one ASIO device for both directions");
                    }
                    if s.uses_asio() {
                        egui::Grid::new("asio").num_columns(2).spacing([12.0, 6.0]).show(ui, |ui| {
                            ui.label("ASIO device");
                            let devs: Vec<_> = self
                                .asio_devices
                                .iter()
                                .filter(|(n, _)| s.radio || self.asio_virtual.contains(n))
                                .cloned()
                                .collect();
                            let none = if devs.is_empty() { "No ASIO devices found" } else { "Choose…" };
                            device_combo(ui, "asio_dev", &mut s.asio_device, &devs, none);
                            ui.end_row();
                        });
                        note(
                            ui,
                            "Skipwave uses channel 1 for both receive and transmit, at 48 kHz. Most ASIO drivers serve one \
                             program at a time: pick a device your SDR program is not using (with VB-Audio Matrix, a second \
                             VASIO device routed to the SDR's). PTT by tone needs the usual Windows audio.",
                        );
                    }
                    if !s.uses_asio() {
                    egui::Grid::new("audio").num_columns(2).spacing([12.0, 6.0]).show(ui, |ui| {
                        ui.label("Audio in");
                        let mut ins = Vec::new();
                        if cfg!(not(windows)) {
                            ins.push(("default".to_string(), "System default".to_string()));
                        }
                        ins.extend(self.inputs.iter().cloned());
                        device_combo(ui, "in", &mut s.capture, &ins, "Choose…");
                        ui.end_row();
                        ui.label("Audio out");
                        let outs = self.offered_outputs(s.radio);
                        let empty = VIRTUAL_NONE;
                        device_combo(ui, "out", &mut s.playback, &outs, if outs.is_empty() { empty } else { "Choose…" });
                        ui.end_row();
                    });
                    }
                    if ui.checkbox(&mut s.radio, "Radio mode: transmit through a real radio").changed() {
                        let outs = self.offered_outputs(s.radio);
                        if !outs.iter().any(|(n, _)| *n == s.playback) {
                            s.playback = outs.first().map(|(n, _)| n.clone()).unwrap_or_default();
                        }
                    }
                    if s.radio && settings::TONE_PTT {
                        let tick = ui.add_enabled(
                            !s.uses_asio(),
                            egui::Checkbox::new(&mut s.tone_ptt, "PTT by tone: a tone on the right channel keys the radio (Digirig Lite)"),
                        );
                        if s.uses_asio() {
                            tick.on_disabled_hover_text("PTT by tone needs the usual Windows audio: untick Use ASIO");
                        }
                    }
                    if s.radio {
                        egui::Grid::new("ptt").num_columns(2).spacing([12.0, 6.0]).show(ui, |ui| {
                            if s.uses_tone_ptt() {
                                ui.label("Tone");
                                ui.add(egui::DragValue::new(&mut s.tone_hz).range(300..=20000).speed(10).suffix(" Hz"));
                                ui.end_row();
                            } else {
                            ui.label("PTT");
                            combo(ui, "ptt", &mut s.ptt, &PTTS);
                            ui.end_row();
                            match s.ptt.as_str() {
                                "rts" | "dtr" => {
                                    ui.label("Serial port");
                                    let ports: Vec<_> = self.serial_ports.iter().map(|p| (p.clone(), p.clone())).collect();
                                    let none = if ports.is_empty() { "No serial ports found" } else { "Choose…" };
                                    device_combo(ui, "serial", &mut s.serial, &ports, none);
                                    ui.end_row();
                                }
                                "cm108" if cfg!(any(windows, target_os = "macos")) => {
                                    ui.label("USB ids (VID:PID[:GPIO])");
                                    ui.add(egui::TextEdit::singleline(&mut s.hidraw).hint_text("0D8C:0012").desired_width(140.0));
                                    ui.end_row();
                                }
                                "cm108" => {
                                    ui.label("HID device");
                                    let devs: Vec<_> = self.hidraw.iter().map(|p| (p.clone(), p.clone())).collect();
                                    let none = if devs.is_empty() { "No /dev/hidraw* found" } else { "Choose…" };
                                    device_combo(ui, "hidraw", &mut s.hidraw, &devs, none);
                                    ui.end_row();
                                }
                                "rigctld" => {
                                    ui.label("rigctld host:port");
                                    ui.text_edit_singleline(&mut s.rigctld);
                                    ui.end_row();
                                }
                                _ => {}
                            }
                            }
                            ui.label("PTT tail");
                            ui.add(egui::DragValue::new(&mut s.tail_ms).range(0..=1000).speed(10).suffix(" ms"));
                            ui.end_row();
                        });
                    }
                    ui.horizontal(|ui| {
                        ui.label("Audio delay");
                        ui.add(egui::DragValue::new(&mut s.audio_latency_ms).range(0..=1000).speed(50).suffix(" ms"));
                    });
                    note(
                        ui,
                        "Delay in the audio path that Skipwave does not add itself: SDR software and its virtual audio, \
                         or network audio. Leave at 0 for a radio on a USB interface.",
                    );
                    if ui.button("Refresh devices").clicked() {
                        self.refresh_devices();
                    }
                    note(
                        ui,
                        if s.radio {
                            "Skipwave keys the radio and transmits into the chosen output. Pick your radio's USB audio interface."
                        } else {
                            VIRTUAL_NOTE
                        },
                    );
                });

                section(ui, "Receive", |ui| {
                    let hf = s.is_hf();
                    ui.add_enabled(hf, egui::Checkbox::new(&mut s.monitor, "Show other stations' traffic"));
                    if s.monitor && hf {
                        ui.horizontal(|ui| {
                            ui.label("Calls to name (optional)");
                            ui.text_edit_singleline(&mut s.monitor_calls);
                        });
                    }
                    ui.checkbox(&mut s.record_audio, "Record received audio");
                    ui.checkbox(&mut s.debug_log, "Keep a debug log");
                    if (s.record_audio || s.debug_log) && ui.button("Open folder").clicked() {
                        let _ = open::that(settings::logs_dir());
                    }
                    note(
                        ui,
                        &format!(
                            "{} Recording saves what the modem hears and sends (about 3 MB a minute); the debug log keeps \
                             every line Skipwave logs, with the time. Both go to {}.",
                            if hf {
                                "The Received tab always shows your own links. With this on it also decodes VARA HF traffic \
                                 between other stations, like VARA's monitor, at the bandwidth VarAC sets for its monitor (500 Hz) or else the modem's own; the Monitor tab (and the web UI) \
                                 lists them too. Answering stations show as #hash unless their call is listed, separated by \
                                 spaces."
                            } else {
                                "Showing other stations' traffic is for VARA HF; FM shows your own links only."
                            },
                            settings::logs_dir().display()
                        ),
                    );
                });

                section(ui, "Clients", |ui| {
                    ui.checkbox(&mut s.lan, "Accept clients on the local network");
                    ui.checkbox(&mut s.web_page, "Web UI (this modem's page in a browser)").on_hover_text(
                        "Off, no browser can open it, on this computer or another. This window still reads the modem \
                         through the web UI port, on this computer only.",
                    );
                    ui.add_enabled(s.web_page, egui::Checkbox::new(&mut s.ui_control, "Web UI can control the radio"));
                    egui::Grid::new("ports").num_columns(2).spacing([12.0, 6.0]).show(ui, |ui| {
                        ui.label("VARA command port (data is +1)");
                        ui.add(egui::DragValue::new(&mut s.port).range(1024..=65000));
                        ui.end_row();
                        ui.label("KISS port");
                        ui.add(egui::DragValue::new(&mut s.kiss_port).range(1024..=65535));
                        ui.end_row();
                        ui.label("Web UI port");
                        ui.add(egui::DragValue::new(&mut s.ui_port).range(1024..=65535));
                        ui.end_row();
                    });
                    note(ui, &clients_note(&s));
                    if s.is_hf() {
                        ui.horizontal(|ui| {
                            ui.checkbox(&mut s.vara_monitor, "Answer VarAC's VARA monitor on port");
                            ui.add_enabled(s.vara_monitor, egui::DragValue::new(&mut s.vara_monitor_port).range(1024..=65000));
                        });
                        note(
                            ui,
                            "VarAC's monitor gets BUSY and every VARA frame heard from this modem, so no second VARA is needed. In VarAC, set the VARA monitor path to skipwave-monitor.exe (beside this app): started by VarAC, it only waits until VarAC quits. Close any VARA monitor that is still running.",
                        );
                    }
                });
            });

            section(ui, "App", |ui| {
                ui.checkbox(&mut s.auto_start, "Start the modem when Skipwave opens");
                if desktop::AVAILABLE && ui.checkbox(&mut self.login_item, "Open Skipwave when I log in").changed() {
                    desktop::set_login_item(self.login_item);
                    self.login_item = desktop::login_item();
                }
                ui.horizontal(|ui| {
                    ui.label("Command line");
                    if ui.button("Copy").clicked() {
                        ui.ctx().copy_text(s.command_line());
                    }
                });
                ui.label(format!("Version: Skipwave {}", xara_ffi_version()));
                note(
                    ui,
                    "Skipwave is by N1AMD, written with the help of Claude, an AI model made by Anthropic. It is based on \
                     XaraNext by CowboyPilot and xara by x0rro, with work from the NR5P fork. It is \
                     compatible with VARA by EA5HVK, and not made or endorsed by him.",
                );
            });
        });

        if s != before {
            status::PORT.store(s.ui_port, std::sync::atomic::Ordering::Relaxed);
            if let Err(e) = s.save() {
                lock(&self.modem).status = format!("Couldn't save settings: {e}");
            }
            *self.settings.lock().unwrap_or_else(PoisonError::into_inner) = s;
        }
    }

    /// The bandwidth the modem is at now, from its last status (a few seconds old at most).
    fn live_bw(&self) -> Option<String> {
        let latest = self.status.lock().unwrap_or_else(PoisonError::into_inner).clone();
        let (t, st) = latest?;
        (t.elapsed() < Duration::from_secs(5) && !st.bw.is_empty() && st.bw.bytes().all(|b| b.is_ascii_digit()))
            .then_some(st.bw)
    }

    /// The link as the web UI shows it: state, peer, speed level, bitrate, S/N, levels.
    fn status_panel(&self, ui: &mut egui::Ui) {
        let latest = self.status.lock().unwrap_or_else(PoisonError::into_inner).clone();
        let Some((_, st)) = latest.filter(|(t, _)| t.elapsed() < Duration::from_secs(5)) else {
            ui.label(RichText::new("Waiting for the modem's status…").weak());
            return;
        };
        ui.add_space(6.0);
        ui.horizontal(|ui| {
            let state = if st.state.is_empty() { "Idle" } else { st.state.as_str() };
            ui.label(RichText::new(state).size(18.0).strong());
            if !st.peer.is_empty() {
                ui.label(RichText::new(format!("with {}", st.peer)).size(16.0));
            }
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                badge(ui, "CLIP", st.clip, Color32::from_rgb(220, 50, 50));
                badge(ui, "BUSY", st.busy, Color32::from_rgb(230, 170, 30));
                badge(ui, "PTT", st.ptt, Color32::from_rgb(220, 50, 50));
            });
        });
        let (mut needle, mut gauges) = {
            let s = self.settings.lock().unwrap_or_else(PoisonError::into_inner);
            (!s.bar_meter, !s.no_link_gauges)
        };
        let dash = || "–".to_string();
        let transmitting = st.ptt || st.tuning;
        if gauges {
            // The gauges in a row, and under them the figures they do not show.
            gauge_row(ui, needle, &st);
            egui::Grid::new("status").num_columns(5).spacing([24.0, 4.0]).show(ui, |ui| {
                stat(ui, "S/N", st.sn.map_or_else(dash, |v| format!("{v:+.1} dB")));
                stat(ui, "Bandwidth", if st.bw.is_empty() { dash() } else { format!("{} Hz", st.bw) });
                stat(ui, "Modulation", if st.modulation.is_empty() { dash() } else { st.modulation.clone() });
                stat(ui, "Attempts", st.attempts.to_string());
                stat(ui, "Buffer", format!("{} bytes", st.buffer));
                ui.end_row();
            });
        } else {
            ui.horizontal(|ui| {
                ui.vertical(|ui| {
                    egui::Grid::new("status").num_columns(4).spacing([24.0, 4.0]).show(ui, |ui| {
                        stat(ui, "Speed level", st.level.map_or_else(dash, |l| l.to_string()));
                        stat(
                            ui,
                            "Bitrate",
                            st.bps.map_or_else(dash, |b| format!("{b} bps {}", if st.tx { "↑ TX" } else { "↓ RX" })),
                        );
                        stat(ui, "S/N", st.sn.map_or_else(dash, |v| format!("{v:+.1} dB")));
                        stat(ui, "AFC", st.afc.map_or_else(dash, |v| format!("{v:+.1} Hz")));
                        ui.end_row();
                        stat(ui, "Bandwidth", if st.bw.is_empty() { dash() } else { format!("{} Hz", st.bw) });
                        stat(ui, "Modulation", if st.modulation.is_empty() { dash() } else { st.modulation.clone() });
                        stat(ui, "Attempts", st.attempts.to_string());
                        stat(ui, "Buffer", format!("{} bytes", st.buffer));
                        ui.end_row();
                    });
                });
                if needle {
                    ui.add_space(16.0);
                    level_needle(ui, transmitting, st.rx_rms, st.tx_rms);
                }
            });
        }
        if !needle {
            rx_meter(ui, st.rx_rms);
            meter(ui, "TX", st.tx_rms);
        }
        ui.horizontal(|ui| {
            let n = ui.checkbox(&mut needle, "Needle meter (RX, and TX while transmitting)").changed();
            let g = ui.checkbox(&mut gauges, "AFC and speed gauges").changed();
            if n || g {
                let mut s = self.settings.lock().unwrap_or_else(PoisonError::into_inner);
                s.bar_meter = !needle;
                s.no_link_gauges = !gauges;
                let _ = s.save();
            }
        });
        // Tune: a steady carrier to set the radio's ALC, with the TX drive live
        ui.add_space(4.0);
        ui.horizontal(|ui| {
            let (label, fill) = if st.tuning {
                (format!("STOP TUNE ({:.0} s)", st.tune_left.max(0.0)), Color32::from_rgb(200, 50, 50))
            } else {
                ("TUNE".to_string(), Color32::from_rgb(31, 111, 235))
            };
            let b = egui::Button::new(RichText::new(label).strong().color(Color32::WHITE))
                .fill(fill)
                .min_size(egui::vec2(130.0, 26.0));
            if ui.add(b).on_hover_text("A steady carrier for at most 20 s, to set the radio's ALC and power").clicked()
            {
                xara_ffi::tune(!st.tuning);
            }
            ui.label("TX drive");
            let mut s = self.settings.lock().unwrap_or_else(PoisonError::into_inner);
            // While the slider is held, follow it, not the modem's status (a moment behind);
            // send only a new value, and save it when the slider is let go.
            let mut db = match self.drive_held.get() {
                Some(v) => v,
                None => st.drive.map_or(s.drive_db, |d| d as f32),
            };
            let r = ui.add(egui::Slider::new(&mut db, -30.0..=0.0).step_by(1.0).suffix(" dB"));
            if r.changed() && self.drive_sent.get() != Some(db) {
                xara_ffi::set_drive(f64::from(db));
                self.drive_sent.set(Some(db));
            }
            self.drive_held.set((r.dragged() || r.has_focus()).then_some(db));
            if (r.drag_stopped() || (r.changed() && !r.dragged())) && s.drive_db != db {
                // (kept for the next start too)
                s.drive_db = db;
                let _ = s.save();
            }
        });
        let radio = self.settings.lock().unwrap_or_else(PoisonError::into_inner).radio;
        note(
            ui,
            if radio {
                "Tune keys the transmitter: use a clear frequency (not a calling frequency) or a dummy load. \
                 For digital modes turn the drive down until the ALC barely moves."
            } else {
                "Without radio mode the tune carrier only goes into the virtual device."
            },
        );
        ui.add_space(4.0);
    }

    fn text_tab(&mut self, ui: &mut egui::Ui, received: bool) {
        let mut m = lock(&self.modem);
        ui.horizontal(|ui| {
            if received && !m.received.is_empty() {
                ui.label(RichText::new(format!("{} characters", m.received.chars().count())).weak());
            }
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if ui.button("Clear").clicked() {
                    if received { m.received.clear() } else { m.log.clear() }
                }
                if ui.button("Copy").clicked() {
                    let text = if received {
                        m.received.clone()
                    } else {
                        m.log.iter().cloned().collect::<Vec<_>>().join("\n")
                    };
                    ui.ctx().copy_text(text);
                }
            });
        });
        ui.separator();
        egui::ScrollArea::vertical().stick_to_bottom(true).auto_shrink(false).show(ui, |ui| {
            if received {
                if m.received.is_empty() {
                    ui.label(RichText::new("Nothing received yet.").weak());
                } else {
                    ui.add(egui::Label::new(RichText::new(&m.received).monospace()).selectable(true));
                }
            } else {
                for line in &m.log {
                    ui.add(egui::Label::new(RichText::new(line).monospace().size(12.0)).selectable(true));
                }
            }
        });
    }
}

/// A status pill: lit in `color` when on.
fn badge(ui: &mut egui::Ui, text: &str, on: bool, color: Color32) {
    let (fg, bg) = if on { (Color32::WHITE, color) } else { (Color32::GRAY, Color32::TRANSPARENT) };
    egui::Frame::none()
        .fill(bg)
        .stroke(egui::Stroke::new(1.0_f32, if on { color } else { Color32::GRAY }))
        .rounding(4.0)
        .inner_margin(egui::Margin::symmetric(6.0, 1.0))
        .show(ui, |ui| ui.label(RichText::new(text).color(fg).strong().size(12.0)));
}

/// A caption over a value, one cell of the status grid.
fn stat(ui: &mut egui::Ui, caption: &str, value: String) {
    ui.vertical(|ui| {
        let one_line = |t: RichText| egui::Label::new(t).wrap_mode(egui::TextWrapMode::Extend);
        ui.add(one_line(RichText::new(caption).weak().size(11.0)));
        ui.add(one_line(RichText::new(value).size(15.0).monospace()));
    });
}

/// VARA's VU meter reads receive audio about 17.3 dB above its RMS level in dBFS (measured side by
/// side with VARA HF 4.9.3), yellow below -34.5, green to -4.5, red above (where its label flickers between colours). The RX meter uses its scale
/// and zones, so a level set by either modem reads the same in the other (as the web UI's does).
const VU_OFFSET_DB: f64 = 17.3;
const VU_MIN: f64 = -50.0;
const VU_MAX: f64 = 10.0;
const VU_LOW: f64 = -34.5;
const VU_HIGH: f64 = -4.5;

/// What VARA's VU meter would read for a receive level, and what to make of it.
fn vu_reading(rms_dbfs: f64) -> Option<(f64, &'static str)> {
    if rms_dbfs <= -119.0 {
        return None;
    }
    let vu = rms_dbfs + VU_OFFSET_DB;
    let verdict = if vu > VU_HIGH {
        "too hot"
    } else if vu < VU_LOW {
        "low"
    } else {
        "good"
    };
    Some((vu, verdict))
}

/// The receive level on VARA's scale, with its zones.
fn rx_meter(ui: &mut egui::Ui, rms_dbfs: f64) {
    ui.horizontal(|ui| {
        ui.label(RichText::new("RX").monospace());
        let width = ui.available_width().min(420.0);
        let (rect, resp) = ui.allocate_exact_size(egui::vec2(width, 18.0), egui::Sense::hover());
        let x = |vu: f64| rect.left() + rect.width() * ((vu - VU_MIN) / (VU_MAX - VU_MIN)).clamp(0.0, 1.0) as f32;
        let band = |from: f64, to: f64| egui::Rect::from_x_y_ranges(x(from)..=x(to), rect.y_range());
        let (yellow, green, red) =
            (Color32::from_rgb(200, 160, 40), Color32::from_rgb(60, 160, 90), Color32::from_rgb(210, 60, 60));
        let p = ui.painter();
        p.rect_filled(rect, 3.0, ui.visuals().extreme_bg_color);
        // The zones, faint, so the target shows even with no signal.
        for (from, to, c) in [(VU_MIN, VU_LOW, yellow), (VU_LOW, VU_HIGH, green), (VU_HIGH, VU_MAX, red)] {
            p.rect_filled(band(from, to), 0.0, c.gamma_multiply(0.25));
        }
        let reading = vu_reading(rms_dbfs);
        if let Some((vu, _)) = reading {
            for (from, to, c) in [(VU_MIN, VU_LOW, yellow), (VU_LOW, VU_HIGH, green), (VU_HIGH, VU_MAX, red)] {
                if vu > from {
                    p.rect_filled(band(from, vu.min(to)).shrink2(egui::vec2(0.0, 3.0)), 0.0, c);
                }
            }
        }
        let text = reading.map_or_else(|| "–".to_string(), |(vu, verdict)| format!("{vu:+.0} dB · {verdict}"));
        p.text(
            rect.center(),
            egui::Align2::CENTER_CENTER,
            text,
            egui::FontId::monospace(12.0),
            ui.visuals().strong_text_color(),
        );
        resp.on_hover_text(format!(
            "The receive level as VARA's VU meter shows it ({rms_dbfs:.1} dBFS + 17.3). Aim for the green, about -20; \
             red is too hot (turn the radio's or SDR's audio down), yellow too low."
        ));
    });
}

/// A needle gauge: a scale from `lo` to `hi` with coloured `zones` (or, with none, one track
/// filled up to the needle), ticks every `step`, and a reading under the hub.
struct Gauge<'a> {
    lo: f64,
    hi: f64,
    zones: &'a [(f64, f64, Color32)],
    step: f64,
    /// Where the needle points; None rests it at `rest`.
    value: Option<f64>,
    rest: f64,
    text: String,
    hover: String,
}

const YELLOW: Color32 = Color32::from_rgb(200, 160, 40);
const GREEN: Color32 = Color32::from_rgb(60, 160, 90);
const RED: Color32 = Color32::from_rgb(210, 60, 60);
const BLUE: Color32 = Color32::from_rgb(70, 130, 220);

const GAUGE: egui::Vec2 = egui::vec2(176.0, 108.0);

fn gauge(ui: &mut egui::Ui, g: &Gauge) {
    use std::f32::consts::PI;
    let (rect, resp) = ui.allocate_exact_size(GAUGE, egui::Sense::hover());
    let c = egui::pos2(rect.center().x, rect.bottom() - 28.0);
    let r = 66.0_f32;
    let angle = |v: f64| PI * (1.0 - ((v - g.lo) / (g.hi - g.lo)).clamp(0.0, 1.0) as f32);
    let at = |rad: f32, th: f32| c + egui::vec2(rad * th.cos(), -rad * th.sin());
    let p = ui.painter();
    let arc = |from: f64, to: f64, col: Color32| {
        let (a, b) = (angle(from), angle(to));
        let pts: Vec<egui::Pos2> = (0..=24).map(|k| at(r, a + (b - a) * k as f32 / 24.0)).collect();
        p.add(egui::Shape::line(pts, egui::Stroke::new(7.0_f32, col)));
    };
    let v = g.value.unwrap_or(g.rest).clamp(g.lo, g.hi);
    if g.zones.is_empty() {
        arc(g.lo, g.hi, ui.visuals().extreme_bg_color);
        if g.value.is_some() {
            arc(g.lo, v, BLUE);
        }
    }
    for &(from, to, col) in g.zones {
        arc(from, to, col);
    }
    let weak = ui.visuals().weak_text_color();
    let mut t = g.lo;
    while t <= g.hi + 1e-9 {
        let th = angle(t);
        p.line_segment([at(r + 5.0, th), at(r + 9.0, th)], egui::Stroke::new(1.0_f32, weak));
        let label = if t > 0.0 && g.lo < 0.0 { format!("+{t:.0}") } else { format!("{t:.0}") };
        p.text(at(r + 21.0, th), egui::Align2::CENTER_CENTER, label, egui::FontId::proportional(9.5), weak);
        t += g.step;
    }
    let strong = ui.visuals().strong_text_color();
    p.line_segment([c, at(r - 2.0, angle(v))], egui::Stroke::new(2.0_f32, strong));
    p.circle_filled(c, 4.0, strong);
    p.text(c + egui::vec2(0.0, 16.0), egui::Align2::CENTER_CENTER, &g.text, egui::FontId::monospace(12.0), strong);
    resp.on_hover_text(&g.hover);
}

/// One gauge for both directions: the receive level on VARA's scale and zones, or while this
/// station transmits, the TX level in dBFS, as the TX bar colours it.
fn level_needle(ui: &mut egui::Ui, tx: bool, rx_dbfs: f64, tx_dbfs: f64) {
    // Which level it shows goes with the reading, clear of the needle's path.
    if tx {
        let text = if tx_dbfs <= -119.0 { "TX –".to_string() } else { format!("TX {tx_dbfs:.1} dBFS") };
        gauge(
            ui,
            &Gauge {
                lo: -60.0,
                hi: 0.0,
                zones: &[(-60.0, -15.0, GREEN), (-15.0, -4.8, YELLOW), (-4.8, 0.0, RED)],
                step: 15.0,
                value: (tx_dbfs > -119.0).then_some(tx_dbfs),
                rest: -60.0,
                text,
                hover: format!(
                    "The transmit audio level, {tx_dbfs:.1} dBFS. The needle shows RX again when transmitting stops."
                ),
            },
        );
    } else {
        let reading = vu_reading(rx_dbfs);
        gauge(
            ui,
            &Gauge {
                lo: VU_MIN,
                hi: VU_MAX,
                zones: &[(VU_MIN, VU_LOW, YELLOW), (VU_LOW, VU_HIGH, GREEN), (VU_HIGH, VU_MAX, RED)],
                step: 10.0,
                value: reading.map(|(vu, _)| vu),
                rest: VU_MIN,
                text: reading.map_or_else(|| "RX –".to_string(), |(vu, verdict)| format!("RX {vu:+.0} dB · {verdict}")),
                hover: format!(
                    "The receive level as VARA's VU meter shows it ({rx_dbfs:.1} dBFS + 17.3). Aim for the green, about -20; \
                     red is too hot (turn the radio's or SDR's audio down), yellow too low. While transmitting it shows TX."
                ),
            },
        );
    }
}

/// The gauges side by side, spread out as the window allows.
fn gauge_row(ui: &mut egui::Ui, needle: bool, st: &status::Status) {
    let n = if needle { 3.0 } else { 2.0 };
    ui.horizontal(|ui| {
        // The end figures of a scale stick out past the gauge either side.
        let over = 10.0;
        let gap = (ui.available_width() - n * GAUGE.x - 2.0 * over) / (n - 1.0);
        ui.spacing_mut().item_spacing.x = 0.0;
        let gap = gap.clamp(18.0, 48.0);
        ui.add_space(over);
        if needle {
            level_needle(ui, st.ptt || st.tuning, st.rx_rms, st.tx_rms);
            ui.add_space(gap);
        }
        afc_gauge(ui, st.afc);
        ui.add_space(gap);
        speed_gauge(ui, &st.bw, st.level, st.bps, st.tx);
    });
}

/// How far the other station is off frequency, centre zero: left for below, right for above.
const AFC_SPAN: f64 = 50.0;

fn afc_gauge(ui: &mut egui::Ui, afc: Option<f64>) {
    gauge(
        ui,
        &Gauge {
            lo: -AFC_SPAN,
            hi: AFC_SPAN,
            zones: &[(-AFC_SPAN, -30.0, YELLOW), (-30.0, 30.0, GREEN), (30.0, AFC_SPAN, YELLOW)],
            step: 25.0,
            value: afc,
            rest: 0.0,
            text: afc.map_or_else(|| "AFC –".to_string(), |v| format!("AFC {v:+.1} Hz")),
            hover: "How far the other station is off frequency, as the modem tracks it: straight up is spot on, \
                    left below, right above."
                .to_string(),
        },
    );
}

/// The link's speed level, 1 up to the bandwidth's highest, with the bitrate under it.
fn speed_gauge(ui: &mut egui::Ui, bw: &str, level: Option<u64>, bps: Option<u64>, tx: bool) {
    let top = match bw {
        "500" => 13.0,
        "2300" => 16.0,
        _ => 17.0,
    };
    let text = match (level, bps) {
        (Some(l), Some(b)) => format!("L{l} · {b} bps {}", if tx { "↑" } else { "↓" }),
        (Some(l), None) => format!("L{l}"),
        _ => "Speed –".to_string(),
    };
    // Ticks that end on the top level: 1 4 7 10 13, 0 4 8 12 16, 1 5 9 13 17.
    let lo = if top == 16.0 { 0.0 } else { 1.0 };
    gauge(
        ui,
        &Gauge {
            lo,
            hi: top,
            zones: &[],
            step: (top - lo) / 4.0,
            value: level.map(|l| l as f64),
            rest: lo,
            text,
            hover: "The link's speed level and bitrate: it climbs as conditions allow and drops back when they fade."
                .to_string(),
        },
    );
}

/// An audio level bar, -60…0 dBFS.
fn meter(ui: &mut egui::Ui, label: &str, dbfs: f64) {
    ui.horizontal(|ui| {
        ui.label(RichText::new(label).monospace());
        let frac = ((dbfs + 60.0) / 60.0).clamp(0.0, 1.0) as f32;
        let text = if dbfs <= -119.0 { "–".to_string() } else { format!("{dbfs:.1} dBFS") };
        ui.add(egui::ProgressBar::new(frac).desired_width(ui.available_width().min(420.0)).text(text));
    });
}

fn xara_ffi_version() -> &'static str {
    // SAFETY: xara_version returns a static NUL-terminated string.
    unsafe { std::ffi::CStr::from_ptr(xara_ffi::xara_version()) }.to_str().unwrap_or("?")
}

fn section(ui: &mut egui::Ui, title: &str, body: impl FnOnce(&mut egui::Ui)) {
    ui.add_space(8.0);
    ui.label(RichText::new(title).strong().size(15.0));
    ui.group(|ui| {
        ui.set_width(ui.available_width());
        body(ui);
    });
}

fn note(ui: &mut egui::Ui, text: &str) {
    ui.label(RichText::new(text).weak().size(12.0));
}

fn combo(ui: &mut egui::Ui, id: &str, value: &mut String, choices: &[(&str, &str)]) {
    let shown = choices.iter().find(|(k, _)| k == value).map_or("", |(_, l)| l);
    egui::ComboBox::from_id_salt(id).selected_text(shown).show_ui(ui, |ui| {
        for (k, l) in choices {
            ui.selectable_value(value, k.to_string(), *l);
        }
    });
}

fn device_combo(ui: &mut egui::Ui, id: &str, value: &mut String, choices: &[(String, String)], none: &str) {
    let shown = choices.iter().find(|(k, _)| k == value).map_or_else(
        || if value.is_empty() || value == "default" { none.to_string() } else { format!("{value} (not available)") },
        |(_, l)| l.clone(),
    );
    egui::ComboBox::from_id_salt(id).width(360.0).selected_text(shown).show_ui(ui, |ui| {
        for (k, l) in choices {
            ui.selectable_value(value, k.clone(), l);
        }
    });
}

fn clients_note(s: &Settings) -> String {
    if !s.lan {
        return format!(
            "VarAC, Openslot, Winlink Express and other VARA clients on this PC connect to 127.0.0.1:{} (data {}). \
             Other programs can start the modem with: skipwave-app --start",
            s.port,
            s.port + 1
        );
    }
    let hosts = settings::local_addresses();
    format!(
        "Clients elsewhere on the network connect to {}. Anyone on this network can use the modem. \
         {FIREWALL}",
        if hosts.is_empty() {
            "this PC".to_string()
        } else {
            hosts.iter().map(|h| format!("{h}:{}", s.port)).collect::<Vec<_>>().join(", ")
        }
    )
}

/// The edges of the band received in, down the waterfall `rect` that shows 0 to `span` Hz: beside
/// each row where they were as it came, so they bend to a station off frequency and the bend
/// scrolls away with it, as VARA draws them. `empty` stands in for the rows not filled yet.
fn band_lines(p: &egui::Painter, rect: egui::Rect, span: f64, marks: &VecDeque<Mark>, empty: Mark) {
    let x = |hz: f64| rect.left() + rect.width() * (hz / span).clamp(0.0, 1.0) as f32;
    let y = |row: usize| rect.top() + rect.height() * row as f32 / status::WF_ROWS as f32;
    let mark = |row: usize| marks.get(row).copied().unwrap_or(empty);
    let mut from = 0;
    let mut above: Option<Mark> = None;
    while from < status::WF_ROWS {
        let m = mark(from);
        let to = (from + 1..status::WF_ROWS).find(|r| mark(*r) != m).unwrap_or(status::WF_ROWS);
        let ys = y(from)..=y(to);
        let off = m.offset.unwrap_or(0.0);
        let green = Color32::from_rgb(80, 230, 120);
        let stroke = match m.offset {
            Some(_) => egui::Stroke::new(2.0_f32, green),
            None => egui::Stroke::new(1.0_f32, Color32::from_rgb(90, 160, 255).gamma_multiply(0.6)),
        };
        if let Some((lo, hi)) = m.band {
            for hz in [lo, hi] {
                p.vline(x(hz + off), ys.clone(), stroke);
            }
            // Joined to the lines above, where it is the same band.
            if let Some(a) = above.filter(|a| a.band == m.band) {
                for hz in [lo, hi] {
                    let step = [egui::pos2(x(hz + a.offset.unwrap_or(0.0)), y(from)), egui::pos2(x(hz + off), y(from))];
                    p.line_segment(step, stroke);
                }
            }
            if m.offset.is_some() {
                offset_label(p, rect, ys, x(lo + off), x(hi + off), off, green);
            }
        }
        above = Some(m);
        from = to;
    }
}

/// The offset beside a station's lines, right of the band or inside it where there is no room;
/// left out while its rows are too few to hold it.
fn offset_label(p: &egui::Painter, rect: egui::Rect, ys: RangeInclusive<f32>, lo: f32, hi: f32, off: f64, c: Color32) {
    let text = p.layout_no_wrap(format!("{off:+.1} Hz"), egui::FontId::monospace(12.0), c);
    let (top, bottom) = (*ys.start(), *ys.end());
    if bottom - top < text.size().y {
        return;
    }
    let right = hi + 6.0;
    let left =
        if right + text.size().x + 4.0 <= rect.right() { right } else { (hi - 6.0 - text.size().x).max(lo + 4.0) };
    let at = egui::pos2(left, (top + bottom - text.size().y) / 2.0);
    p.rect_filled(egui::Rect::from_min_size(at, text.size()).expand(2.0), 2.0, Color32::from_black_alpha(170));
    p.galley(at, text, c);
}

/// Where eframe keeps the window's size and place.
const WINDOW_KEY: &str = "window";
/// The window's size the first time it opens.
const WINDOW_SIZE: [f32; 2] = [740.0, 800.0];

/// Whether a saved window is one to open again. Windows gives a minimized window no size and a
/// place far off the screen, and eframe saves that like any other: closed while minimized (by
/// VarAC's "Disconnect modem", say), Skipwave next opened 64 points square in a corner.
fn window_usable(saved: &str) -> bool {
    let Some((_, size)) = saved.split_once("inner_size_points:") else { return false };
    let side = |axis: &str| -> Option<f32> {
        let (_, v) = size.split_once(axis)?;
        v.split([',', ')']).next()?.trim().parse().ok()
    };
    side("x:").zip(side("y:")).is_some_and(|(x, y)| x >= 200.0 && y >= 200.0)
}

impl eframe::App for App {
    /// eframe has just saved the window as it is now; minimized, it is put back as it was.
    fn save(&mut self, storage: &mut dyn eframe::Storage) {
        match (storage.get_string(WINDOW_KEY), &self.window) {
            (Some(now), _) if window_usable(&now) => self.window = Some(now),
            (_, Some(before)) => storage.set_string(WINDOW_KEY, before.clone()),
            _ => {}
        }
    }

    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        lock(&self.modem).drain();

        egui::TopBottomPanel::top("tabs").show(ctx, |ui| {
            ui.add_space(4.0);
            ui.horizontal(|ui| {
                for (tab, label) in [
                    (Tab::Modem, "📡 Modem"),
                    (Tab::Monitor, "〰 Monitor"),
                    (Tab::Received, "💬 Received"),
                    (Tab::Log, "☰ Log"),
                    (Tab::Settings, "⚙ Settings"),
                ] {
                    ui.selectable_value(&mut self.tab, tab, RichText::new(label).size(15.0));
                }
            });
            ui.add_space(2.0);
        });
        egui::CentralPanel::default().show(ctx, |ui| match self.tab {
            Tab::Modem => self.modem_tab(ui),
            Tab::Monitor => self.monitor_tab(ui),
            Tab::Received => self.text_tab(ui, true),
            Tab::Log => self.text_tab(ui, false),
            Tab::Settings => self.settings_tab(ui),
        });
        ctx.request_repaint_after(Duration::from_millis(250));
    }

    fn on_exit(&mut self, _gl: Option<&eframe::glow::Context>) {
        // Release PTT and close the ports before quitting.
        let mut m = lock(&self.modem);
        if !CLOSING_NOTED.swap(true, std::sync::atomic::Ordering::SeqCst) {
            log_line(&mut m, "skipwave-app: closing: the window was closed".into());
        }
        m.stop();
    }
}

#[cfg(not(any(windows, target_os = "macos")))]
const VIRTUAL_NONE: &str = "No virtual device (make a PipeWire null sink)";
#[cfg(target_os = "macos")]
const VIRTUAL_NONE: &str = "No virtual device (install BlackHole)";
#[cfg(windows)]
const VIRTUAL_NONE: &str = "No virtual cable (install VB-Audio Cable or VB-Matrix)";
#[cfg(target_os = "macos")]
const VIRTUAL_NOTE: &str = "Without radio mode Skipwave only plays into a virtual device (BlackHole), so nothing \
     reaches a transmitter.";
#[cfg(not(any(windows, target_os = "macos")))]
const VIRTUAL_NOTE: &str = "Without radio mode Skipwave only plays into a virtual device (a PipeWire null sink, e.g. \
     pactl load-module module-null-sink sink_name=skipwave_out), so nothing reaches a transmitter.";
#[cfg(windows)]
const VIRTUAL_NOTE: &str = "Without radio mode Skipwave only plays into a virtual cable (VB-Audio Cable, VB-Matrix), \
     so nothing reaches a transmitter. With SDR software (Lyra, Thetis, SDR Console) turn on radio mode and pick \
     the virtual cable the SDR program listens to.";
#[cfg(target_os = "macos")]
const FIREWALL: &str = "The macOS firewall may ask to let Skipwave accept connections.";
#[cfg(not(any(windows, target_os = "macos")))]
const FIREWALL: &str = "A firewall (ufw, firewalld) may need the ports opened.";
#[cfg(windows)]
const FIREWALL: &str = "Windows Firewall may ask to let Skipwave accept connections.";

/// Serial ports for PTT.
#[cfg(windows)]
fn serial_ports() -> Vec<String> {
    let mut v: Vec<String> =
        serialport::available_ports().map(|p| p.into_iter().map(|p| p.port_name).collect()).unwrap_or_default();
    v.sort();
    v
}

/// CM108 devices are typed in by USB ids on Windows and macOS.
#[cfg(any(windows, target_os = "macos"))]
fn hid_devices() -> Vec<String> {
    Vec::new()
}

#[cfg(not(any(windows, target_os = "macos")))]
fn hid_devices() -> Vec<String> {
    glob_dev("/dev", "hidraw")
}

/// Serial ports for PTT: the call-out devices, less the ones every Mac has.
#[cfg(target_os = "macos")]
fn serial_ports() -> Vec<String> {
    let mut v = glob_dev("/dev", "cu.");
    v.retain(|p| !["Bluetooth", "debug-console", "wlan-debug"].iter().any(|n| p.contains(n)));
    v
}

/// Serial ports for PTT: the stable /dev/serial/by-id names first, then ttyUSB / ttyACM.
#[cfg(not(any(windows, target_os = "macos")))]
fn serial_ports() -> Vec<String> {
    let mut v: Vec<String> = std::fs::read_dir("/dev/serial/by-id")
        .map(|d| d.flatten().map(|e| e.path().to_string_lossy().into_owned()).collect())
        .unwrap_or_default();
    v.sort();
    v.extend(glob_dev("/dev", "ttyUSB"));
    v.extend(glob_dev("/dev", "ttyACM"));
    v
}

/// `dir/prefix*`, sorted.
#[cfg(not(windows))]
fn glob_dev(dir: &str, prefix: &str) -> Vec<String> {
    let mut v: Vec<String> = std::fs::read_dir(dir)
        .map(|d| {
            d.flatten()
                .filter(|e| e.file_name().to_string_lossy().starts_with(prefix))
                .map(|e| e.path().to_string_lossy().into_owned())
                .collect()
        })
        .unwrap_or_default();
    v.sort();
    v
}

/// `--write-icons DIR`: the icon as PNGs, for the macOS app bundle (scripts/release_bins_macos.sh).
#[cfg(target_os = "macos")]
fn write_icons(dir: &std::path::Path) -> std::io::Result<()> {
    for size in [16u32, 32, 128, 256, 512] {
        for (scale, tail) in [(1, ""), (2, "@2x")] {
            let px = size * scale;
            let png = icon::png(px, &icon::icon_rgba(px, true));
            std::fs::write(dir.join(format!("icon_{size}x{size}{tail}.png")), png)?;
        }
    }
    Ok(())
}

fn main() -> eframe::Result<()> {
    #[cfg(target_os = "macos")]
    if let [_, a, dir] = &std::env::args().collect::<Vec<_>>()[..] {
        if a == "--write-icons" {
            write_icons(std::path::Path::new(dir)).expect("write the icons");
            return Ok(());
        }
    }
    let start = std::env::args()
        .any(|a| a == "--start" || matches!(a.trim_end_matches('/'), "skipwave://start" | "xara://start"));
    desktop::install();
    let icon = window_icon(true);
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_title(concat!("Skipwave ", env!("CARGO_PKG_VERSION")))
            .with_app_id("skipwave-app")
            // (the first time; after that, as it was left)
            .with_inner_size(WINDOW_SIZE)
            .with_min_inner_size([620.0, 560.0])
            .with_icon(Arc::new(icon)),
        ..Default::default()
    };
    eframe::run_native("Skipwave", options, Box::new(move |cc| Ok(Box::new(App::new(cc, start)))))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Instant;

    /// The band's edges bend where a station was off frequency, and are back above and below it.
    #[test]
    fn the_band_lines_bend_beside_the_station() {
        let rect = egui::Rect::from_min_size(egui::pos2(10.0, 0.0), egui::vec2(600.0, status::WF_ROWS as f32));
        let draw = |marks: &VecDeque<Mark>, now: Mark| {
            let out = egui::Context::default().run(egui::RawInput::default(), |ctx| {
                band_lines(&ctx.layer_painter(egui::LayerId::background()), rect, 3000.0, marks, now);
            });
            let (mut lines, mut texts) = (Vec::new(), Vec::new());
            for s in out.shapes {
                match s.shape {
                    egui::Shape::LineSegment { points: [a, b], .. } if a.x == b.x => lines.push((a.x, a.y, b.y)),
                    egui::Shape::Text(t) => texts.push((t.galley.text().to_string(), t.visual_bounding_rect())),
                    _ => {}
                }
            }
            (lines, texts)
        };
        // 0.2 points to a hertz, a point to a row.
        let idle = Mark { band: Some((1250.0, 1750.0)), offset: None };
        let end = status::WF_ROWS as f32;
        assert_eq!(draw(&VecDeque::new(), idle).0, [(260.0, 0.0, end), (360.0, 0.0, end)]);
        // The newest 30 rows after the station, 40 rows of it, then what came before.
        let mut marks: VecDeque<Mark> = VecDeque::new();
        marks.extend([idle; 30]);
        marks.extend([Mark { offset: Some(-50.0), ..idle }; 40]);
        let (lines, texts) = draw(&marks, idle);
        let want = [(260.0, 0.0, 30.0), (360.0, 0.0, 30.0), (250.0, 30.0, 70.0), (350.0, 30.0, 70.0)];
        assert_eq!(lines[..4], want);
        assert_eq!(lines[4..], [(260.0, 70.0, end), (360.0, 70.0, end)]);
        assert_eq!(texts.len(), 1);
        assert_eq!(texts[0].0, "-50.0 Hz");
        assert!(texts[0].1.left() > 350.0 && texts[0].1.top() >= 30.0 && texts[0].1.bottom() <= 70.0);
        for offset in [-100.0, 9.7, 100.0] {
            let m = Mark { band: Some((125.0, 2875.0)), offset: Some(offset) };
            let (_, texts) = draw(&VecDeque::from([m; 40]), idle);
            assert!(rect.contains_rect(texts[0].1), "{offset}: {:?} leaves the waterfall", texts[0].1);
        }
    }

    #[test]
    fn a_missing_device_is_named_and_not_replaced() {
        let there = ["Speakers (Realtek)".to_string(), "Line (USB Audio CODEC)".to_string()];
        for ok in ["Line (USB Audio CODEC)", "usb audio codec", "default", ""] {
            assert_eq!(missing("audio out", ok, &there), None, "{ok:?}");
        }
        let said = missing("audio out", "Digirig", &there).expect("not noticed");
        assert!(said.contains("audio out, Digirig, isn't connected"), "{said}");
        assert!(missing("audio in", "Digirig", &[]).is_some());
    }

    #[test]
    fn a_minimized_window_is_not_kept() {
        let saved = |x: f32, y: f32| {
            format!(
                "(inner_position_pixels:Some((x:8.0,y:31.0)),outer_position_pixels:Some((x:0.0,y:0.0)),\
                 fullscreen:false,inner_size_points:Some((x:{x:?},y:{y:?})))"
            )
        };
        assert!(window_usable(&saved(740.0, 800.0)));
        assert!(window_usable(&saved(620.0, 560.0)));
        assert!(!window_usable(&saved(0.0, 0.0)), "minimized");
        assert!(!window_usable(&saved(64.0, 64.0)), "as it then opened");
        assert!(!window_usable("(inner_size_points:None)"));
        assert!(!window_usable(""));
    }

    /// The gauges' figures stay clear of each other, from the narrowest window up.
    #[test]
    fn gauge_labels_do_not_collide() {
        for width in [584.0, 700.0, 1100.0] {
            for needle in [true, false] {
                let ctx = egui::Context::default();
                let screen = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(width, 200.0));
                let input = egui::RawInput { screen_rect: Some(screen), ..Default::default() };
                let st = status::Status { bw: "500".into(), rx_rms: -38.0, tx_rms: -120.0, ..Default::default() };
                let out = ctx.run(input, |ctx| {
                    egui::CentralPanel::default().frame(egui::Frame::none()).show(ctx, |ui| gauge_row(ui, needle, &st));
                });
                let texts: Vec<egui::Rect> = out
                    .shapes
                    .iter()
                    .filter_map(|s| match &s.shape {
                        egui::Shape::Text(t) => Some(t.visual_bounding_rect()),
                        _ => None,
                    })
                    .collect();
                assert!(texts.len() > 10, "only {} labels drawn", texts.len());
                for (i, a) in texts.iter().enumerate() {
                    assert!(a.left() >= 0.0 && a.right() <= width, "{width}: {a:?} is cut off");
                    for b in &texts[i + 1..] {
                        assert!(!a.expand2(egui::vec2(1.5, 0.0)).intersects(*b), "{width}: {a:?} on {b:?}");
                    }
                }
            }
        }
    }

    #[test]
    fn the_rx_meter_reads_as_varas_does() {
        // Read side by side with VARA HF 4.9.3 on the same audio: (Skipwave dBFS, VARA dB).
        for (dbfs, vara) in [(-50.1, -31.0), (-39.9, -23.0), (-38.0, -21.0), (-31.8, -16.0), (-22.8, -5.0)] {
            let (vu, verdict) = vu_reading(dbfs).unwrap();
            assert!((vu - vara).abs() <= 2.0, "{dbfs} dBFS reads {vu}, VARA {vara}");
            assert_eq!(verdict, "good");
        }
        assert_eq!(vu_reading(-10.0).map(|r| r.1), Some("too hot"));
        assert_eq!(vu_reading(-60.0).map(|r| r.1), Some("low"));
        assert_eq!(vu_reading(-120.0), None);
    }

    #[test]
    fn the_starter_lets_go_only_after_connecting_and_staying_away() {
        let t0 = Instant::now();
        let at = |ms: u64| t0 + Duration::from_millis(ms);
        let mut f = Follow::new("VarAC.exe".into());
        // Not yet connected: the modem waits for VarAC however long it takes.
        assert!(!f.let_go_at(true, 0, at(0)));
        assert!(!f.let_go_at(true, 0, at(60_000)));
        assert!(!f.let_go_at(true, 2, at(61_000)));
        // A gap shorter than LET_GO_AFTER is not letting go.
        assert!(!f.let_go_at(true, 0, at(62_000)));
        assert!(!f.let_go_at(true, 1, at(62_250)));
        assert!(!f.let_go_at(true, 0, at(63_000)));
        assert!(!f.let_go_at(true, 0, at(63_250)));
        assert!(f.let_go_at(true, 0, at(63_500)));
    }

    #[test]
    fn a_modem_stopped_by_hand_does_not_close_the_app() {
        let t0 = Instant::now();
        let at = |s: u64| t0 + Duration::from_secs(s);
        let mut f = Follow::new("VarAC.exe".into());
        assert!(!f.let_go_at(true, 2, at(0)));
        assert!(!f.let_go_at(false, 0, at(1)));
        assert!(!f.let_go_at(false, 0, at(30)));
        // Started again: VarAC has to connect again before its leaving counts.
        assert!(!f.let_go_at(true, 0, at(31)));
        assert!(!f.let_go_at(true, 0, at(40)));
    }
}
