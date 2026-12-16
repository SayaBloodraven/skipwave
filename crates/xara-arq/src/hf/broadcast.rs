use crate::cq;
use crate::hf::frames::queue_hint;
use crate::kiss::{self, BW, Command, MAX_QUEUED_BYTES, Push, Reassembler};
use crate::rng::XorShift;
use crate::time::{SECOND, Time};
use std::collections::VecDeque;
use xara_phy::hf::ctrl::Fmt;
use xara_phy::hf::ctrl::code::CQ;
use xara_phy::hf::frame::Control;
use xara_phy::hf::level::{Bandwidth, Record};

pub(crate) const PERSIST_TICK: Time = SECOND / 5;
pub(crate) const DCD_HOLD: Time = SECOND / 5;
/// How long a broadcast read without its announcement waits for the announced copy.
const LONE_HOLD: Time = SECOND / 2;
/// Two readings of one frame agree on when it ended to well within this.
const SAME_FRAME: Time = SECOND;
pub const DEFAULT_PERSISTENCE: f64 = 0.3;
/// Announced broadcasts followed at once. A Path Finder request to all is answered by
/// several stations together: on 2026-12-15 five announcements of four minutes' replies came
/// while the one before was still awaited, and were passed over, though one of them was a
/// reply VARA read. Each is read by its own receiver.
pub const RX_SLOTS: usize = 3;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Plan {
    pub code: u32,
    pub level: Record,
    pub frames: Vec<Vec<u8>>,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Event {
    Pending,
    CancelPending,
    Send(Plan),
    /// Receiver `slot` is to look for a frame at `level` from `from`, the end of its
    /// announcement; `None` when it has nothing to look for.
    Expect {
        slot: usize,
        level: Option<Record>,
        from: Time,
    },
    /// What follows was read without its announcement.
    Lone,
    Sn(f64),
    Kiss(Command, Vec<u8>),
    Cq(cq::Cq),
}

#[derive(Clone, Copy, Debug, Default)]
pub struct Ctx {
    pub idle: bool,
    pub bw500: bool,
    pub busy: bool,
    pub reply: Fmt,
    pub marker: u8,
    pub queued: usize,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Phase {
    Idle,
    Tx,
}

/// An announced broadcast being read.
struct Slot {
    level: Record,
    until: Time,
    reasm: Reassembler,
}

pub struct Broadcast {
    pub persistence: f64,
    pub ignore_dcd: bool,
    pub kiss_rx: bool,
    pub cq_rx: bool,
    queue: VecDeque<(Command, Vec<u8>)>,
    queued: usize,
    cq: Option<Vec<u8>>,
    phase: Phase,
    slots: [Option<Slot>; RX_SLOTS],
    last_busy: Option<Time>,
    next_try: Time,
    rng: XorShift,
    out: VecDeque<Event>,
    /// Ends and bytes of the last announced frames read.
    heard: VecDeque<(Time, Vec<u8>)>,
    lone: VecDeque<Lone>,
    /// End of the last unannounced frame with more to follow.
    more: Option<Time>,
}

struct Lone {
    t_end: Time,
    frame: Vec<u8>,
    snr_db: f64,
    cmd: Command,
    data: Vec<u8>,
}

pub fn window(level: Record) -> Time {
    let l = BW.level(level);
    let lead = f64::from(l.lead_in()) * l.symbol_period();
    ((4.0 * lead + l.airtime()) * SECOND as f64) as Time
}

impl Broadcast {
    pub fn new(seed: u64) -> Self {
        Self {
            persistence: DEFAULT_PERSISTENCE,
            ignore_dcd: false,
            kiss_rx: false,
            cq_rx: false,
            queue: VecDeque::new(),
            queued: 0,
            cq: None,
            phase: Phase::Idle,
            slots: Default::default(),
            last_busy: None,
            next_try: 0,
            rng: XorShift::new(seed),
            out: VecDeque::new(),
            heard: VecDeque::new(),
            lone: VecDeque::new(),
            more: None,
        }
    }

    pub fn pop(&mut self) -> Option<Event> {
        self.out.pop_front()
    }

    pub fn idle(&self) -> bool {
        self.phase == Phase::Idle && !self.receiving() && self.cq.is_none()
    }

    pub fn receiving(&self) -> bool {
        self.slots.iter().any(Option::is_some)
    }

    pub fn queued(&self) -> usize {
        self.queued
    }

    pub fn kiss(&mut self, cmd: Command, data: Vec<u8>) -> bool {
        if self.queued + data.len() > MAX_QUEUED_BYTES {
            return false;
        }
        self.queued += data.len();
        self.queue.push_back((cmd, data));
        true
    }

    pub fn cq_frame(&mut self, call: &str, bw: Bandwidth) -> bool {
        match (self.idle(), cq::frame(call, bw)) {
            (true, Some(f)) => {
                self.cq = Some(f);
                true
            }
            _ => false,
        }
    }

    pub fn poll(&mut self, now: Time, ctx: Ctx) {
        if ctx.busy {
            self.last_busy = Some(now);
        }
        for i in 0..RX_SLOTS {
            if self.slots[i].as_ref().is_some_and(|s| now >= s.until) {
                self.end_rx(i);
            }
        }
        self.release_lone(now);
        if self.phase != Phase::Idle || self.receiving() || !ctx.idle {
            return;
        }
        if let Some(f) = self.cq.take() {
            self.start(Plan { code: CQ, level: cq::RECORD, frames: vec![f] });
            return;
        }
        if self.queue.is_empty() || now < self.next_try {
            return;
        }
        if ctx.bw500 && !self.ignore_dcd {
            if ctx.busy || self.last_busy.is_some_and(|t| now < t + DCD_HOLD) {
                return;
            }
            if self.persistence < self.rng.uniform() {
                self.next_try = now + PERSIST_TICK;
                return;
            }
        }
        while let Some((cmd, data)) = self.queue.pop_front() {
            self.queued -= data.len();
            let Ok((level, fields)) = kiss::encode(cmd, &data).and_then(|b| kiss::fragments(&b)) else { continue };
            let frames = fields
                .iter()
                .map(|f| {
                    let hint = queue_hint(BW, level, ctx.queued.saturating_sub(f.len()));
                    kiss::frame(f, level, Control { reply: ctx.reply.bits(), compressed: false, hint }, ctx.marker)
                })
                .collect();
            self.start(Plan { code: kiss::code_for_level(level), level, frames });
            return;
        }
    }

    fn start(&mut self, p: Plan) {
        self.phase = Phase::Tx;
        self.out.push_back(Event::Pending);
        self.out.push_back(Event::Send(p));
    }

    pub fn tx_done(&mut self) {
        if self.phase == Phase::Tx {
            self.phase = Phase::Idle;
            self.out.push_back(Event::CancelPending);
        }
    }

    /// A frame read without a control frame announcing it. The announcement is one second and a
    /// half of single tones and is lost on its own often enough: on 2026-12-13 33 beacons and
    /// messages of a night's 480 or so arrived whole with no announcement, or with one after
    /// which the search missed the frame. They are handed over unless the announced way
    /// delivers the same frame.
    pub fn on_lone_frame(&mut self, level: Record, bytes: &[u8], snr_db: f64, t_end: Time) {
        if !self.kiss_rx || level != kiss::LONE_LEVEL {
            return;
        }
        let tail = self.more.take().is_some_and(|t| t_end - t < 2 * window(level));
        if kiss::has_more(bytes) {
            self.more = Some(t_end);
        } else if let Some((cmd, data)) = kiss::lone_broadcast(bytes, level).filter(|_| !tail) {
            self.lone.push_back(Lone { t_end, frame: bytes.to_vec(), snr_db, cmd, data });
        }
    }

    fn release_lone(&mut self, now: Time) {
        while self.lone.front().is_some_and(|l| now >= l.t_end + LONE_HOLD) {
            let Some(l) = self.lone.pop_front() else { return };
            if self.heard.iter().any(|(t, f)| (t - l.t_end).abs() < SAME_FRAME && *f == l.frame) {
                continue;
            }
            self.out.push_back(Event::Lone);
            self.out.push_back(Event::Sn(l.snr_db));
            self.out.push_back(Event::Kiss(l.cmd, l.data));
        }
    }

    fn end_rx(&mut self, slot: usize) {
        if self.slots[slot].take().is_some() {
            self.out.push_back(Event::Expect { slot, level: None, from: 0 });
        }
    }

    /// Gives up the announced broadcasts still being read: a link has the receiver now.
    pub fn stop_rx(&mut self) {
        for i in 0..RX_SLOTS {
            self.end_rx(i);
        }
    }

    /// An announcement ending at `t_end`: taken, and the receiver it is given said with
    /// [`Event::Expect`], unless this station is sending or every receiver is busy.
    pub fn on_ctrl(&mut self, code: u32, t_end: Time) -> bool {
        if self.phase != Phase::Idle {
            return false;
        }
        let level = match kiss::level_for_code(code) {
            Some(l) if self.kiss_rx => l,
            None if code == CQ && self.cq_rx => cq::RECORD,
            _ => return false,
        };
        let Some(slot) = self.slots.iter().position(Option::is_none) else { return false };
        self.slots[slot] = Some(Slot { level, until: t_end + window(level), reasm: Reassembler::default() });
        self.out.push_back(Event::Expect { slot, level: Some(level), from: t_end });
        true
    }

    /// A frame read by receiver `slot`. A frame another receiver has already read (two
    /// announcements close together: the earlier one's search can find the later one's
    /// frame) is left to that one, so nothing is handed over twice.
    pub fn on_frame(&mut self, slot: usize, level: Record, bytes: &[u8], snr_db: f64, t_end: Time) {
        let Some(want) = self.slots.get(slot).and_then(|s| s.as_ref()).map(|s| s.level) else { return };
        if level != want {
            return;
        }
        if self.heard.iter().any(|(t, f)| (t - t_end).abs() < SAME_FRAME && f == bytes) {
            return;
        }
        self.heard.push_back((t_end, bytes.to_vec()));
        if self.heard.len() > 8 {
            self.heard.pop_front();
        }
        self.out.push_back(Event::Sn(snr_db));
        if level == cq::RECORD {
            if let Some(c) = cq::parse(bytes) {
                self.out.push_back(Event::Cq(c));
            }
            return self.end_rx(slot);
        }
        let Some(s) = self.slots[slot].as_mut() else { return };
        match s.reasm.push(bytes, level) {
            Push::More => s.until = t_end + window(level),
            Push::Done(b) => {
                if let Some((cmd, data)) = kiss::decode(&b) {
                    self.out.push_back(Event::Kiss(cmd, data));
                }
                self.end_rx(slot);
            }
            Push::Dropped => {}
        }
    }
}
