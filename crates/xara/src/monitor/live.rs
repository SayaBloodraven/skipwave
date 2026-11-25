//! The monitor built into the modem (`xara --monitor`): the passive decoder `xara-monitor`
//! runs, fed with the modem's own capture, so one program on one sound card both works its
//! own links and shows everyone else's, as VARA's monitor does.
//!
//! A decoder only reads links at its own bandwidth, so there is one per bandwidth (500 and
//! 2300 Hz, and 2750 when the modem uses it), each on its own thread. They are fed through
//! bounded queues and audio is dropped, never waited for, when they fall behind: the modem's
//! timing comes first. What they decode is collected here for the modem loop to publish.

use std::collections::{HashMap, VecDeque};
use std::sync::mpsc::{Receiver, SyncSender, TrySendError, sync_channel};
use std::sync::{Arc, Mutex};
use std::thread::{self, JoinHandle};

use super::record::{Body, Record};
use super::ui::Heard;
use super::{Line, Monitor, MonitorOpts};
use crate::audio::{BLOCK, RATE};
use crate::lock;
use xara_phy::call::call_hash;
use xara_phy::hf::level::Bandwidth;

/// Samples handed to the decoders at a time: 100 ms.
const BATCH: usize = RATE as usize / 10;
/// Batches a decoder may fall behind before audio is dropped: 10 s.
const QUEUE: usize = 100;
/// A CQ decodes at every bandwidth; the same one again within this many seconds is not repeated.
const CQ_REPEAT_S: f64 = 10.0;
/// Control frames, broadcast announcements and KISS frames also decode at every bandwidth: the
/// same one from another decoder within this many seconds is the same transmission.
const SAME_S: f64 = 3.0;
/// Callsign-shaped pieces of decoded text kept for naming answerers: bounded.
const CANDIDATES: usize = 20_000;

/// One decoded line, with the bandwidth of the decoder that heard it.
#[derive(Clone, Debug, PartialEq)]
pub struct Heard1 {
    pub bw: Bandwidth,
    pub line: Line,
}

#[derive(Default)]
struct Out {
    lines: VecDeque<Heard1>,
    heard: Heard,
    heard_changed: bool,
    recent_cq: Vec<(String, f64)>,
    recent: Vec<(String, Bandwidth, f64)>,
    /// VARA sends an answerer's call only as a 24-bit hash. Every callsign-shaped piece of
    /// text heard in the clear (CQs, callers' headers, beacons, link text) is hashed the same
    /// way, so a hash can be shown as the call once that call has been heard anywhere.
    calls: HashMap<u32, String>,
}

/// Whether `s` looks like an amateur call: letters and digits, a digit inside, a letter last.
fn call_shaped(s: &str) -> bool {
    let b = s.as_bytes();
    (3..=7).contains(&b.len())
        && b.iter().all(u8::is_ascii_alphanumeric)
        && b.last().is_some_and(u8::is_ascii_alphabetic)
        && b[1..b.len() - 1].iter().any(u8::is_ascii_digit)
}

/// The callsign-shaped pieces of `bytes`: every piece of every run of letters and digits,
/// since beacons run their fields together (VarAC: grid square, then call).
fn candidates(bytes: &[u8]) -> Vec<String> {
    let mut out = Vec::new();
    for run in bytes.split(|b| !b.is_ascii_alphanumeric()) {
        let run = String::from_utf8_lossy(run).to_ascii_uppercase();
        for i in 0..run.len() {
            for j in i + 3..=run.len().min(i + 7) {
                if call_shaped(&run[i..j]) {
                    out.push(run[i..j].to_string());
                }
            }
        }
    }
    out
}

/// A VarAC beacon, sent as a generic KISS frame: a few characters of its own, the 6-character
/// grid square, then the call padded with spaces, e.g. "20CFM08TEK4DND      ". How many
/// characters come before the grid is not known for certain, so the grid is looked for
/// anywhere, and what follows it must be a whole callsign.
#[derive(Debug, PartialEq, Eq)]
struct Beacon {
    call: String,
    grid: String,
}

fn grid6(g: &[u8]) -> bool {
    let field = |c: u8| (b'A'..=b'R').contains(&c.to_ascii_uppercase());
    let sub = |c: u8| (b'A'..=b'X').contains(&c.to_ascii_uppercase());
    g.len() == 6 && field(g[0]) && field(g[1]) && g[2..4].iter().all(u8::is_ascii_digit) && sub(g[4]) && sub(g[5])
}

fn varac_beacon(cmd: u8, data: &[u8]) -> Option<Beacon> {
    if cmd != 2 || data.len() > 64 {
        return None;
    }
    let s = std::str::from_utf8(data).ok()?.trim_end();
    if !s.bytes().all(|c| c.is_ascii_alphanumeric() || c == b'-') {
        return None;
    }
    (0..s.len().saturating_sub(6)).find_map(|i| {
        let (grid, rest) = (&s[i..i + 6], &s[i + 6..]);
        let call = rest.to_ascii_uppercase();
        let base = call.split('-').next().unwrap_or_default();
        (grid6(grid.as_bytes()) && call_shaped(base)).then(|| Beacon { call, grid: grid.to_ascii_uppercase() })
    })
}

/// The `#XXXXXX` answerer hashes in `text`, each with its 24-bit value.
fn hashes(text: &str) -> Vec<(String, u32)> {
    text.split(|c: char| !(c == '#' || c.is_ascii_hexdigit()))
        .filter_map(|w| w.strip_prefix('#').filter(|h| h.len() == 6).map(|h| (w.to_string(), h)))
        .filter_map(|(w, h)| u32::from_str_radix(h, 16).ok().map(|v| (w, v)))
        .collect()
}

/// What makes a record the same transmission when another decoder reports it too; None for
/// records only the decoder at the link's own bandwidth can produce.
fn same_key(r: &Record) -> Option<String> {
    Some(match r {
        Record::Ctrl { sender, code, key, .. } => format!("ctrl {sender:?} {code} {}", key.name),
        Record::Unproto { code, .. } => format!("unproto {code}"),
        Record::Kiss { cmd, data, .. } => format!("kiss {cmd} {data:?}"),
        Record::Learned { key, .. } => format!("learned {}", key.name),
        _ => return None,
    })
}

impl Out {
    fn learn(&mut self, call: &str) {
        if self.calls.len() >= CANDIDATES {
            self.calls.clear();
        }
        self.calls.insert(call_hash(call.as_bytes()), call.to_string());
    }

    fn learn_from(&mut self, r: &Record) {
        match r {
            Record::Cq { call: Some(c), .. } | Record::Header { call: c, .. } => {
                let c = c.to_ascii_uppercase();
                self.learn(&c);
                // The SSID is part of the hashed call; the plain call may be in use too.
                if let Some((base, _)) = c.split_once('-') {
                    self.learn(base);
                }
            }
            Record::Kiss { data, .. } | Record::Payload { body: Body::Data { data, .. }, .. } => {
                for c in candidates(data) {
                    self.learn(&c);
                }
            }
            _ => {}
        }
    }

    /// `text` with every answerer hash whose call has been heard shown as that call.
    fn named(&self, text: &str) -> String {
        let mut t = text.to_string();
        for (w, h) in hashes(text) {
            if let Some(c) = self.calls.get(&h) {
                t = t.replace(&w, c);
            }
        }
        t
    }

    fn take(&mut self, bw: Bandwidth, mut l: Line) {
        if let Record::Cq { line, .. } = &l.rec {
            self.recent_cq.retain(|(_, t)| l.t - t < CQ_REPEAT_S);
            if self.recent_cq.iter().any(|(c, _)| c == line) {
                return;
            }
            self.recent_cq.push((line.clone(), l.t));
        }
        if let Some(k) = same_key(&l.rec) {
            self.recent.retain(|(_, _, t)| (l.t - t).abs() < SAME_S);
            if self.recent.iter().any(|(r, b, _)| *r == k && *b != bw) {
                return;
            }
            self.recent.push((k, bw, l.t));
        }
        self.learn_from(&l.rec);
        l.text = self.named(&l.text);
        self.heard.note(l.t, &l.rec);
        if let Record::Kiss { cmd, data, .. } = &l.rec {
            if let Some(b) = varac_beacon(*cmd, data) {
                self.learn(&b.call);
                l.text = format!("VarAC beacon {} {}   ({})", b.call, b.grid, l.text.trim());
                self.heard.note_station(l.t, b.call, "beacon", None);
            }
        }
        let calls = &self.calls;
        self.heard.rename(|name| hashes(name).first().and_then(|(_, h)| calls.get(h).cloned()));
        self.heard_changed = true;
        self.lines.push_back(Heard1 { bw, line: l });
    }
}

/// What the decoders produced since the last `drain`.
#[derive(Debug, Default)]
pub struct Drained {
    pub lines: Vec<Heard1>,
    /// The heard list as JSON, when it changed.
    pub heard: Option<String>,
    /// Milliseconds of audio dropped because the decoders fell behind.
    pub dropped_ms: u64,
}

pub struct LiveMonitor {
    feeds: Vec<(Bandwidth, SyncSender<Vec<f64>>)>,
    workers: Vec<JoinHandle<()>>,
    out: Arc<Mutex<Out>>,
    batch: Vec<f64>,
    dropped: u64,
}

/// The bandwidths to decode for a modem at `modem`.
pub fn bandwidths(modem: Bandwidth) -> Vec<Bandwidth> {
    let mut v = vec![Bandwidth::Hz500, Bandwidth::Hz2300];
    if modem == Bandwidth::Hz2750 {
        v.push(Bandwidth::Hz2750);
    }
    v
}

impl LiveMonitor {
    /// Starts one decoder per bandwidth. The keying must already be selected.
    pub fn start(bws: &[Bandwidth], opts: &MonitorOpts) -> std::io::Result<Self> {
        let out = Arc::new(Mutex::new(Out::default()));
        let (mut feeds, mut workers) = (Vec::new(), Vec::new());
        for &bw in bws {
            let (tx, rx) = sync_channel(QUEUE);
            let (m, o) = (Monitor::new(bw, opts), out.clone());
            let w = thread::Builder::new().name(format!("monitor-{}", bw.hz())).spawn(move || decode(m, &rx, &o))?;
            feeds.push((bw, tx));
            workers.push(w);
        }
        Ok(Self { feeds, workers, out, batch: Vec::with_capacity(BATCH), dropped: 0 })
    }

    /// Hands the decoders a block of the modem's capture; never blocks.
    pub fn feed(&mut self, x: &[f64]) {
        self.batch.extend_from_slice(x);
        if self.batch.len() < BATCH {
            return;
        }
        let b = std::mem::replace(&mut self.batch, Vec::with_capacity(BATCH));
        let mut late = false;
        for (_, tx) in &self.feeds {
            if let Err(TrySendError::Full(_)) = tx.try_send(b.clone()) {
                late = true;
            }
        }
        if late {
            self.dropped += (b.len() as u64 * 1000) / u64::from(RATE);
        }
    }

    /// Like `feed`, but waits for the decoders instead of dropping: for recorded or simulated
    /// input that runs faster than real time. The modem uses `feed`.
    pub fn feed_waiting(&mut self, x: &[f64]) {
        self.batch.extend_from_slice(x);
        if self.batch.len() < BATCH {
            return;
        }
        let b = std::mem::replace(&mut self.batch, Vec::with_capacity(BATCH));
        for (_, tx) in &self.feeds {
            let _ = tx.send(b.clone());
        }
    }

    pub fn drain(&mut self) -> Drained {
        let mut o = lock(&self.out);
        let heard = std::mem::take(&mut o.heard_changed).then(|| o.heard.json());
        let d = Drained { lines: o.lines.drain(..).collect(), heard, dropped_ms: self.dropped };
        drop(o);
        self.dropped = 0;
        d
    }

    pub fn bandwidths(&self) -> Vec<Bandwidth> {
        self.feeds.iter().map(|(b, _)| *b).collect()
    }
}

impl Drop for LiveMonitor {
    fn drop(&mut self) {
        self.feeds.clear();
        for w in self.workers.drain(..) {
            let _ = w.join();
        }
    }
}

fn decode(mut m: Monitor, rx: &Receiver<Vec<f64>>, out: &Mutex<Out>) {
    let bw = m.bw;
    for x in rx {
        for c in x.chunks(BLOCK) {
            m.feed(c);
        }
        let mut o = None;
        while let Some(l) = m.pop() {
            o.get_or_insert_with(|| lock(out)).take(bw, l);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use xara_arq::cq::{Bw, Cq};

    fn cq(call: &str, t: f64) -> Line {
        let rec = Record::cq(&Cq { call: call.into(), bw: Some(Bw::Known(Bandwidth::Hz500)) });
        Line { t, text: rec.text(), rec }
    }

    #[test]
    fn a_cq_heard_by_several_decoders_shows_once() {
        let mut o = Out::default();
        o.take(Bandwidth::Hz500, cq("N1CALL", 1.0));
        o.take(Bandwidth::Hz2300, cq("N1CALL", 1.2));
        o.take(Bandwidth::Hz2300, cq("N2CALL", 1.3));
        o.take(Bandwidth::Hz500, cq("N1CALL", 12.0));
        let got: Vec<_> = o.lines.iter().map(|h| (h.bw, h.line.t)).collect();
        assert_eq!(got, [(Bandwidth::Hz500, 1.0), (Bandwidth::Hz2300, 1.3), (Bandwidth::Hz500, 12.0)]);
        assert!(o.heard_changed && o.heard.json().contains("N2CALL"));
    }

    #[test]
    fn a_frame_every_decoder_reads_shows_once() {
        let unproto = |t| {
            let rec = Record::Unproto { code: 48, fmt: xara_phy::hf::ctrl::Fmt::F0, hits: 21, snr: -14.9 };
            Line { t, text: rec.text(), rec }
        };
        let mut o = Out::default();
        o.take(Bandwidth::Hz500, unproto(1.0));
        o.take(Bandwidth::Hz2300, unproto(1.1));
        o.take(Bandwidth::Hz500, unproto(1.5));
        o.take(Bandwidth::Hz2300, unproto(9.0));
        let got: Vec<_> = o.lines.iter().map(|h| (h.bw, h.line.t)).collect();
        assert_eq!(got, [(Bandwidth::Hz500, 1.0), (Bandwidth::Hz500, 1.5), (Bandwidth::Hz2300, 9.0)]);
    }

    #[test]
    fn answerer_hashes_are_named_from_calls_heard_in_the_clear() {
        use super::super::record::KeyRef;
        use xara_phy::hf::ctrl::{Fmt, Role};
        use xara_phy::hf::rx::blind::Key;
        assert!(call_shaped("KQ4QWH") && call_shaped("N1AMD") && call_shaped("K4DND") && call_shaped("W1AW"));
        assert!(!call_shaped("ABC") && !call_shaped("123") && !call_shaped("N1") && !call_shaped("N1AMD7"));
        assert!(candidates(b"20OFM05PKKQ4QWH").contains(&"KQ4QWH".to_string()));
        let h = call_hash(b"KQ4QWH");
        let key = KeyRef { key: Key::Answerer(h), name: format!("#{h:06X}") };
        let ctrl = Record::Ctrl {
            sender: Role::Answerer,
            code: 25,
            fmt: Fmt::F1,
            hits: 15,
            total: 15,
            snr: None,
            df: 0.0,
            blind: false,
            key,
        };
        let mut o = Out::default();
        o.take(Bandwidth::Hz500, Line { t: 1.0, text: ctrl.text(), rec: ctrl.clone() });
        assert!(o.heard.json().contains(&format!("#{h:06X}")));
        let beacon = Record::Kiss { cmd: 2, preview: String::new(), data: b"20OFM05PKKQ4QWH".to_vec() };
        o.take(Bandwidth::Hz500, Line { t: 2.0, text: String::new(), rec: beacon });
        let j = o.heard.json();
        assert!(j.contains("KQ4QWH") && !j.contains('#'), "{j}");
        o.take(Bandwidth::Hz500, Line { t: 30.0, text: ctrl.text(), rec: ctrl });
        let last = &o.lines.back().unwrap().line.text;
        assert!(last.contains("KQ4QWH") && !last.contains('#'), "{last}");
    }

    #[test]
    fn varac_beacons_name_their_station() {
        let b = |s: &str| varac_beacon(2, s.as_bytes());
        let want = |call: &str, grid: &str| Some(Beacon { call: call.into(), grid: grid.into() });
        assert_eq!(b("20CFM08TEK4DND      "), want("K4DND", "FM08TE"));
        assert_eq!(b("21KFM18IWKM4UDX     "), want("KM4UDX", "FM18IW"));
        assert_eq!(b("21OIN51WKCT2GXK     "), want("CT2GXK", "IN51WK"));
        assert_eq!(b("20OFM05PKKQ4QWH"), want("KQ4QWH", "FM05PK"));
        assert_eq!(b("21OEM78EGN9PMI      "), want("N9PMI", "EM78EG"));
        assert_eq!(b("3XFM08TEK4DND"), want("K4DND", "FM08TE"), "another length before the grid");
        assert_eq!(b("FM08TEK4DND-7  "), want("K4DND-7", "FM08TE"), "nothing before it, and an SSID");
        assert_eq!(varac_beacon(1, b"20CFM08TEK4DND"), None, "only generic KISS frames");
        assert_eq!(b("hello world, not a beacon"), None);
        assert_eq!(b("20CZZ08TEK4DND"), None, "not a grid square");
        let mut o = Out::default();
        let rec = Record::Kiss { cmd: 2, preview: String::new(), data: b"20CFM08TEK4DND      ".to_vec() };
        o.take(Bandwidth::Hz500, Line { t: 5.0, text: "  KISS cmd 02 20 B".into(), rec });
        assert!(o.lines[0].line.text.starts_with("VarAC beacon K4DND FM08TE"), "{}", o.lines[0].line.text);
        assert!(o.heard.json().contains(r#""name":"K4DND","kinds":["beacon"]"#), "{}", o.heard.json());
    }

    #[test]
    fn bandwidths_follow_the_modem() {
        assert_eq!(bandwidths(Bandwidth::Hz2300), [Bandwidth::Hz500, Bandwidth::Hz2300]);
        assert_eq!(bandwidths(Bandwidth::Hz2750), [Bandwidth::Hz500, Bandwidth::Hz2300, Bandwidth::Hz2750]);
    }

    #[test]
    fn feeding_never_blocks_and_counts_what_it_drops() {
        let opts = MonitorOpts { blind: false, ..MonitorOpts::default() };
        let mut m = LiveMonitor::start(&[Bandwidth::Hz500], &opts).unwrap();
        // Far more than the queue holds, as fast as possible: the excess is dropped, not waited for.
        let t = std::time::Instant::now();
        for _ in 0..(QUEUE + 50) * BATCH / BLOCK {
            m.feed(&[0.0; BLOCK]);
        }
        assert!(t.elapsed() < std::time::Duration::from_secs(5), "{:?}", t.elapsed());
        let d = m.drain();
        assert!(d.dropped_ms > 0 || d.lines.is_empty());
        assert_eq!(m.drain().dropped_ms, 0);
    }
}
