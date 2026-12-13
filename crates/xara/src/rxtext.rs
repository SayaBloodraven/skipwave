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
    /// The last text shown did not end its line: a link's text comes in pieces as it
    /// arrives, and a marker, beacon or CQ after it starts a line of its own.
    open: bool,
}

impl RxText {
    pub fn connected(&mut self, caller: &str, answerer: &str) -> String {
        (self.own, self.winlink) = (true, false);
        self.line(format!("— connected {caller} → {answerer} —"))
    }

    pub fn disconnected(&mut self) -> String {
        (self.own, self.winlink) = (false, false);
        self.line("— disconnected —".into())
    }

    pub fn data(&mut self, d: &[u8]) -> String {
        self.winlink |= winlink(d);
        let s = render(d, self.winlink);
        self.text(s)
    }

    /// A broadcast frame this station decoded: a VarAC beacon as its call and grid square,
    /// an AX.25 frame (VarAC's broadcast messages) as sender, addressee and text.
    pub fn kiss(&mut self, cmd: u8, frame: &[u8]) -> String {
        self.line(describe_kiss(cmd, frame))
    }

    /// Other stations' links, their data and their CQs, from one of the monitor's lines.
    /// Broadcast frames are left to [`RxText::kiss`], which the modem's own decoder feeds.
    pub fn heard(&mut self, bw: Bandwidth, l: &Line) -> Option<String> {
        match &l.rec {
            Record::Header { call, answerer, .. } if !self.own => {
                self.others_winlink = false;
                Some(self.line(format!("— heard {call} → {answerer} ({} Hz) —", bw.hz())))
            }
            Record::Payload { body: Body::Data { data, .. }, .. } if !self.own => {
                self.others_winlink |= winlink(data);
                let s = render(data, self.others_winlink);
                Some(self.text(s)).filter(|s| !s.is_empty())
            }
            // A connect call heard and nothing after it: no link to mark the end of.
            Record::LinkEnd { caller, bytes, .. } if caller == "?" && bytes.iter().all(|&b| b == 0) => None,
            Record::LinkEnd { caller, answerer, why, .. } if !self.own => {
                Some(self.line(format!("— {caller} → {answerer} ended ({why}) —")))
            }
            Record::Cq { line, .. } => Some(self.line(line.clone())),
            _ => None,
        }
    }

    /// A line of its own, after a line break if the text before it was still open.
    fn line(&mut self, s: String) -> String {
        let s = if self.open { format!("\n{s}\n") } else { format!("{s}\n") };
        self.open = false;
        s
    }

    /// Text as it arrives, which may end in the middle of a line.
    fn text(&mut self, s: String) -> String {
        if !s.is_empty() {
            self.open = !s.ends_with('\n');
        }
        s
    }
}

/// An AX.25 UI frame without its flags and checksum, as KISS carries it: the addressee,
/// the sender and any digipeaters, 7 bytes each with the characters shifted left one bit,
/// then control 0x03, the protocol id, and the information field. VarAC's broadcast
/// messages give each call 7 characters instead of 6, so 8 bytes an address.
fn ax25_ui(d: &[u8]) -> Option<(String, String, &[u8])> {
    ax25_ui_with(d, 7).or_else(|| ax25_ui_with(d, 8))
}

fn ax25_ui_with(d: &[u8], len: usize) -> Option<(String, String, &[u8])> {
    let call = |a: &[u8]| -> Option<String> {
        let mut c = String::new();
        for &b in &a[..len - 1] {
            let ch = (b >> 1) as char;
            match ch {
                'A'..='Z' | '0'..='9' => c.push(ch),
                ' ' => {}
                _ => return None,
            }
        }
        let ssid = (a[len - 1] >> 1) & 0x0f;
        (!c.is_empty()).then(|| if ssid == 0 { c } else { format!("{c}-{ssid}") })
    };
    let mut n = 0;
    loop {
        let a = d.get(n * len..(n + 1) * len)?;
        call(a)?;
        n += 1;
        if a[len - 1] & 1 == 1 {
            break;
        }
        if n == 10 {
            return None;
        }
    }
    let end = n * len;
    if n < 2 || d.get(end) != Some(&0x03) || d.len() < end + 2 {
        return None;
    }
    Some((call(&d[len..2 * len])?, call(&d[..len])?, &d[end + 2..]))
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

/// A broadcast frame in words: a VarAC beacon as its call and grid square, an AX.25 frame
/// (VarAC's broadcast messages) as sender, addressee and text, anything else as its text.
pub fn describe_kiss(cmd: u8, frame: &[u8]) -> String {
    if let Some(b) = crate::monitor::live::varac_beacon(cmd, frame) {
        format!("VarAC beacon {} {}", b.call, b.grid)
    } else if let Some((from, to, info)) = ax25_ui(frame) {
        format!("{from} → {to}: {}", render(info, false).trim_end())
    } else {
        format!("[KISS {} bytes] {}", frame.len(), printable(frame).trim_end())
    }
}

/// A broadcast the host asked to send, for the log: what [`describe_kiss`] makes of it,
/// on one line and cut to `max` characters.
pub fn kiss_preview(cmd: u8, frame: &[u8], max: usize) -> String {
    let s = describe_kiss(cmd, frame).replace('\n', " ⏎ ");
    match s.char_indices().nth(max) {
        Some((i, _)) => format!("{}…", &s[..i]),
        None => s,
    }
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

    /// What a broadcast the host asked for looks like in the log: one line, cut short.
    #[test]
    fn a_host_broadcast_is_previewed_on_one_line() {
        let a = |c: &str, x: u8| {
            c.bytes().chain(std::iter::repeat(b' ')).take(6).map(|b| b << 1).chain([x]).collect::<Vec<_>>()
        };
        let mut ui = [a("CQ", 0x60), a("N1AMD", 0x61)].concat();
        ui.extend(b"\x03\xf0hello\rsecond line");
        assert_eq!(kiss_preview(0, &ui, 80), "N1AMD → CQ: hello ⏎ second line");
        let long = kiss_preview(0, &[b"x".repeat(200).as_slice()].concat(), 10);
        assert!(long.ends_with('…') && long.chars().count() == 11, "{long}");
    }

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

    /// A connect call heard with nothing after it leaves no "ended" line.
    #[test]
    fn an_empty_unnamed_link_is_not_marked() {
        let mut rx = RxText::default();
        let end = |caller: &str, bytes| Record::LinkEnd {
            caller: caller.into(),
            answerer: "#57703D".into(),
            why: "new connect".into(),
            secs: 2.8,
            bytes,
        };
        assert_eq!(rx.heard(Bandwidth::Hz500, &line(end("?", [0; 3]))), None);
        assert!(rx.heard(Bandwidth::Hz500, &line(end("?", [0, 9, 0]))).is_some());
        assert!(rx.heard(Bandwidth::Hz500, &line(end("K1YEM", [0; 3]))).is_some());
    }

    /// A link's text arrives in pieces; what comes next starts its own line.
    #[test]
    fn markers_and_beacons_start_their_own_line() {
        let mut rx = RxText::default();
        assert_eq!(rx.connected("N4WXI", "N1AMD"), "— connected N4WXI → N1AMD —\n");
        assert_eq!(rx.data(b"7 <Q:300>"), "7 <Q:300>");
        assert_eq!(rx.data(b"4 <TL>"), "4 <TL>");
        assert_eq!(rx.kiss(2, b"20OEM26EJWX5OKE     "), "\nVarAC beacon WX5OKE EM26EJ\n");
        assert_eq!(rx.data(b"done\r"), "done\n");
        assert_eq!(rx.disconnected(), "— disconnected —\n");
    }

    /// VarAC's broadcast messages are AX.25 UI frames: shown as sender → addressee: text.
    #[test]
    fn ax25_broadcasts_show_their_calls() {
        let mut rx = RxText::default();
        let f = b"\x82\x98\x98@@@@`\xaeh\x90\xa8\xa0@@a\x03\xf0Happy after Thanksgiving! ";
        assert_eq!(rx.kiss(1, f), "W4HTP → ALL: Happy after Thanksgiving!\n");
        let f = b"\x96\x98n\xa2\xa4@@`\xac\x9eb\x86\x84\x98@a\x03\xf0<SMP>";
        assert_eq!(rx.kiss(1, f), "VO1CBL → KL7QR: <SMP>\n");
        // Standard AX.25, 7 bytes an address: N0CALL-1 → APRS
        let f = b"\x82\xa0\xa4\xa6@@`\x9c`\x86\x82\x98\x98c\x03\xf0hello";
        assert_eq!(rx.kiss(1, f), "N0CALL-1 → APRS: hello\n");
        assert_eq!(rx.kiss(1, b"not ax.25 at all"), "[KISS 16 bytes] not ax.25 at all\n");
    }
}
