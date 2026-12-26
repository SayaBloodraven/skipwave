use super::scheduler::{Kind, TxFront};
use super::{Arq, Common, MIN_GAP, Modem, Options, Report, secs};
use xara_arq::hf::broadcast::{self, Broadcast, Plan};
use xara_arq::hf::frames::ReplyFormat;
use xara_arq::hf::session::{Config, CtrlIn, DataIn, FrameIn, Keys, Listen, Output, Session, State, Tx};
use xara_arq::host::HostEvent;
use xara_arq::time::{SECOND, Time};
use xara_arq::{cq, kiss};
use xara_host::command::Bw;
use xara_phy::busy::Busy;
use xara_phy::cwid;
use xara_phy::dsp::quantise;
use xara_phy::hf::ctrl::code::{BREAK, CQ, KISS};
use xara_phy::hf::ctrl::{self, Codebook, Fmt, Symbol, frame_audio, leadin_grids};
use xara_phy::hf::frame::term_marker;
use xara_phy::hf::level::{Bandwidth, Record};
use xara_phy::hf::rx::ctrl::{CtrlEntry, rx_entries};
use xara_phy::hf::rx::receiver::{Event, Receiver, Transmission};
use xara_phy::hf::tx::{CWID_BACKOFF_DB, Modulator, tune_symbol};
use xara_phy::rnd::VbRnd;
use xara_ui::telemetry::Link;

const FRAGMENT_GAP: usize = 1920;
const KISS_SALT: u64 = 0x6B69_7373;

struct Unproto {
    bc: Broadcast,
    /// Hears announcements, always at the nominal frequency: any station may be next, and one
    /// station's offset left in the tuning cost the next one's weak announcement (KG9B,
    /// 2026-12-24 12:35Z).
    rx: Receiver,
    /// Read the frames announced, one receiver for each broadcast slot, tuned to the offset its
    /// announcement was measured at.
    slots: Vec<Receiver>,
    /// Reads broadcast frames whose announcement was lost.
    lone: Receiver,
    entries: Vec<CtrlEntry>,
    codes: Vec<u32>,
    cb: Codebook,
    modm: Modulator,
    busy: bool,
    marker: u8,
    reply: ReplyFormat,
    reply_fmt: Fmt,
    /// The slot of the station announced last, whose offset is shown.
    shown: usize,
    /// How far off frequency that station was.
    afc_hz: Option<f64>,
}

impl Unproto {
    fn new(seed: u64) -> Self {
        let cb = kiss::unproto_codebook();
        let entries = kiss::unproto_entries(&cb);
        let mut rx = Receiver::idle(kiss::BW);
        rx.ctrl_afc = false;
        rx.fine_ctrl = true;
        let bc_rx = || {
            let mut r = Receiver::idle(kiss::BW);
            r.confirm_end = false;
            r.retry_failed = true;
            r
        };
        Self {
            bc: Broadcast::new(seed ^ KISS_SALT),
            rx,
            slots: (0..broadcast::RX_SLOTS)
                .map(|_| {
                    let mut r = bc_rx();
                    r.weak_frames = true;
                    r
                })
                .collect(),
            // Reads any station's broadcast with no announcement to measure its offset first,
            // so it does not keep the last station's.
            lone: {
                let mut r = bc_rx();
                r.carry_afc = false;
                r
            },
            entries,
            codes: Vec::new(),
            cb,
            modm: Modulator::new(kiss::BW),
            busy: false,
            marker: 0,
            shown: 0,
            reply: ReplyFormat::default(),
            reply_fmt: Fmt::F0,
            afc_hz: None,
        }
    }
}

/// How long the AFC reading stays up after a station's last frame.
const AFC_HOLD: Time = 5 * SECOND;
/// How long the partner is taken as still being received after a control frame: its offset is
/// known only at the end, and would otherwise never be seen.
const FOLLOW_HOLD: Time = SECOND / 2;

pub struct Station {
    c: Common<Session>,
    rx: Receiver,
    rx_base: Time,
    modm: Modulator,
    grids: [Vec<Symbol>; 3],
    keys: Option<Keys>,
    entries: Vec<CtrlEntry>,
    cb: Option<Codebook>,
    tx_rnd: VbRnd,
    un: Unproto,
    /// Until when the AFC reading stays up after what was last received, and until when that
    /// counts as still being received.
    afc_until: Time,
    follow_until: Time,
}

impl Station {
    pub fn new(cfg: Config, opts: Options) -> Self {
        xara_phy::hf::warm(cfg.bw);
        let bw = cfg.bw;
        let mut s = Self {
            un: Unproto::new(cfg.seed),
            c: Common::new(Session::new(cfg.clone()), cfg, opts, Busy::new(bw)),
            rx: Receiver::idle(bw),
            rx_base: 0,
            modm: Modulator::new(bw),
            grids: leadin_grids(),
            keys: None,
            entries: Vec::new(),
            cb: None,
            tx_rnd: VbRnd::new(),
            afc_until: 0,
            follow_until: 0,
        };
        s.drain();
        s
    }

    pub fn state(&self) -> State {
        self.c.session.state()
    }

    pub fn session(&self) -> &Session {
        &self.c.session
    }

    pub fn is_free(&self) -> bool {
        self.idle() && !self.c.tx.ptt() && !self.c.tx.tuning() && self.un.bc.idle()
    }

    pub fn set_persistence(&mut self, p: f64) {
        self.un.bc.persistence = p;
    }

    pub fn set_busy(&mut self, on: bool) {
        self.un.busy = on;
    }

    fn reset_session(&mut self) {
        self.c.session = Session::new(self.c.cfg.clone());
        self.keys = None;
        self.drain();
    }

    /// Whether other stations' broadcasts are read: while no link is up or being set up, and
    /// while a connect request just answered has not been followed up. Requests at the edge of
    /// hearing are sometimes noise, or come from a station that cannot hear the answer; on
    /// 2026-12-16 two beacons VARA read went by in the 30 s spent waiting on one.
    fn hears_broadcasts(&self) -> bool {
        matches!(self.c.session.state(), State::Listen | State::Answering)
    }

    fn poll_unproto(&mut self) {
        let listening = self.hears_broadcasts();
        if !listening {
            self.un.afc_hz = None;
            if self.un.bc.receiving() {
                self.un.bc.stop_rx();
            }
        }
        let mut codes = Vec::new();
        if listening && self.un.bc.kiss_rx {
            codes.extend(KISS);
        }
        self.un.bc.cq_rx = self.c.cfg.host.chat;
        if listening && self.c.cfg.host.chat {
            codes.push(CQ);
        }
        if codes != self.un.codes {
            let e: Vec<CtrlEntry> = self.un.entries.iter().filter(|e| codes.contains(&e.code)).cloned().collect();
            self.un.rx.set_ctrl_entries((!e.is_empty()).then_some(&e[..]));
            self.un.codes = codes;
        }
        let lone: &[Record] = if listening && self.un.bc.kiss_rx { &[kiss::LONE_LEVEL] } else { &[] };
        self.un.lone.expect(lone, Some(1));
        let ctx = broadcast::Ctx {
            idle: self.idle() && !self.c.tx.ptt() && !self.c.tx.tuning(),
            bw500: self.c.cfg.bw == Bandwidth::Hz500,
            busy: self.un.busy || self.c.busy.is_on(),
            reply: self.un.reply_fmt,
            marker: self.un.marker,
            queued: self.buffered(),
        };
        self.un.bc.poll(self.c.now, ctx);
        let now = self.c.now;
        self.drain_unproto(now);
    }

    fn drain_unproto(&mut self, now: Time) {
        while let Some(e) = self.un.bc.pop() {
            match e {
                broadcast::Event::Pending => self.c.reports.push_back(Report::Host(HostEvent::Pending)),
                broadcast::Event::CancelPending => self.c.reports.push_back(Report::Host(HostEvent::CancelPending)),
                broadcast::Event::Send(p) => self.send_unproto(now, p),
                broadcast::Event::Expect { slot, level, from } => {
                    let rx = &mut self.un.slots[slot];
                    rx.expect_from(level.as_slice(), Some(1), from);
                    if let Some(l) = level {
                        self.c.reports.push_back(unproto_bitrate(l, false));
                    }
                }
                broadcast::Event::Lone => {
                    self.c.reports.push_back(Report::Trace("rx unproto without its header".into()));
                }
                broadcast::Event::Sn(sn) => self.c.reports.push_back(Report::Host(HostEvent::Sn(sn))),
                broadcast::Event::Kiss(cmd, data) => self.c.reports.push_back(Report::Kiss(cmd, data)),
                broadcast::Event::Cq(c) => self.c.reports.push_back(Report::Line(c.host_line())),
            }
        }
    }

    fn send_unproto(&mut self, now: Time, p: Plan) {
        self.c.reports.push_back(Report::Trace(format!("tx c{} L{}x{} unproto", p.code, p.level, p.frames.len())));
        self.c.tx.stop_tune();
        let d = self.c.opts.drive_db;
        let g = ctrl::gain(Fmt::F0, d);
        let ann = frame_audio(&self.grids, &self.un.cb, Fmt::F0, p.code, 0).iter().map(|v| quantise(v * g)).collect();
        let earliest = self.c.tx.after_hold(now);
        self.c.tx.push(ann, 0, earliest, Vec::new(), Kind::Announce);
        let g = self.un.modm.gain(p.level, d);
        let n = p.frames.len();
        for (k, f) in p.frames.iter().enumerate() {
            let rnd = &mut self.tx_rnd;
            let x = self.un.modm.transmission(p.level, &[f], &mut |m| rnd.draw(m));
            let samples = vec![0.0; FRAGMENT_GAP].into_iter().chain(x.iter().map(|v| quantise(v * g))).collect();
            let keyed = vec![unproto_bitrate(p.level, true)];
            self.c.tx.push(samples, 0, now, keyed, Kind::Fragment { last: k + 1 == n });
        }
    }

    /// An announcement heard: its frame is read at the offset the announcement had.
    fn on_announcement(&mut self, ev: Event) {
        let Event::Ctrl(c) = ev else { return };
        let d = &c.det;
        if !self.hears_broadcasts() || !self.c.tx.is_empty() {
            return;
        }
        let t_end = c.t_end48();
        let slot = self.un.bc.on_ctrl(d.code, t_end);
        if let Some(slot) = slot {
            let df = c.afc_hz + d.df_hz;
            self.un.slots[slot].afc_hz = df;
            self.un.shown = slot;
            self.un.afc_hz = Some(df);
            self.afc_until = self.c.now + AFC_HOLD;
        }
        self.c.reports.push_back(Report::Trace(format!(
            "rx c{} f{} hits {} unproto{}",
            d.code,
            d.fmt,
            d.hits,
            if slot.is_some() { "" } else { " ignored" }
        )));
        self.hold_for_broadcast(t_end);
        let now = self.c.now;
        self.drain_unproto(now);
    }

    /// An event from the receiver of broadcast slot `slot`.
    fn on_unproto_event(&mut self, slot: usize, ev: Event) {
        if let Event::Tx(t) = ev {
            if slot == self.un.shown && t.ok().contains(&true) {
                self.un.afc_hz = Some(self.un.slots[slot].afc_hz);
                self.afc_until = self.c.now + AFC_HOLD;
            }
            for f in t.frames.iter().filter(|f| f.frame.ok && !f.missing) {
                let sn = f.frame.snr_avg_db.unwrap_or(f.frame.snr_db);
                self.un.bc.on_frame(slot, t.record, &f.frame.bytes, sn, f.t_end48());
            }
            self.hold_for_broadcast(t.t_end48());
        }
        let now = self.c.now;
        self.drain_unproto(now);
    }

    /// Whether a station is being received whose frequency is known: from a broadcast's
    /// announcement to its end, or the partner's turn to send.
    fn following(&self) -> bool {
        let coming = match self.c.session.state() {
            State::Listen => self.un.bc.receiving(),
            s => s == State::Receiving,
        };
        !self.c.tx.ptt() && (coming || self.c.now < self.follow_until)
    }

    /// How far off frequency the station being received is; kept up a little after its end.
    fn afc(&self) -> Option<f64> {
        if !self.following() && self.c.now >= self.afc_until {
            return None;
        }
        if self.c.session.state() == State::Listen { self.un.afc_hz } else { Some(self.rx.afc_hz) }
    }

    /// Keeps the transmitter off until a broadcast is over, except from a caller waiting for
    /// its answer.
    fn hold_for_broadcast(&mut self, t_end: Time) {
        if self.c.session.state() == State::Listen {
            self.c.tx.hold(t_end + MIN_GAP);
        }
    }

    /// Whether a broadcast being sent or read keeps a frame from the session. Once a caller has
    /// been answered it never does.
    fn broadcast_first(&self) -> bool {
        self.c.session.state() == State::Listen && !self.un.bc.idle()
    }

    fn on_lone_event(&mut self, ev: Event) {
        let Event::Tx(t) = ev else { return };
        for f in t.frames.iter().filter(|f| f.frame.ok && !f.missing) {
            let sn = f.frame.snr_avg_db.unwrap_or(f.frame.snr_db);
            self.un.bc.on_lone_frame(t.record, &f.frame.bytes, sn, f.t_end48());
        }
    }

    fn on_event(&mut self, ev: Event) {
        let now = self.c.now;
        let Some(t_end) = rx_end(&ev).map(|t| self.rx_base + t) else {
            self.drain();
            return;
        };
        self.c.tx.hold(t_end + MIN_GAP);
        // (between links the reading is the broadcasts')
        if self.c.session.state() != State::Listen {
            match &ev {
                Event::Ctrl(_) => {
                    self.afc_until = now + AFC_HOLD;
                    self.follow_until = now + FOLLOW_HOLD;
                }
                Event::Tx(t) if t.ok().contains(&true) => self.afc_until = now + AFC_HOLD,
                _ => {}
            }
        }
        match ev {
            Event::Ctrl(c) => {
                let d = c.det;
                self.un.reply_fmt = self.un.reply.update(d.snr_norm, d.hits, d.fmt).1;
                if self.broadcast_first() {
                    return;
                }
                self.c.reports.push_back(Report::Trace(format!(
                    "rx c{} f{} hits {} sn {:.1} end {:.3} {:?}",
                    d.code,
                    d.fmt,
                    d.hits,
                    d.snr_norm,
                    secs(t_end),
                    self.c.session.state()
                )));
                self.c
                    .session
                    .on_ctrl(now, CtrlIn { code: d.code, fmt: d.fmt, hits: d.hits, snr_norm: d.snr_norm, t_end });
            }
            Event::Tx(t) => {
                if self.broadcast_first() {
                    return;
                }
                let was = self.c.session.state();
                let decoded = t.ok();
                let got: Vec<_> = t.frames.iter().filter(|f| !f.missing && !f.frame.points.is_empty()).collect();
                if !got.is_empty() {
                    let ok = got.iter().all(|f| f.frame.ok);
                    let points = got.iter().flat_map(|f| f.frame.points.iter().copied()).collect();
                    let (shape, sn) = (got[0].frame.shape.name(), super::frames_sn(&got));
                    self.c.reports.push_back(Report::Constellation { ok, shape, points, sn });
                }
                if was == State::Receiving && decoded.len() == 2 && decoded[0] {
                    self.report_bitrate(t.record, false);
                }
                let ok: String = t
                    .frames
                    .iter()
                    .map(|f| match f.frame.bytes.len() {
                        n if f.frame.ok && n >= 3 && f.frame.bytes[n - 3] & 0x20 != 0 => 'z',
                        _ if f.frame.ok => '+',
                        _ => '-',
                    })
                    .collect();
                let rescued = t.frames.iter().filter(|f| f.frame.ok && f.frame.second_look).count();
                self.c.reports.push_back(Report::Trace(format!(
                    "rx L{} [{ok}] end {:.3} {:?}{}",
                    t.record,
                    secs(t_end),
                    self.c.session.state(),
                    if rescued > 0 { format!(" burst: {rescued} read on a second look") } else { String::new() }
                )));
                self.c.session.on_data(now, data_in(&t, t_end));
                let mark = self.c.reports.len();
                self.drain();
                if was == State::Answering {
                    if let Some(i) = (mark..self.c.reports.len())
                        .find(|&i| matches!(self.c.reports[i], Report::Host(HostEvent::Connected { .. })))
                    {
                        self.c.reports.insert(i, Report::UnencryptedLink);
                    }
                }
                if was == State::Receiving && decoded.last() == Some(&true) && self.c.session.state() != State::Qrt {
                    self.report_bitrate(t.record, false);
                }
            }
            Event::Frame(_) => {}
        }
        self.drain();
    }

    fn render(&mut self, t: &Tx) -> (Vec<f64>, Vec<Report>) {
        let d = self.c.opts.drive_db;
        let mut keyed = Vec::new();
        let (mut x, g) = match t {
            Tx::Ctrl { code, fmt, extra } => {
                if *code == BREAK {
                    let r = self.tx_rnd.rand_int(2);
                    self.c.session.set_break_draw(r);
                }
                let cb = self.cb.as_ref().expect("codebook before first control frame");
                (frame_audio(&self.grids, cb, *fmt, *code, *extra), ctrl::gain(*fmt, d))
            }
            Tx::Data { level, frames } => {
                self.report_bitrate(*level, true);
                keyed.extend((1..frames.len()).map(|_| self.bitrate(*level, true)));
                let refs: Vec<&[u8]> = frames.iter().map(Vec::as_slice).collect();
                let rnd = &mut self.tx_rnd;
                (self.modm.transmission(*level, &refs, &mut |m| rnd.draw(m)), self.modm.gain(*level, d))
            }
            Tx::CwId { call, blanks } => {
                let mut x = if *blanks == 0 { vec![0.0; cwid::UNIT] } else { Vec::new() };
                x.extend(cwid::synth(call, *blanks, false));
                (x, 10f64.powf((d - CWID_BACKOFF_DB) / 20.0))
            }
        };
        x.iter_mut().for_each(|v| *v = quantise(*v * g));
        (x, keyed)
    }

    fn bitrate(&self, level: Record, tx: bool) -> Report {
        let l = self.c.session.bandwidth().level(level);
        Report::Bitrate { level: level.get(), bps: l.net_bps().round() as u32, tx, modulation: l.modulation() }
    }

    fn report_bitrate(&mut self, level: Record, tx: bool) {
        let r = self.bitrate(level, tx);
        self.c.reports.push_back(r);
    }

    pub fn bandwidth(&self) -> Bandwidth {
        self.rx.bw
    }
}

impl TxFront for Station {
    fn burst_done(&mut self, kind: Kind, start: Time, end: Time) {
        let heard = end + self.c.tx.latency();
        self.rx.mute(start - self.rx_base, heard - self.rx_base);
        self.rx.mark_tx_end(heard - self.rx_base);
        self.un.rx.mute(start, heard);
        for r in &mut self.un.slots {
            r.mute(start, heard);
        }
        self.un.lone.mute(start, heard);
        let mark = self.c.reports.len();
        if kind == Kind::Session {
            self.c.session.on_tx_done(heard + self.c.opts.ptt_tail);
            self.drain_at(end);
        }
        self.c.tx.release(end, &mut self.c.reports, mark);
        if kind == (Kind::Fragment { last: true }) {
            self.un.bc.tx_done();
            self.drain_unproto(end);
        }
    }
}

impl Modem for Station {
    type Config = Config;
    type Session = Session;
    const VERSION: &'static str = "VERSION VARA HF v4.9.0";
    const VIAS: bool = false;
    const KISS_RX_FOLLOWS_CLIENTS: bool = true;
    const CWID_GATEWAY: bool = true;

    fn common(&self) -> &Common<Session> {
        &self.c
    }

    fn common_mut(&mut self) -> &mut Common<Session> {
        &mut self.c
    }

    fn apply(&mut self, l: Listen) {
        if self.c.listen.as_ref().is_none_or(|o| o.levels != l.levels || o.nframes != l.nframes) {
            self.c.reports.push_back(Report::Trace(format!("expect {:?} x{}", l.levels, l.nframes)));
        }
        if self.keys.as_ref() != Some(&l.keys) {
            let k = &l.keys;
            let mut cb = Codebook::new(k.seed, k.mycalls, k.role, l.bw);
            if let Some((h, r)) = k.connect {
                self.tx_rnd = cb.set_connect_codes_tx_rnd(h, r);
            }
            self.entries = rx_entries(&cb, 0);
            self.cb = Some(cb);
            self.keys = Some(l.keys.clone());
        }
        let answering = self.c.listen_on || self.c.session.state() != State::Listen;
        let entries: Vec<CtrlEntry> =
            self.entries.iter().filter(|e| answering && l.codes.contains(&e.code)).cloned().collect();
        self.rx.set_ctrl_entries((!entries.is_empty()).then_some(&entries[..]));
        self.rx.expect(&l.levels, Some(l.nframes));
        self.rx.linked = l.linked;
        // Another station's frame just before the partner's no longer hides it (see
        // `partner_gap48`).
        self.rx.retry_failed = l.linked;
        self.rx.partner_gap48 = l.partner_gap;
        self.c.listen = Some(l);
    }

    fn drain_at(&mut self, now: Time) {
        if !self.c.pending.is_empty() && self.c.session.state() != State::Listen {
            let d = std::mem::take(&mut self.c.pending);
            self.c.session.send(now, &d);
        }
        let mut txs = Vec::new();
        while let Some(o) = self.c.session.pop() {
            match o {
                Output::Tx(t) => txs.push(t),
                Output::Listen(l) => self.apply(l),
                Output::Host(h) => {
                    if let HostEvent::Connected { caller, .. } = &h {
                        self.un.marker = term_marker(caller.as_bytes());
                    }
                    self.c.reports.push_back(Report::Host(h));
                }
            }
        }
        for t in txs {
            let what = match &t {
                Tx::Ctrl { code, fmt, extra } => format!("tx c{code} f{fmt}{}", if *extra > 0 { "+" } else { "" }),
                Tx::Data { level, frames } => format!("tx L{level}x{}", frames.len()),
                Tx::CwId { .. } => "tx cw".into(),
            };
            self.c.reports.push_back(Report::Trace(format!("{what} {:?}", self.c.session.state())));
            self.c.tx.stop_tune();
            let earliest = if matches!(t, Tx::CwId { .. }) { now } else { self.c.tx.next_start(now) };
            if matches!(t, Tx::Data { .. }) && self.c.session.state() == State::HeaderSent {
                self.c.reports.push_back(Report::UnencryptedLink);
            }
            let (samples, keyed) = self.render(&t);
            self.c.tx.push(samples, 0, earliest, keyed, Kind::Session);
        }
    }

    fn tune_tone(drive_db: f64) -> Vec<f64> {
        tune_symbol(drive_db).iter().map(|&v| quantise(v)).collect()
    }

    fn idle(&self) -> bool {
        self.c.session.state() == State::Listen && self.c.tx.is_empty()
    }

    fn link(&self) -> Link {
        let s = &self.c.session;
        Link {
            state: format!("{:?}", s.state()),
            level: s.level().get(),
            peer: s.peer().to_string(),
            bw: s.bandwidth().hz().to_string(),
            passband: s.bandwidth().passband(),
            attempts: s.attempts(),
            afc_hz: self.afc(),
            following: self.following(),
        }
    }

    fn reconfigure(&mut self, cfg: Config) -> bool {
        if !self.idle() {
            return false;
        }
        if cfg.bw != self.rx.bw {
            self.rx = Receiver::idle(cfg.bw);
            self.rx_base = self.c.now;
            self.modm = Modulator::new(cfg.bw);
        }
        self.c.cfg = cfg;
        self.reset_session();
        true
    }

    fn process(&mut self, input: &[f64], output: &mut [f64]) {
        let (t0, n) = (self.c.now, input.len());
        let fed = self.key_block(t0, input, output);
        self.c.now = t0 + n as Time;
        self.c.busy.set_bw(self.c.session.bandwidth());
        let forced = self.c.tx.ptt() || !self.c.tx.is_empty() || self.c.session.state() != State::Listen;
        for e in self.c.busy.feed(input, forced) {
            self.c.reports.push_back(Report::Busy(e));
        }
        for ev in self.rx.feed(&fed) {
            self.on_event(ev);
        }
        for ev in self.un.rx.feed(&fed) {
            self.on_announcement(ev);
        }
        for i in 0..self.un.slots.len() {
            for ev in self.un.slots[i].feed(&fed) {
                self.on_unproto_event(i, ev);
            }
        }
        for ev in self.un.lone.feed(&fed) {
            self.on_lone_event(ev);
        }
        if self.c.session.next_deadline().is_some_and(|d| d <= self.c.now) {
            self.c.session.poll(self.c.now);
        }
        self.drain();
        // Between links the next caller may be any station: the last partner's offset would
        // only hide a weak call.
        if self.c.session.state() == State::Listen {
            self.rx.afc_hz = 0.0;
        }
        self.poll_unproto();
    }

    fn connect(&mut self, mycall: &str, remote: &str, vias: &[String]) -> bool {
        if !vias.is_empty() {
            return false;
        }
        if self.c.session.state() == State::Answering && !self.c.tx.ptt() && self.c.tx.is_empty() {
            self.un.bc.stop_rx();
            self.reset_session();
        }
        if self.c.session.state() != State::Listen || !self.un.bc.idle() {
            return false;
        }
        self.c.session.connect(self.c.now, Some(mycall), remote);
        self.drain();
        true
    }

    fn kiss(&mut self, cmd: kiss::Command, data: Vec<u8>) -> bool {
        let ok = self.un.bc.kiss(cmd, data);
        self.poll_unproto();
        ok
    }

    fn cq_frame(&mut self, call: &str, bw: Option<&str>) -> bool {
        let Some(bw) = bw else { return false };
        let ok = self.is_free() && self.un.bc.cq_frame(call, bw.parse().unwrap_or(Bandwidth::Hz2750));
        self.poll_unproto();
        ok
    }

    fn set_ignore_dcd(&mut self, on: bool) {
        self.un.bc.ignore_dcd = on;
    }

    fn hf_bandwidth(&self) -> Option<Bandwidth> {
        Some(self.bandwidth())
    }

    fn set_bw(&mut self, bw: Bw) -> bool {
        let mut cfg = self.c.cfg.clone();
        cfg.bw = match bw {
            Bw::Hz500 => Bandwidth::Hz500,
            Bw::Hz2300 => Bandwidth::Hz2300,
            Bw::Hz2750 => Bandwidth::Hz2750,
        };
        self.reconfigure(cfg)
    }

    fn set_p2p(&mut self, on: bool) {
        self.update(|c| c.p2p = on);
        self.c.session.reset_timing();
    }

    fn set_kiss_rx(&mut self, on: bool) {
        self.un.bc.kiss_rx = on;
    }
}

impl Arq for Session {
    type Config = Config;
    type Listen = Listen;

    fn listening(&self) -> bool {
        self.state() == State::Listen
    }

    fn buffered(&self) -> usize {
        Session::buffered(self)
    }

    fn config_mut(&mut self) -> &mut Config {
        Session::config_mut(self)
    }

    fn send(&mut self, now: Time, data: &[u8]) {
        Session::send(self, now, data)
    }

    fn disconnect(&mut self, now: Time) {
        Session::disconnect(self, now)
    }

    fn abort(&mut self, now: Time) {
        Session::abort(self, now)
    }

    fn drop_link(&mut self) {
        Session::drop_link(self)
    }
}

fn unproto_bitrate(level: Record, tx: bool) -> Report {
    let level = if level == cq::RECORD { Record::ONE } else { level };
    let l = kiss::BW.level(level);
    Report::Bitrate { level: level.get(), bps: l.net_bps().round() as u32, tx, modulation: l.modulation() }
}

fn rx_end(ev: &Event) -> Option<Time> {
    match ev {
        Event::Ctrl(c) => Some(c.t_end48()),
        Event::Tx(t) => Some(t.t_end48()),
        Event::Frame(_) => None,
    }
}

fn data_in(t: &Transmission, t_end: Time) -> DataIn {
    let frames = t
        .frames
        .iter()
        .map(|f| FrameIn {
            ok: f.frame.ok && !f.missing,
            bytes: if f.frame.ok { f.frame.bytes.clone() } else { Vec::new() },
            snr_db: f.frame.snr_avg_db.unwrap_or(f.frame.snr_db),
        })
        .collect();
    DataIn { level: t.record, frames, t_end }
}
