//! The modem's live status for the window: the same `status` messages the web UI gets on
//! its websocket (`/ws`), read here by a small client so the app shows the state, speed
//! level, bitrate, S/N and levels itself, without a web view.

use std::collections::VecDeque;
use std::io::{BufRead, BufReader, Read, Write};
use std::net::{SocketAddr, TcpStream};
use std::sync::atomic::{AtomicU16, Ordering};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, Instant};

/// One `{"t":"status",…}` message, the parts the window shows.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Status {
    pub state: String,
    pub peer: String,
    pub bw: String,
    pub level: Option<u64>,
    pub bps: Option<u64>,
    pub tx: bool,
    pub modulation: String,
    pub sn: Option<f64>,
    pub afc: Option<f64>,
    pub attempts: u64,
    pub buffer: u64,
    pub ptt: bool,
    pub busy: bool,
    pub rx_rms: f64,
    pub tx_rms: f64,
    pub clip: bool,
    /// A tune carrier is on, for `tune_left` more seconds
    pub tuning: bool,
    pub tune_left: f64,
    /// The TX drive the modem uses now (dB)
    pub drive: Option<f64>,
}

impl Status {
    /// A status message's JSON; None for any other message.
    pub fn parse(text: &str) -> Option<Self> {
        let v: serde_json::Value = serde_json::from_str(text).ok()?;
        if v.get("t")?.as_str()? != "status" {
            return None;
        }
        let s = |k: &str| v.get(k).and_then(|x| x.as_str()).unwrap_or_default().to_string();
        let n = |k: &str| v.get(k).and_then(serde_json::Value::as_f64);
        let b = |k: &str| v.get(k).and_then(serde_json::Value::as_bool).unwrap_or(false);
        let rate = v.get("bitrate");
        let meter = |k: &str, f: &str| v.get(k).and_then(|m| m.get(f)).and_then(serde_json::Value::as_f64);
        Some(Self {
            state: s("state"),
            peer: s("peer"),
            bw: s("bw"),
            // The level the bitrate belongs to, also outside a link, where the session's own
            // level stays at 1 whatever broadcasts come in at.
            level: rate.and_then(|r| r.get("level")).and_then(serde_json::Value::as_u64),
            bps: rate.and_then(|r| r.get("bps")).and_then(serde_json::Value::as_u64),
            tx: rate.and_then(|r| r.get("tx")).and_then(serde_json::Value::as_bool).unwrap_or(false),
            modulation: v.get("modulation").and_then(|m| m.as_str()).unwrap_or_default().to_string(),
            sn: n("sn"),
            afc: n("afc"),
            attempts: v.get("attempts").and_then(serde_json::Value::as_u64).unwrap_or(0),
            buffer: v.get("buffer").and_then(serde_json::Value::as_u64).unwrap_or(0),
            ptt: b("ptt"),
            busy: b("busy"),
            rx_rms: meter("rx", "rms").unwrap_or(-120.0),
            tx_rms: meter("tx", "rms").unwrap_or(-120.0),
            clip: meter("rx", "clip").is_some_and(|c| c > 0.0),
            tuning: b("tuning"),
            tune_left: n("tune_left").unwrap_or(0.0),
            drive: n("drive"),
        })
    }
}

/// The latest status and when it came; None while the web UI isn't reachable.
pub type Latest = Arc<Mutex<Option<(Instant, Status)>>>;

/// What the web UI draws beyond the status: the waterfall, the S/N history, the last
/// constellation and the built-in monitor's stations and frames.
pub type Feed = Arc<Mutex<Live>>;

/// Rows the waterfall keeps (the web UI's canvas height).
pub const WF_ROWS: usize = 200;
/// The S/N history's window, as the web UI's (s).
pub const SN_WINDOW: f64 = 300.0;
const MONITOR_KEEP: usize = 1000;
/// Monitor records shown at "Links, CQs, beacons"; the rest only at "Every frame".
const MONITOR_EVENTS: [&str; 6] = ["header", "link_end", "cq", "payload", "kiss", "unproto"];

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Constellation {
    pub ok: bool,
    /// "bands" (FSK), "pair" (BPSK) or "grid"
    pub shape: String,
    pub from: String,
    pub sn: Option<f64>,
    /// The symbols, x and y in hundredths
    pub points: Vec<(f32, f32)>,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Heard {
    pub name: String,
    pub kinds: Vec<String>,
    pub bw: String,
    pub last: f64,
    pub count: u64,
}

#[derive(Clone, Debug, PartialEq)]
pub struct MonitorLine {
    pub ts: f64,
    pub bw: u64,
    pub text: String,
    /// A link, CQ or beacon (shown at the lower detail)
    pub event: bool,
}

/// The edges of the band received in (Hz), and how far off them the station being received is.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Mark {
    pub band: Option<(f64, f64)>,
    pub offset: Option<f64>,
}

#[derive(Default)]
pub struct Live {
    /// The modem's clock (s) at the last status
    pub now: f64,
    /// Add to the modem's clock for Unix time. Held steady between statuses, so a time on
    /// screen does not flicker between two seconds as the repaints go by.
    pub utc_offset: Option<f64>,
    /// The audio span the waterfall shows (Hz) and the passband in it
    pub span: f64,
    pub passband: Option<(f64, f64)>,
    /// How far off frequency the station being received is (Hz); None while none is
    pub offset: Option<f64>,
    /// Coloured rows, newest first, and a count that moves with every row
    pub rows: VecDeque<Vec<[u8; 3]>>,
    /// Where the band was as each row came
    pub marks: VecDeque<Mark>,
    pub rows_seen: u64,
    pub sn: VecDeque<(f64, f64)>,
    pub constellation: Option<Constellation>,
    /// None without the built-in monitor
    pub heard: Option<Vec<Heard>>,
    pub monitor: VecDeque<MonitorLine>,
    row_type: Option<u8>,
    step: f64,
    ptt: bool,
}

fn unix_now() -> f64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0.0, |d| d.as_secs_f64())
}

impl Live {
    /// A status stamped `ts` by the modem arrived at Unix time `unix`. It cannot have arrived
    /// before it was sent, so the smallest offset seen is the best; a much larger one means
    /// the clock was set or the modem restarted.
    fn anchor(&mut self, unix: f64, ts: f64) {
        let est = unix - ts;
        if self.utc_offset.is_none_or(|o| est < o || est > o + 5.0) {
            self.utc_offset = Some(est);
        }
    }

    /// One text message from the web UI.
    fn message(&mut self, v: &serde_json::Value) {
        let n = |k: &str| v.get(k).and_then(serde_json::Value::as_f64);
        let s = |k: &str| v.get(k).and_then(|x| x.as_str()).unwrap_or_default().to_string();
        match v.get("t").and_then(|t| t.as_str()).unwrap_or_default() {
            "hello" => {
                let span = n("span").unwrap_or(0.0);
                *self = Self { span, ..Self::default() };
            }
            "waterfall" => {
                self.row_type = v.get("row").and_then(serde_json::Value::as_u64).map(|r| r as u8);
                self.span = n("span").unwrap_or(self.span);
                self.step = n("step").unwrap_or(0.5);
                self.rows.clear();
                self.marks.clear();
            }
            "status" => {
                self.now = n("ts").unwrap_or(self.now);
                self.anchor(unix_now(), self.now);
                self.ptt = v.get("ptt").and_then(serde_json::Value::as_bool).unwrap_or(false);
                let pb = v.get("passband").and_then(|p| p.as_array());
                self.passband = pb.and_then(|p| Some((p.first()?.as_f64()?, p.get(1)?.as_f64()?)));
                let following = v.get("following").and_then(serde_json::Value::as_bool).unwrap_or(false);
                self.offset = n("afc").filter(|_| following);
                self.heard = v.get("heard").and_then(|h| h.as_array()).map(|list| {
                    list.iter()
                        .map(|h| Heard {
                            name: h.get("name").and_then(|x| x.as_str()).unwrap_or_default().into(),
                            kinds: h
                                .get("kinds")
                                .and_then(|k| k.as_array())
                                .map(|k| k.iter().filter_map(|x| x.as_str().map(String::from)).collect())
                                .unwrap_or_default(),
                            bw: h.get("bw").and_then(|x| x.as_str()).unwrap_or_default().into(),
                            last: h.get("last").and_then(serde_json::Value::as_f64).unwrap_or(0.0),
                            count: h.get("count").and_then(serde_json::Value::as_u64).unwrap_or(0),
                        })
                        .collect()
                });
                let now = self.now;
                while self.sn.front().is_some_and(|(t, _)| *t < now - SN_WINDOW) {
                    self.sn.pop_front();
                }
            }
            "host" if s("kind") == "sn" => {
                if let (Some(ts), Some(sn)) = (n("ts"), n("sn")) {
                    self.sn.push_back((ts, sn));
                    while self.sn.front().is_some_and(|(t, _)| *t < ts - SN_WINDOW) {
                        self.sn.pop_front();
                    }
                }
            }
            "constellation" => {
                let p: Vec<f32> = v
                    .get("p")
                    .and_then(|p| p.as_array())
                    .map(|p| p.iter().filter_map(|x| x.as_f64()).map(|x| x as f32).collect())
                    .unwrap_or_default();
                self.constellation = Some(Constellation {
                    ok: v.get("ok").and_then(serde_json::Value::as_bool).unwrap_or(false),
                    shape: s("shape"),
                    from: s("from"),
                    sn: n("sn"),
                    points: p.chunks_exact(2).map(|c| (c[0], c[1])).collect(),
                });
            }
            "monitor" => {
                let kind = v.get("rec").and_then(|r| r.get("t")).and_then(|t| t.as_str()).unwrap_or_default();
                self.monitor.push_back(MonitorLine {
                    ts: n("ts").unwrap_or(self.now),
                    bw: v.get("bw").and_then(serde_json::Value::as_u64).unwrap_or(0),
                    text: s("text"),
                    event: MONITOR_EVENTS.contains(&kind),
                });
                if self.monitor.len() > MONITOR_KEEP {
                    self.monitor.pop_front();
                }
            }
            _ => {}
        }
    }

    /// One binary message: a waterfall row of levels (`step` dB each), coloured as the web
    /// UI colours it: from 6 dB under the noise level the modem sends with the row, over 50 dB.
    /// Where the band is now.
    pub fn mark(&self) -> Mark {
        Mark { band: self.passband, offset: self.offset }
    }

    fn row(&mut self, b: &[u8]) {
        if b.len() < 4 || Some(b[0]) != self.row_type {
            return;
        }
        let n = usize::from(u16::from_le_bytes([b[2], b[3]])).min(b.len() - 4);
        let v = &b[4..4 + n];
        if n == 0 {
            return;
        }
        let noise = f64::from(b[1]);
        let step = if self.step > 0.0 { self.step } else { 0.5 };
        let (lo, range) = (noise - 6.0 / step, 50.0 / step);
        let mut row: Vec<[u8; 3]> =
            v.iter().map(|&x| colour(((f64::from(x) - lo) / range * 255.0).round().clamp(0.0, 255.0) as u8)).collect();
        if self.ptt {
            for px in row.iter_mut().take(4) {
                *px = [255, 40, 40];
            }
        }
        self.rows.push_front(row);
        self.rows.truncate(WF_ROWS);
        self.marks.push_front(self.mark());
        self.marks.truncate(WF_ROWS);
        self.rows_seen += 1;
    }
}

/// The web UI's waterfall palette: black, blue, cyan, yellow, orange, white.
fn colour(i: u8) -> [u8; 3] {
    const STOPS: [(f32, [f32; 3]); 7] = [
        (0.0, [0.0, 0.0, 0.0]),
        (0.22, [0.0, 0.0, 120.0]),
        (0.45, [0.0, 120.0, 220.0]),
        (0.62, [0.0, 220.0, 200.0]),
        (0.75, [240.0, 230.0, 0.0]),
        (0.88, [255.0, 70.0, 0.0]),
        (1.0, [255.0, 255.0, 255.0]),
    ];
    let x = f32::from(i) / 255.0;
    let k = STOPS.iter().position(|(s, _)| *s >= x).unwrap_or(STOPS.len() - 1).max(1);
    let ((x0, a), (x1, b)) = (STOPS[k - 1], STOPS[k]);
    let f = (x - x0) / (x1 - x0);
    [0, 1, 2].map(|c| (a[c] + (b[c] - a[c]) * f) as u8)
}

/// The web UI port the reader connects to (changed by the settings).
pub static PORT: AtomicU16 = AtomicU16::new(8080);

/// Keep reading the web UI's status, reconnecting while the modem starts and stops.
pub fn spawn(latest: Latest, feed: Feed, repaint: impl Fn() + Send + 'static) {
    std::thread::Builder::new()
        .name("status".into())
        .spawn(move || {
            loop {
                let _ = follow(&latest, &feed, &repaint);
                *latest.lock().unwrap_or_else(PoisonError::into_inner) = None;
                repaint();
                std::thread::sleep(Duration::from_secs(1));
            }
        })
        .ok();
}

/// One websocket session: the upgrade, then frames until it closes.
fn follow(latest: &Latest, feed: &Feed, repaint: &impl Fn()) -> std::io::Result<()> {
    let port = PORT.load(Ordering::Relaxed);
    let addr = SocketAddr::from(([127, 0, 0, 1], port));
    let mut s = TcpStream::connect_timeout(&addr, Duration::from_millis(500))?;
    s.set_read_timeout(Some(Duration::from_secs(10)))?;
    write!(
        s,
        "GET /ws HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nUpgrade: websocket\r\nConnection: Upgrade\r\n\
         Sec-WebSocket-Key: eGFyYS1saW51eC1hcHA9PQ==\r\nSec-WebSocket-Version: 13\r\n\r\n"
    )?;
    let mut r = BufReader::new(s.try_clone()?);
    let mut line = String::new();
    r.read_line(&mut line)?;
    if !line.contains(" 101 ") {
        return Err(std::io::Error::other(format!("no websocket: {}", line.trim())));
    }
    loop {
        line.clear();
        if r.read_line(&mut line)? == 0 || line == "\r\n" {
            break;
        }
    }
    // The waterfall rows come only when asked for (a client's frame is masked: a zero mask).
    let ask = b"WATERFALL ON";
    let mut f = vec![0x81, 0x80 | ask.len() as u8, 0, 0, 0, 0];
    f.extend_from_slice(ask);
    s.write_all(&f)?;
    let mut message = Vec::new();
    loop {
        let (fin, op, payload) = frame(&mut r)?;
        match op {
            // text (and its continuations)
            0 | 1 => {
                message.extend_from_slice(&payload);
                if fin {
                    let text = std::str::from_utf8(&message).unwrap_or_default();
                    if let Ok(v) = serde_json::from_str::<serde_json::Value>(text) {
                        feed.lock().unwrap_or_else(PoisonError::into_inner).message(&v);
                    }
                    if let Some(st) = Status::parse(text) {
                        *latest.lock().unwrap_or_else(PoisonError::into_inner) = Some((Instant::now(), st));
                        repaint();
                    }
                    message.clear();
                }
            }
            8 => return Ok(()),
            // ping: a client's frames are masked (a zero mask leaves the bytes as they are)
            9 => {
                let mut pong = vec![0x8A, 0x80 | payload.len().min(125) as u8, 0, 0, 0, 0];
                pong.extend_from_slice(&payload[..payload.len().min(125)]);
                s.write_all(&pong)?;
            }
            // binary: the waterfall rows
            2 => {
                feed.lock().unwrap_or_else(PoisonError::into_inner).row(&payload);
                repaint();
            }
            _ => {}
        }
    }
}

/// One frame from the server (unmasked): FIN, opcode, payload.
fn frame(r: &mut impl Read) -> std::io::Result<(bool, u8, Vec<u8>)> {
    let mut h = [0u8; 2];
    r.read_exact(&mut h)?;
    let (fin, op, masked) = (h[0] & 0x80 != 0, h[0] & 0x0F, h[1] & 0x80 != 0);
    let len = match h[1] & 0x7F {
        126 => {
            let mut b = [0u8; 2];
            r.read_exact(&mut b)?;
            u16::from_be_bytes(b) as u64
        }
        127 => {
            let mut b = [0u8; 8];
            r.read_exact(&mut b)?;
            u64::from_be_bytes(b)
        }
        n => n as u64,
    };
    if len > 16 << 20 {
        return Err(std::io::Error::other("websocket frame too long"));
    }
    let mut mask = [0u8; 4];
    if masked {
        r.read_exact(&mut mask)?;
    }
    let mut payload = vec![0u8; len as usize];
    r.read_exact(&mut payload)?;
    if masked {
        for (i, b) in payload.iter_mut().enumerate() {
            *b ^= mask[i % 4];
        }
    }
    Ok((fin, op, payload))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_the_web_uis_status() {
        // (the message xara-ui's own test checks)
        let m = r#"{"t":"status","ts":1.5,"rx":{"rms":-6.02,"peak":-6.02,"clip":0},"tx":{"rms":-120,"peak":-120,"clip":0},"ptt":true,"busy":false,"tuning":false,"tune_left":0,"drive":0,"state":"Receiving","level":7,"peer":"N1CALL","bw":"2300","passband":[350,2650],"attempts":0,"retries":0,"afc":null,"sn":11.25,"bitrate":{"level":7,"bps":2412,"tx":false},"buffer":0,"calls":["N0CALL"],"dropped":0,"modulation":"OFDM 49 carriers · QPSK","heard":null}"#;
        let s = Status::parse(m).unwrap();
        assert_eq!((s.state.as_str(), s.peer.as_str(), s.bw.as_str()), ("Receiving", "N1CALL", "2300"));
        assert_eq!((s.level, s.bps, s.sn, s.afc), (Some(7), Some(2412), Some(11.25), None));
        // A broadcast heard between links: its level, not the idle session's.
        let idle = m
            .replace(r#""level":7,"peer""#, r#""level":1,"peer""#)
            .replace(r#""level":7,"bps":2412"#, r#""level":2,"bps":41"#);
        let s = Status::parse(&idle).unwrap();
        assert_eq!((s.level, s.bps), (Some(2), Some(41)));
        assert_eq!(s.modulation, "OFDM 49 carriers · QPSK");
        assert!(s.ptt && !s.busy && !s.clip && !s.tuning);
        assert_eq!(s.drive, Some(0.0));
        assert!(Status::parse(r#"{"t":"notice","ts":0,"kind":"timed_out"}"#).is_none());
    }

    #[test]
    fn the_utc_offset_holds_steady() {
        let mut l = Live::default();
        l.anchor(1000.30, 10.0);
        l.anchor(1001.45, 11.0); // a late status: kept as it was
        assert_eq!(l.utc_offset, Some(990.30));
        l.anchor(1002.10, 12.0); // an earlier arrival: a better estimate
        assert_eq!(l.utc_offset, Some(990.10));
        l.anchor(2000.0, 0.5); // the modem restarted
        assert_eq!(l.utc_offset, Some(1999.5));
    }

    #[test]
    fn keeps_what_the_web_ui_draws() {
        let mut l = Live::default();
        let msg = |l: &mut Live, m: &str| l.message(&serde_json::from_str(m).unwrap());
        msg(&mut l, r#"{"t":"hello","span":3000}"#);
        msg(&mut l, r#"{"t":"waterfall","row":1,"span":3000,"bins":4,"floor":-120,"step":0.5,"rate":10}"#);
        l.row(&[1, 10, 4, 0, 10, 10, 10, 200]);
        assert_eq!((l.rows.len(), l.rows[0].len(), l.rows_seen, l.marks.len()), (1, 4, 1, 1));
        assert_eq!(l.rows[0][3], [255, 255, 255]);
        l.row(&[2, 0, 1, 0, 9]);
        assert_eq!(l.rows.len(), 1, "another row type is not the waterfall");
        msg(&mut l, r#"{"t":"host","ts":5,"kind":"sn","sn":7.5}"#);
        msg(
            &mut l,
            r#"{"t":"constellation","ts":0,"ok":true,"shape":"grid","from":"500 · N0CALL","sn":-9.6,"p":[100,-50,0,999]}"#,
        );
        msg(&mut l, r#"{"t":"monitor","ts":1,"bw":500,"text":"CQ N1CALL","rec":{"t":"cq"}}"#);
        msg(
            &mut l,
            r##"{"t":"status","ts":6,"ptt":false,"passband":[350,2650],"heard":[{"name":"N2CALL-9","kinds":["cq"],"first":2,"last":2,"count":1,"bw":"500"}]}"##,
        );
        assert_eq!(l.sn, [(5.0, 7.5)]);
        let c = l.constellation.as_ref().unwrap();
        assert_eq!((c.shape.as_str(), c.points.as_slice()), ("grid", &[(100.0, -50.0), (0.0, 999.0)][..]));
        assert!(l.monitor[0].event && l.monitor[0].text == "CQ N1CALL");
        assert_eq!((l.passband, l.offset), (Some((350.0, 2650.0)), None));
        for (afc, following, want) in [("9.7", true, Some(9.7)), ("9.7", false, None), ("null", true, None)] {
            msg(&mut l, &format!(r#"{{"t":"status","ts":6,"afc":{afc},"following":{following},"heard":[]}}"#));
            assert_eq!(l.offset, want, "afc {afc}, following {following}");
        }
        msg(
            &mut l,
            r##"{"t":"status","ts":6,"heard":[{"name":"N2CALL-9","kinds":["cq"],"first":2,"last":2,"count":1,"bw":"500"}]}"##,
        );
        assert_eq!(l.heard.as_ref().unwrap()[0].name, "N2CALL-9");
        msg(&mut l, r#"{"t":"status","ts":7,"heard":null}"#);
        assert!(l.heard.is_none());
        assert_eq!((colour(0), colour(255)), ([0, 0, 0], [255, 255, 255]));
    }

    #[test]
    fn frames() {
        // short text, then a 16-bit length
        let mut b = vec![0x81, 3];
        b.extend_from_slice(b"abc");
        let long = vec![b'x'; 300];
        b.extend_from_slice(&[0x81, 126, 1, 44]);
        b.extend_from_slice(&long);
        let mut r = &b[..];
        assert_eq!(frame(&mut r).unwrap(), (true, 1, b"abc".to_vec()));
        assert_eq!(frame(&mut r).unwrap(), (true, 1, long));
    }
}
