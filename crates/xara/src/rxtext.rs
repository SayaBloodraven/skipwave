//! A readable copy of what the modem receives, for the web page and the apps to show as it
//! arrives: the link's own data, and with the monitor on, other stations' traffic. The data
//! still goes to the host's clients unchanged; this only renders it: printable text as is,
//! binary as a summary, and Winlink's compressed blocks as such rather than as noise.
//! After the NR5P fork's `rxtext`.

use std::sync::{Arc, Mutex, PoisonError};

use crate::monitor::Line;
use crate::monitor::record::{Body, Record};
use xara_phy::hf::level::Bandwidth;

type Sink = Arc<dyn Fn(&str) + Send + Sync>;

static SINK: Mutex<Option<Sink>> = Mutex::new(None);

/// Also sends each rendered piece to `f`, for an app embedding the modem.
pub fn set_sink(f: impl Fn(&str) + Send + Sync + 'static) {
    *SINK.lock().unwrap_or_else(PoisonError::into_inner) = Some(Arc::new(f));
}

pub fn has_sink() -> bool {
    sink().is_some()
}

pub(crate) fn sink() -> Option<Sink> {
    SINK.lock().unwrap_or_else(PoisonError::into_inner).clone()
}

/// Share of a chunk that must be printable for it to be shown as text.
const TEXT_SHARE: f64 = 0.85;

/// Whether the start of a chunk is Winlink's B2F: an [SID] such as [WL2K-5.0-B2FWIHJM$], or
/// messages offered on FC lines. What follows it is compressed, so it is named, not shown.
fn winlink(d: &[u8]) -> bool {
    let head = String::from_utf8_lossy(&d[..d.len().min(256)]);
    head.contains("[WL2K") || head.contains("B2F") || head.lines().any(|l| l.starts_with("FC "))
}

/// Renders what this station receives, and what the monitor hears of other stations.
#[derive(Default)]
pub struct RxText {
    /// This station has a link: other stations' traffic is not shown meanwhile, and the
    /// monitor's copy of this link's own frames is not repeated.
    own: bool,
    winlink: bool,
    others_winlink: bool,
}

impl RxText {
    pub fn connected(&mut self, caller: &str, answerer: &str) -> String {
        (self.own, self.winlink) = (true, false);
        format!("— connected {caller} → {answerer} —\n")
    }

    pub fn disconnected(&mut self) -> String {
        (self.own, self.winlink) = (false, false);
        "— disconnected —\n".into()
    }

    pub fn data(&mut self, d: &[u8]) -> String {
        self.winlink |= winlink(d);
        render(d, self.winlink)
    }

    /// A broadcast frame this station decoded (a beacon, a CQ through KISS).
    pub fn kiss(&mut self, frame: &[u8]) -> String {
        format!("[KISS {} bytes] {}\n", frame.len(), printable(frame).trim_end())
    }

    /// Other stations' links, their data and their CQs, from one of the monitor's lines.
    /// Broadcast frames are left to [`RxText::kiss`], which the modem's own decoder feeds.
    pub fn heard(&mut self, bw: Bandwidth, l: &Line) -> Option<String> {
        match &l.rec {
            Record::Header { call, answerer, .. } if !self.own => {
                self.others_winlink = false;
                Some(format!("— heard {call} → {answerer} ({} Hz) —\n", bw.hz()))
            }
            Record::Payload { body: Body::Data { data, .. }, .. } if !self.own => {
                self.others_winlink |= winlink(data);
                Some(render(data, self.others_winlink)).filter(|s| !s.is_empty())
            }
            Record::LinkEnd { caller, answerer, why, .. } if !self.own => {
                Some(format!("— {caller} → {answerer} ended ({why}) —\n"))
            }
            Record::Cq { line, .. } => Some(format!("{line}\n")),
            _ => None,
        }
    }
}

/// Share of characters that read as text once decoded: invalid UTF-8 and control codes don't.
fn text_share(d: &[u8]) -> f64 {
    let text = String::from_utf8_lossy(d);
    let (mut total, mut ok) = (0usize, 0usize);
    for c in text.chars() {
        total += 1;
        if c != '\u{fffd}' && (!c.is_control() || matches!(c, '\r' | '\n' | '\t')) {
            ok += 1;
        }
    }
    ok as f64 / total.max(1) as f64
}

/// Renders one chunk of session data.
pub fn render(d: &[u8], winlink: bool) -> String {
    if d.is_empty() {
        return String::new();
    }
    if text_share(d) < TEXT_SHARE {
        return if winlink {
            format!("[Winlink: {} bytes of compressed message data]\n", d.len())
        } else {
            format!("[{} bytes of binary data]\n", d.len())
        };
    }
    let mut s = printable(d);
    if s.ends_with('\r') {
        s.pop();
        s.push('\n');
    }
    s
}

/// The text in `d`, with CR as a line break and anything unprintable as a middle dot.
fn printable(d: &[u8]) -> String {
    String::from_utf8_lossy(d)
        .replace("\r\n", "\n")
        .chars()
        .map(|c| match c {
            '\r' => '\n',
            '\n' | '\t' => c,
            c if c.is_control() || c == '\u{fffd}' => '·',
            c => c,
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn chat_text_reads_as_text() {
        assert_eq!(render(b"hello from N1ABC\r", false), "hello from N1ABC\n");
        assert_eq!(render(b"line 1\r\nline 2\r", false), "line 1\nline 2\n");
        assert_eq!(render("73 de Zoë\r".as_bytes(), false), "73 de Zoë\n");
        assert_eq!(render(b"ring the bell\x07 now", false), "ring the bell· now");
    }

    #[test]
    fn binary_is_summarized_and_winlink_named() {
        let blob: Vec<u8> = (0..200u8).map(|i| i.wrapping_mul(37)).collect();
        assert_eq!(render(&blob, false), "[200 bytes of binary data]\n");
        assert_eq!(render(&blob, true), "[Winlink: 200 bytes of compressed message data]\n");
    }

    #[test]
    fn a_winlink_exchange_is_recognized_from_its_sid() {
        let mut rx = RxText::default();
        assert_eq!(rx.connected("N1ABC", "W1AW-10"), "— connected N1ABC → W1AW-10 —\n");
        let sid = rx.data(b"[WL2K-5.0-B2FWIHJM$]\rFC EM 12345 100 80 0\rF> 3A\r");
        assert!(sid.starts_with("[WL2K-5.0-B2FWIHJM$]\nFC EM"), "{sid}");
        let blob = rx.data(&[0x02, 0xc3, 0x00, 0x91, 0xfe, 0x10, 0x00, 0x7f, 0x88]);
        assert_eq!(blob, "[Winlink: 9 bytes of compressed message data]\n");
        assert_eq!(rx.disconnected(), "— disconnected —\n");
        assert_eq!(rx.data(&[0x02, 0xc3, 0x00, 0x91, 0xfe, 0x10, 0x00, 0x7f, 0x88]), "[9 bytes of binary data]\n");
    }

    fn line(rec: Record) -> Line {
        Line { t: 0.0, text: String::new(), rec }
    }

    fn header() -> Record {
        Record::Header { call: "N1ABC".into(), answerer: "W1AW".into(), flags: 0, start: 0, marker_ok: true }
    }

    fn payload(data: &[u8]) -> Record {
        let body = Body::Data { len: data.len(), preview: String::new(), data: data.to_vec() };
        Record::Payload { sender: None, ctl: 0, reply: 0, hint: 0, compressed: false, last: None, full: true, body }
    }

    /// Other stations' links show while this station has none, and not during its own link,
    /// whose frames the monitor also hears.
    #[test]
    fn other_stations_traffic_shows_outside_this_stations_link() {
        let mut rx = RxText::default();
        let bw = Bandwidth::Hz500;
        assert_eq!(rx.heard(bw, &line(header())).as_deref(), Some("— heard N1ABC → W1AW (500 Hz) —\n"));
        assert_eq!(rx.heard(bw, &line(payload(b"hi there\r"))).as_deref(), Some("hi there\n"));
        let end = Record::LinkEnd {
            caller: "N1ABC".into(),
            answerer: "W1AW".into(),
            why: "disconnect".into(),
            secs: 30.0,
            bytes: [0; 3],
        };
        assert_eq!(rx.heard(bw, &line(end)).as_deref(), Some("— N1ABC → W1AW ended (disconnect) —\n"));
        rx.connected("N0CALL", "W1AW");
        assert_eq!(rx.heard(bw, &line(header())), None);
        assert_eq!(rx.heard(bw, &line(payload(b"our own link\r"))), None);
    }
}
