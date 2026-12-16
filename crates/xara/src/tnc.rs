use crate::station::{HostConfig, Modem, Report, TX_RING_BYTES, secs};
use xara_arq::compression::Compression;
use xara_arq::host::{HostEvent, LinkBw};
use xara_arq::kiss;
use xara_arq::time::{SECOND, Time};
use xara_host::command::{Command, Comp, DRIVE_MIN_DB, Drive, Invalid};
use xara_host::kiss::KissServer;
use xara_host::response::{LinkWidth, Response};
use xara_host::server::{Host, Input};
use xara_phy::fm::level::FmBandwidth;
use xara_ui::telemetry::{Bitrate, Control, Event, Telemetry, UI_TUNE_LIMIT};
const REGISTERED_AFTER: Time = 5 * SECOND;
pub const HOST_TUNE_LIMIT: Time = 60 * SECOND;

/// How many host connections (command and data ports) are open, for an app embedding the
/// modem: VarAC drops them when it lets go of the modem, sending no command first.
pub static HOST_CONNECTIONS: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);

/// Close the KISS clients' connections when the host's close, for an app that a host program
/// started and closes with it: VarAC leaves its KISS connection open on "Disconnect modem", and
/// reports it breaking unless that happens while it disconnects, as when it kills VARA.
pub static KISS_FOLLOWS_HOST: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
pub const RESTART_DELAY: Time = 3 * SECOND / 10;
const ALIVE_EVERY: Time = 60 * SECOND;
/// How long the channel counts as busy after the built-in monitor last heard a frame of
/// another station's link: longer than a link's quiet turns (IDLE exchanges 10-13 s apart).
const LINK_HOLD: Time = 15 * SECOND;
/// How long the status shows a broadcast's speed and offset after it began, outside a link.
const SPEED_HOLD: Time = 15 * SECOND;
const HOST_INPUTS_PER_CALL: usize = 32;
const KISS_FRAMES_PER_CALL: usize = 16;
/// How much of a broadcast the host asked for is written to the log.
const KISS_PREVIEW: usize = 80;

#[derive(Clone, Copy, PartialEq)]
enum Tuner {
    Host,
    Ui(u64),
}

impl Tuner {
    fn limit(self) -> Time {
        match self {
            Tuner::Host => HOST_TUNE_LIMIT,
            Tuner::Ui(_) => UI_TUNE_LIMIT,
        }
    }
}

pub struct Tnc<M: Modem> {
    station: M,
    host: Host,
    kiss: Option<KissServer>,
    echo: bool,
    keyed: bool,
    forced_off: bool,
    alive_at: Time,
    registered_at: Option<Time>,
    deferred_mycall: Option<Result<Vec<String>, Invalid>>,
    saved_retries: u32,
    busy: bool,
    /// BUSY is held until then while the monitor follows another station's link, so a host
    /// does not beacon or call into its gaps (VarAC beaconed into CT2GXK's link on 14.105,
    /// 2026-12-01, 2 ms after one of its frames).
    link_heard_until: Time,
    /// When the speed in the status was set.
    speed_at: std::cell::Cell<Time>,
    /// The port VarAC looks for VARA's monitor on (8350), served by this modem instead: what
    /// a VARA monitor tells VarAC (BUSY, a BITRATE RX for every VARA frame heard from any
    /// station, IAMALIVE), from this modem's own receiver and built-in monitor. VarAC sends
    /// it BW500 and nothing else, and reads nothing on its data port.
    watcher: Option<Host>,
    /// The bandwidth VarAC set on its monitor port (BW500), while it is connected there
    watcher_bw: Option<xara_phy::hf::level::Bandwidth>,
    telemetry: Option<Telemetry>,
    tune: Option<(Tuner, Time)>,
    restart: bool,
    restart_at: Option<Time>,
    rx: crate::rxtext::RxText,
}

impl<M: Modem> Tnc<M> {
    pub fn new(station: M, host: Host) -> Self {
        HOST_CONNECTIONS.store(0, std::sync::atomic::Ordering::Relaxed);
        Self {
            alive_at: station.now() + ALIVE_EVERY,
            station,
            host,
            kiss: None,
            echo: false,
            keyed: false,
            forced_off: false,
            registered_at: None,
            deferred_mycall: None,
            saved_retries: 0,
            busy: false,
            link_heard_until: Time::MIN,
            speed_at: Default::default(),
            watcher: None,
            watcher_bw: None,
            telemetry: None,
            tune: None,
            restart: false,
            restart_at: None,
            rx: crate::rxtext::RxText::default(),
        }
    }

    pub fn station(&self) -> &M {
        &self.station
    }

    pub fn host(&self) -> &Host {
        &self.host
    }

    pub fn keyed(&self) -> bool {
        self.keyed
    }

    pub fn set_tx_latency(&mut self, t: Time, lag: Time) {
        self.station.set_tx_latency(t, lag);
    }

    pub fn set_echo(&mut self, on: bool) {
        self.echo = on;
    }

    pub fn restart_requested(&self) -> bool {
        self.restart
    }

    pub fn set_telemetry(&mut self, t: Telemetry) {
        self.telemetry = Some(t);
    }

    pub fn force_ptt_off(&mut self, off: bool) {
        if off != self.forced_off {
            self.forced_off = off;
            if self.keyed {
                self.say(Response::Ptt(!off));
            }
        }
    }

    pub fn kiss(&self) -> Option<&KissServer> {
        self.kiss.as_ref()
    }

    pub fn set_kiss(&mut self, k: KissServer) {
        self.kiss = Some(k);
        if !M::KISS_RX_FOLLOWS_CLIENTS {
            self.station.set_kiss_rx(true);
        }
    }

    pub fn service(&mut self) {
        for (client, c) in self.telemetry.as_ref().map(Telemetry::controls).unwrap_or_default() {
            self.control(client, c);
        }
        if let Some(k) = &self.kiss {
            if M::KISS_RX_FOLLOWS_CLIENTS {
                self.station.set_kiss_rx(k.has_clients());
            }
            for (cmd, data) in k.input.try_iter().take(KISS_FRAMES_PER_CALL) {
                // What the host asked to broadcast, so a transmission nobody remembers
                // sending can be identified from the log.
                self.trace(&format!(
                    "host KISS cmd {cmd:02x}, {} B: {}",
                    data.len(),
                    crate::rxtext::kiss_preview(cmd, &data, KISS_PREVIEW)
                ));
                let Some(cmd) = kiss::Command::from_byte(cmd) else { continue };
                if !self.station.kiss(cmd, data) {
                    self.trace("Exceeded KISS buffer");
                }
            }
        }
        self.hold_data();
        self.serve_watcher();
        for _ in 0..HOST_INPUTS_PER_CALL {
            let Ok(i) = self.host.input.try_recv() else { break };
            match i {
                Input::Command(c) => {
                    self.echo(&format!("> {c:?}"));
                    self.command(c);
                }
                Input::Wrong(l) => {
                    self.echo(&format!("> {l:?}"));
                    self.say(Response::Wrong);
                }
                Input::Data(d) => {
                    self.log_data(">", &d);
                    self.station.send(&d);
                    self.hold_data();
                }
                Input::Connected => {
                    HOST_CONNECTIONS.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                    self.toggle_busy();
                }
                Input::Closed => {
                    // One port closing closes the other too, and this comes once for both.
                    HOST_CONNECTIONS.store(0, std::sync::atomic::Ordering::Relaxed);
                    if KISS_FOLLOWS_HOST.load(std::sync::atomic::Ordering::Relaxed) {
                        if let Some(k) = &self.kiss {
                            k.drop_clients();
                        }
                    }
                    self.host_dropped();
                }
            }
        }
        self.flush();
    }

    pub fn process(&mut self, input: &[f64], output: &mut [f64]) {
        self.service();
        self.station.process(input, output);
        let now = self.station.now();
        if now >= self.alive_at {
            self.alive_at += ALIVE_EVERY;
            self.say(Response::IAmAlive);
            self.watch_line(&Response::IAmAlive.to_string());
        }
        if self.registered_at.is_some_and(|t| now >= t) {
            self.registered_at = None;
            self.say(registered(self.station.config()));
            self.say(Response::EncryptionDisabled);
        }
        self.flush();
        self.update_busy(self.station.busy());
        self.limit_tune(now);
        if self.restart_at.is_some_and(|t| now >= t) {
            self.restart_at = None;
            if self.restartable() {
                self.restart = true;
            } else {
                self.controlled("restart".to_string(), false);
            }
        }
        self.publish(input, output);
    }

    fn limit_tune(&mut self, now: Time) {
        let Some((by, until)) = self.tune else { return };
        if !self.station.tuning() {
            self.tune = None;
        } else if now >= until {
            self.stop_tune();
            let what = format!("tune off after {} s", by.limit() / SECOND);
            self.echo(&format!("  {what}"));
            self.emit(|| Event::Control { what, ok: true });
        }
    }

    fn start_tune(&mut self, by: Tuner) -> bool {
        let ok = self.station.tune(true);
        if ok {
            self.tune = Some((by, self.station.now() + by.limit()));
        }
        ok
    }

    fn tuned_by(&self, by: Tuner) -> bool {
        self.tune.is_some_and(|(b, _)| b == by)
    }

    fn stop_tune(&mut self) -> bool {
        self.tune = None;
        self.station.tune(false)
    }

    fn set_drive(&mut self, db: f64) -> f64 {
        let db = db.clamp(DRIVE_MIN_DB, 0.0).round_ties_even();
        self.station.set_drive(db);
        db
    }

    fn host_tune(&mut self, drive: Drive) {
        match drive {
            Drive::OutOfRange => return,
            Drive::Db(db) => {
                self.set_drive(f64::from(db));
            }
            Drive::NotNumeric => {}
        }
        if !self.station.tuning() {
            self.start_tune(Tuner::Host);
        }
    }

    fn control(&mut self, client: u64, c: Control) {
        let (what, ok) = match c {
            Control::Left if self.tuned_by(Tuner::Ui(client)) && self.station.tuning() => {
                self.stop_tune();
                ("tune off: the page that started it is gone".to_string(), true)
            }
            Control::Left => return,
            Control::Tune(true) => ("tune on".to_string(), self.start_tune(Tuner::Ui(client))),
            Control::Tune(false) => ("tune off".to_string(), self.stop_tune()),
            Control::Drive(db) => {
                let before = self.station.options().drive_db;
                let now = self.set_drive(db);
                if now == before {
                    // A slider sends its value again while held: nothing changed, nothing to log.
                    self.emit(|| Event::Control { what: format!("drive {now} dB"), ok: true });
                    return;
                }
                (format!("drive {now} dB"), true)
            }
            Control::Abort => {
                self.stop_tune();
                self.station.abort();
                ("abort".to_string(), true)
            }
            Control::Restart => {
                let ok = self.restartable();
                if ok {
                    self.restart_at = Some(self.station.now() + RESTART_DELAY);
                }
                ("restart".to_string(), ok)
            }
        };
        self.controlled(what, ok);
        self.flush();
    }

    fn controlled(&self, what: String, ok: bool) {
        self.echo(&format!("ui {what}{}", if ok { "" } else { " refused" }));
        self.emit(|| Event::Control { what, ok });
    }

    fn publish(&self, input: &[f64], output: &[f64]) {
        let Some(t) = &self.telemetry else { return };
        let mut link = self.station.link();
        let (now, ptt, busy) = (self.station.now(), self.keyed && !self.forced_off, self.busy);
        let (tuning, drive_db) = (self.station.tuning(), self.station.options().drive_db);
        let tune_left = self.tune.map_or(0.0, |(_, u)| secs(u.saturating_sub(now)));
        let cfg = self.station.config();
        let (retries, buffered) = (cfg.host().retries, self.station.buffered());
        let settled = self.station.idle() && now > self.speed_at.get() + SPEED_HOLD;
        if settled {
            link.afc_hz = None;
        }
        t.audio(input);
        t.update(|s| {
            if settled {
                (s.bitrate, s.modulation) = (None, None);
            }
            s.now = now;
            s.rx.feed(input);
            s.tx.feed(output);
            (s.ptt, s.busy, s.link, s.retries, s.buffered) = (ptt, busy, link, retries, buffered);
            (s.tuning, s.tune_left, s.drive_db) = (tuning, tune_left, drive_db);
            if s.calls != cfg.host().mycalls {
                s.calls = cfg.host().mycalls.clone();
            }
        });
    }

    /// Publishes what the built-in monitor heard: on the console and log, and on the web page.
    pub fn monitor(&mut self, d: crate::monitor::live::Drained) {
        use crate::monitor::record::Record;
        for h in &d.lines {
            match h.line.rec {
                Record::Header { .. } | Record::Ctrl { .. } | Record::Data { .. } | Record::Payload { .. } => {
                    self.link_heard_until = self.station.now() + LINK_HOLD;
                }
                Record::LinkEnd { .. } => self.link_heard_until = Time::MIN,
                _ => {}
            }
        }
        self.update_busy(self.station.busy());
        for h in &d.lines {
            if let Record::Data { level, frames, .. } = &h.line.rec {
                let heard = frames.contains('+') || frames.contains('z');
                let level = xara_phy::hf::level::Record::new(*level).filter(|_| heard);
                if let Some(r) = level {
                    let bps = h.bw.level(r).net_bps().round() as u32;
                    self.watch_line(&Response::Bitrate { level: r.get(), bps, tx: false }.to_string());
                }
            }
        }
        for h in d.lines {
            let text = h.line.text.trim_start();
            self.echo(&format!("monitor {}: {text}", h.bw.hz()));
            let rec = h.line.rec.json(h.line.t, None, &h.line.text);
            self.emit(|| Event::Monitor { bw: h.bw.hz(), text: text.to_string(), rec });
            if let Some(s) = self.rx.heard(h.bw, &h.line) {
                self.received(s);
            }
        }
        if let (Some(json), Some(t)) = (d.heard, &self.telemetry) {
            t.update(|s| s.heard = Some(json));
        }
        // Other stations' frames, as VARA draws everything it hears; in a link, only the
        // link's own frames are drawn.
        if let Some((bw, s)) = d.seen.filter(|_| self.station.idle()) {
            // Labelled with the signal's bandwidth: a 500 Hz beacon the 2300 Hz decoder drew is 500.
            let bw = s.bw.unwrap_or(bw);
            let from = match s.call {
                Some(c) => format!("{} · {c}", bw.hz()),
                None => bw.hz().to_string(),
            };
            self.emit(|| Event::Constellation { ok: s.ok, shape: s.shape, points: s.points, from, sn: s.sn });
        }
    }

    fn echo(&self, s: &str) {
        if self.echo || crate::log::to_file() {
            crate::log::line(self.echo, format_args!("{:10.3} {s}", secs(self.station.now())));
        }
    }

    /// The bytes on the data port, `<` to the host and `>` from it, in the log file only (not
    /// the console): to tell, when a host reports garbled data, what the modem handed over.
    fn log_data(&self, dir: &str, d: &[u8]) {
        if crate::log::to_file() {
            let at = secs(self.station.now());
            crate::log::line(false, format_args!("{at:10.3} {dir} data {} B \"{}\"", d.len(), escaped(d)));
        }
    }

    /// A broadcast handed to the KISS host, in full: what VarAC was given can be compared
    /// with another modem's copy, line for line.
    fn log_kiss(&self, cmd: u8, d: &[u8]) {
        if crate::log::to_file() {
            let at = secs(self.station.now());
            crate::log::line(false, format_args!("{at:10.3} < KISS cmd {cmd:02x} {} B \"{}\"", d.len(), escaped(d)));
        }
    }

    fn trace(&self, s: &str) {
        self.echo(&format!("  {s}"));
        self.emit(|| Event::Trace(s.to_string()));
    }

    /// Received data as text, for the web page and an app embedding the modem.
    fn received(&self, s: String) {
        if s.is_empty() {
            return;
        }
        if let Some(f) = crate::rxtext::sink() {
            f(&s);
        }
        self.emit(|| Event::Received(s));
    }

    fn emit(&self, e: impl FnOnce() -> Event) {
        if let Some(t) = &self.telemetry {
            t.event(self.station.now(), e());
        }
    }

    fn say(&self, r: Response) {
        let s = r.to_string();
        self.echo(&format!("< {s}"));
        self.host.line(&s);
        let Some(t) = &self.telemetry else { return };
        match r {
            Response::Sn(sn) => t.update(|s| s.sn = Some(sn)),
            Response::Bitrate { level, bps, tx } => {
                self.speed_at.set(self.station.now());
                t.update(|s| s.bitrate = Some(Bitrate { level, bps, tx }));
            }
            Response::Disconnected => t.update(|s| (s.sn, s.bitrate, s.modulation) = (None, None, None)),
            _ => {}
        }
        t.event(self.station.now(), Event::Host(r));
    }

    /// The channel is busy when the modem hears a signal on it, or, while idle, when the
    /// monitor is following another station's link.
    fn update_busy(&mut self, signal: bool) {
        let on = signal || (self.station.idle() && self.station.now() < self.link_heard_until);
        if on != self.busy {
            self.report_busy(on);
        }
    }

    /// Serves VarAC's monitor port from this modem (see `watcher`).
    pub fn set_watcher(&mut self, h: Host) {
        self.watcher = Some(h);
    }

    fn watch_line(&self, s: &str) {
        if let Some(w) = &self.watcher {
            w.line(s);
        }
    }

    /// The bandwidth the built-in monitor decodes: what VarAC set on its monitor port, else the
    /// modem's own (the client's BW, else the configured one). None for FM.
    pub fn monitor_bw(&self) -> Option<xara_phy::hf::level::Bandwidth> {
        self.watcher_bw.or_else(|| self.station.hf_bandwidth())
    }

    /// Answers what VarAC sends the monitor port: OK to everything (it sends BW500), the
    /// version when asked; its data port carries nothing either way.
    fn serve_watcher(&mut self) {
        let Some(w) = &self.watcher else { return };
        let mut answers = Vec::new();
        for _ in 0..HOST_INPUTS_PER_CALL {
            let Ok(i) = w.input.try_recv() else { break };
            match i {
                Input::Command(Command::Version) => answers.push(Response::Version(M::VERSION).to_string()),
                Input::Command(c) => {
                    if let Command::Bw(b) = c {
                        self.watcher_bw = Some(match b {
                            xara_host::command::Bw::Hz500 => xara_phy::hf::level::Bandwidth::Hz500,
                            xara_host::command::Bw::Hz2300 => xara_phy::hf::level::Bandwidth::Hz2300,
                            xara_host::command::Bw::Hz2750 => xara_phy::hf::level::Bandwidth::Hz2750,
                        });
                    }
                    self.echo(&format!("> monitor port {c:?}"));
                    answers.push(Response::Ok.to_string());
                }
                Input::Wrong(_) => answers.push(Response::Wrong.to_string()),
                Input::Connected => answers.push(Response::Busy(self.busy).to_string()),
                Input::Closed => self.watcher_bw = None,
                Input::Data(_) => {}
            }
        }
        for a in answers {
            self.watch_line(&a);
        }
    }

    fn report_busy(&mut self, on: bool) {
        self.busy = on;
        self.watch_line(&Response::Busy(on).to_string());
        self.say(Response::Busy(on));
    }

    fn toggle_busy(&mut self) {
        self.report_busy(!self.busy);
    }

    fn hold_data(&self) {
        self.host.hold_data(!self.idle() && self.station.buffered() >= TX_RING_BYTES);
    }

    fn idle(&self) -> bool {
        self.station.idle()
    }

    fn restartable(&self) -> bool {
        self.idle() && !self.station.ptt() && !self.station.tuning()
    }

    fn reconfigure(&mut self, f: impl Fn(&mut M::Config)) -> bool {
        let mut cfg = self.station.config().clone();
        f(&mut cfg);
        self.station.reconfigure(cfg)
    }

    fn set_mycalls(&mut self, calls: Vec<String>) {
        if self.reconfigure(|c| c.host_mut().mycalls = calls.clone()) {
            self.registered_at = Some(self.station.now() + REGISTERED_AFTER);
        }
    }

    fn set_chat(&mut self, on: bool) {
        if !self.reconfigure(|c| c.host_mut().chat = on) {
            self.station.update(|c| c.host_mut().chat = on);
        }
    }

    fn host_dropped(&mut self) {
        if self.tuned_by(Tuner::Host) {
            self.stop_tune();
        }
        self.station.set_listen(false);
        self.station.drop_link();
        self.set_chat(false);
    }

    fn command(&mut self, c: Command) {
        let idle = self.idle();
        let ok = match c {
            Command::Connect { mycall, remote } => !self.station.ptt() && self.station.connect(&mycall, &remote, &[]),
            Command::ConnectVia { mycall, remote, vias } => {
                M::VIAS
                    && !self.station.ptt()
                    && !vias.contains(&mycall)
                    && self.station.connect(&mycall, &remote, &vias)
            }
            Command::Mycall(calls) if !idle => {
                self.deferred_mycall = Some(calls);
                false
            }
            Command::Mycall(Ok(calls)) => {
                self.deferred_mycall = None;
                self.set_mycalls(calls);
                true
            }
            Command::Mycall(Err(Invalid)) => {
                self.say(Response::Wrong);
                true
            }
            Command::CqFrame { call, bw } => idle && self.station.cq_frame(&call, bw.as_deref()),
            Command::Disconnect => {
                self.station.disconnect();
                true
            }
            Command::Abort => {
                self.station.abort();
                true
            }
            Command::Chat(on) if idle => {
                if on {
                    self.toggle_busy();
                }
                self.set_chat(on && self.host.has_cmd_client() && self.host.has_data_client());
                if on {
                    self.station.set_listen(true);
                }
                true
            }
            Command::Chat(_) => false,
            Command::WinlinkSession | Command::P2pSession => {
                self.station.set_p2p(c == Command::P2pSession);
                true
            }
            Command::Retries(v) => {
                let cur = self.station.config().host().retries;
                let new = match v {
                    Ok(0) if self.saved_retries > 0 => Some(self.saved_retries),
                    Ok(0) | Err(Invalid) => None,
                    Ok(n) => {
                        self.saved_retries = cur;
                        Some(u32::from(n))
                    }
                };
                if let Some(n) = new {
                    self.station.update(|c| c.host_mut().retries = n);
                }
                true
            }
            Command::Listen(on) => {
                let linked = !idle;
                self.station.set_listen(on);
                self.say(Response::Ok);
                if linked {
                    self.station.drop_link();
                }
                return;
            }
            Command::Compression(m) => {
                let m = match m {
                    Comp::Off => Compression::Off,
                    Comp::Text => Compression::Text,
                    Comp::Files => Compression::Files,
                };
                self.station.update(|c| c.host_mut().compression = m);
                true
            }
            Command::Bw(b) => idle && self.station.set_bw(b),
            Command::Gateway | Command::Cwid(_) => M::CWID_GATEWAY,
            Command::Public(_) => true,
            Command::TuneOff => {
                self.stop_tune();
                true
            }
            Command::Tune(d) => {
                self.say(Response::Ok);
                self.host_tune(d);
                return;
            }
            Command::DriveLevel(d) => {
                if let Drive::Db(db) = d {
                    self.set_drive(f64::from(db));
                }
                true
            }
            Command::IgnoreKissDcd(on) => {
                self.station.set_ignore_dcd(on);
                true
            }
            Command::TuneQuery => {
                self.say(Response::Tune(self.station.options().drive_db.round()));
                return;
            }
            Command::CleanTxBuffer => {
                self.say(Response::CleanTxBuffer { empty: self.station.buffered() == 0 });
                return;
            }
            Command::Version => {
                self.say(Response::Version(M::VERSION));
                return;
            }
        };
        self.say(if ok { Response::Ok } else { Response::Wrong });
    }

    fn flush(&mut self) {
        while let Some(r) = self.station.pop() {
            match r {
                Report::Trace(t) => self.trace(&t),
                Report::Ptt(on) => {
                    self.keyed = on;
                    if !self.forced_off {
                        self.say(Response::Ptt(on))
                    }
                }
                Report::Busy(on) => self.update_busy(on),
                Report::UnencryptedLink => self.say(Response::UnencryptedLink),
                Report::Line(l) => self.say(Response::Line(l)),
                Report::Kiss(cmd, data) => {
                    self.log_kiss(cmd.byte(), &data);
                    let s = self.rx.kiss(cmd.byte(), &data);
                    self.received(s);
                    if let Some(k) = &self.kiss {
                        k.send(cmd.byte(), &data);
                    }
                }
                Report::Constellation { ok, shape, points, sn } => {
                    self.emit(|| Event::Constellation { ok, shape, points, from: String::new(), sn })
                }
                Report::Bitrate { level, bps, tx, modulation } => {
                    if let Some(t) = &self.telemetry {
                        t.update(|s| s.modulation = Some(modulation));
                    }
                    self.say(Response::Bitrate { level, bps, tx });
                    if !tx {
                        self.watch_line(&Response::Bitrate { level, bps, tx }.to_string());
                    }
                }
                Report::Host(HostEvent::Data(d)) => {
                    self.log_data("<", &d);
                    let s = self.rx.data(&d);
                    self.received(s);
                    self.host.data(&d);
                }
                Report::Host(HostEvent::Disconnected) => {
                    let s = self.rx.disconnected();
                    self.received(s);
                    let deferred = self.deferred_mycall.take();
                    if let Some(Err(Invalid)) = deferred {
                        self.say(Response::Wrong);
                    }
                    self.say(Response::Disconnected);
                    if let Some(Ok(calls)) = deferred {
                        self.set_mycalls(calls);
                    }
                }
                Report::Host(HostEvent::UnableToConnect) => self.emit(|| Event::UnableToConnect),
                Report::Host(HostEvent::TimedOut) => self.emit(|| Event::TimedOut),
                Report::Host(h) => {
                    if let HostEvent::Connected { caller, answerer, .. } = &h {
                        let s = self.rx.connected(caller, answerer);
                        self.received(s);
                    }
                    if let Some(r) = response(h) {
                        self.say(r);
                    }
                }
            }
        }
    }
}

/// Bytes as a log can show them: printable ASCII as is, `"` and `\` escaped, line ends as
/// `\r` `\n`, anything else as `\xNN`, so compressed or binary data stays on one line.
fn escaped(d: &[u8]) -> String {
    use std::fmt::Write;
    let mut s = String::with_capacity(d.len());
    for &b in d {
        match b {
            b'"' => s.push_str("\\\""),
            b'\\' => s.push_str("\\\\"),
            b'\r' => s.push_str("\\r"),
            b'\n' => s.push_str("\\n"),
            0x20..=0x7e => s.push(b as char),
            _ => {
                let _ = write!(s, "\\x{b:02x}");
            }
        }
    }
    s
}

fn registered(cfg: &impl HostConfig) -> Response {
    Response::Registered(cfg.host().registered.then(|| cfg.host().mycalls.clone()))
}

pub fn response(h: HostEvent) -> Option<Response> {
    Some(match h {
        HostEvent::Pending => Response::Pending,
        HostEvent::CancelPending => Response::CancelPending,
        HostEvent::Connected { caller, answerer, vias, bw } => {
            let width = match bw {
                LinkBw::Hf(b) => LinkWidth::Hz(b.hz()),
                LinkBw::Fm(FmBandwidth::Narrow) => LinkWidth::Narrow,
                LinkBw::Fm(FmBandwidth::Wide) => LinkWidth::Wide,
            };
            Response::Connected { caller, answerer, vias, width }
        }
        HostEvent::Disconnected => Response::Disconnected,
        HostEvent::Registered(r) => Response::LinkRegistered(r),
        HostEvent::Buffer(n) => Response::Buffer(n),
        HostEvent::Sn(s) => Response::Sn(s),
        HostEvent::UnableToConnect
        | HostEvent::TimedOut
        | HostEvent::Data(_)
        | HostEvent::Unencrypted
        | HostEvent::RxFrame(_)
        | HostEvent::Log(_) => return None,
    })
}

#[cfg(test)]
mod tests {
    use super::escaped;

    #[test]
    fn logged_data_stays_on_one_line_and_shows_every_byte() {
        assert_eq!(escaped(b"16 <BG:WELCOME.TXT>"), "16 <BG:WELCOME.TXT>");
        assert_eq!(escaped(b"73\r\nDE \"K7NGS\" \\"), r#"73\r\nDE \"K7NGS\" \\"#);
        assert_eq!(escaped(&[0x00, 0x1f, 0x7f, 0xff]), r"\x00\x1f\x7f\xff");
    }
}
