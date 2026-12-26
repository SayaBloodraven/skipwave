mod common;

use common::air::{self, BLOCK};
use common::{captures_dir, hex};
use xara::station::hf::Station;
use xara::station::{Modem, Options, Report};
use xara_arq::hf::session::Config;
use xara_arq::host::HostEvent;
use xara_arq::kiss::Command;
use xara_phy::hf::level::Bandwidth;

type Air = air::Air<Station, 2>;

fn pair(bw: [Bandwidth; 2], noise: f64) -> Air {
    let cfg = |bw, call: &str, seed| Config { seed, ..Config::new(bw, call) };
    Air::pair(
        [
            Station::new(cfg(bw[0], "N0CALL", 3), Options::default()),
            Station::new(cfg(bw[1], "N1CALL", 5), Options::default()),
        ],
        [2400; 2],
        noise,
        |r| matches!(r, Report::Trace(_)),
    )
}

impl Air {
    fn kiss_out(&self, i: usize) -> Vec<(Command, Vec<u8>)> {
        self.events[i]
            .iter()
            .filter_map(|(_, r)| match r {
                Report::Kiss(c, d) => Some((*c, d.clone())),
                _ => None,
            })
            .collect()
    }

    fn lines(&self, i: usize) -> Vec<String> {
        self.events[i]
            .iter()
            .filter_map(|(_, r)| match r {
                Report::Line(l) => Some(l.clone()),
                Report::Host(HostEvent::Sn(_)) => Some("SN".into()),
                Report::Host(HostEvent::Pending) => Some("PENDING".into()),
                Report::Host(HostEvent::CancelPending) => Some("CANCELPENDING".into()),
                Report::Ptt(on) => Some(if *on { "PTT ON" } else { "PTT OFF" }.into()),
                Report::Bitrate { level, tx, .. } => Some(format!("BITRATE {level} {}", if *tx { "TX" } else { "RX" })),
                _ => None,
            })
            .collect()
    }
}

#[test]
fn kiss_frames_between_stations() {
    let mut air = pair([Bandwidth::Hz2300, Bandwidth::Hz2300], 0.002);
    air.st[1].set_kiss_rx(true);
    let text: Vec<u8> = (b"VARA KISS broadcast test 0123456789 ".repeat(3))[..100].to_vec();
    let ax25 = hex("82a0a4a64040e09c60868298986103f0403039323334357a343930332e35304e2f30373230312e3735573e78");
    let ax25_rx = hex("82a0a4a64040609c60868298986103f0403039323334357a343930332e35304e2f30373230312e3735573e78");
    let sent = [(Command::Generic, b"Hello".to_vec()), (Command::Generic, text.clone()), (Command::Ax25, ax25)];
    for (cmd, data) in sent.iter().cloned() {
        assert!(air.st[0].kiss(cmd, data));
    }
    let ok = air.run_until(60.0, |a| a.kiss_out(1).len() == 3);
    assert!(ok, "B got {:?}\nA {:?}\nB {:?}", air.kiss_out(1), air.lines(0), air.lines(1));
    assert_eq!(
        air.kiss_out(1),
        vec![(Command::Generic, b"Hello".to_vec()), (Command::Generic, text), (Command::Ax25, ax25_rx)]
    );
    let a = air.lines(0);
    let first: Vec<&str> = a.iter().take(5).map(String::as_str).collect();
    assert_eq!(first, ["PENDING", "PTT ON", "BITRATE 1 TX", "PTT OFF", "CANCELPENDING"]);
    assert_eq!(a.iter().filter(|l| *l == "BITRATE 4 TX").count(), 3, "{a:?}");
    assert_eq!(a.iter().filter(|l| *l == "PTT ON").count(), 3, "{a:?}");
    let b = air.lines(1);
    assert_eq!(b.iter().filter(|l| *l == "SN").count(), 1 + 3 + 2, "{b:?}");
    assert_eq!(air.st[0].bandwidth(), Bandwidth::Hz2300);

    air.st[0].connect("N0CALL", "N1CALL", &[]);
    let c = HostEvent::Connected {
        caller: "N0CALL".into(),
        answerer: "N1CALL".into(),
        vias: Vec::new(),
        bw: Bandwidth::Hz2300.into(),
    };
    let linked = air.run_until(40.0, |a| (0..2).all(|i| a.time_of(i, &Report::Host(c.clone())).is_some()));
    assert!(linked, "no link after KISS:\nA {:?}\nB {:?}", air.lines(0), air.lines(1));
}

#[test]
fn kiss_needs_a_client_and_cq_needs_chat() {
    let mut air = pair([Bandwidth::Hz500, Bandwidth::Hz2300], 0.002);
    let done = |a: &Air, n: usize| a.lines(0).iter().filter(|l| *l == "CANCELPENDING").count() == n;
    assert!(air.st[0].kiss(Command::Generic, b"nobody listens".to_vec()));
    assert!(air.run_until(25.0, |a| a.st[0].ptt()));
    assert!(!air.st[0].cq_frame("N0CALL", Some("2300")));
    assert!(air.run_until(25.0, |a| done(a, 1)));
    assert!(air.st[0].cq_frame("N0CALL", Some("2300")));
    assert!(!air.st[0].cq_frame("N0CALL", Some("2300")));
    assert!(air.run_until(25.0, |a| done(a, 2)));
    air.run_until(3.0, |_| false);
    assert!(air.kiss_out(1).is_empty());
    assert!(air.lines(1).is_empty(), "{:?}", air.lines(1));
}

#[test]
fn cq_frames_between_stations() {
    let mut air = pair([Bandwidth::Hz2300, Bandwidth::Hz500], 0.002);
    let mut cfg = air.st[1].config().clone();
    cfg.host.chat = true;
    assert!(air.st[1].reconfigure(cfg));
    assert!(!air.st[0].cq_frame("N0C@LL", Some("2300")));
    for (call, bw, line) in
        [("N1CALL-5", "500", "CQFRAME N1CALL-5 500"), ("AB1CDE-15", "2750", "CQFRAME AB1CDE-15 2750")]
    {
        assert!(air.st[0].cq_frame(call, Some(bw)));
        let ok = air.run_until(15.0, |a| a.lines(1).iter().any(|l| l == line));
        assert!(ok, "A {:?}\nB {:?}", air.lines(0), air.lines(1));
        air.run_until(1.0, |_| false);
    }
    let b = air.lines(1);
    assert_eq!(b, ["BITRATE 1 RX", "SN", "CQFRAME N1CALL-5 500", "BITRATE 1 RX", "SN", "CQFRAME AB1CDE-15 2750"]);
    let a = air.lines(0);
    assert_eq!(a[..5], ["PENDING", "PTT ON", "BITRATE 1 TX", "PTT OFF", "CANCELPENDING"]);
}

#[test]
fn dcd_at_500_waits_for_busy_off() {
    let mut air = pair([Bandwidth::Hz500, Bandwidth::Hz500], 0.0);
    air.st[0].set_persistence(1.0);
    air.st[0].set_busy(true);
    assert!(air.st[0].kiss(Command::Generic, b"wait".to_vec()));
    air.run_until(2.0, |_| false);
    assert!(air.time_of(0, &Report::Host(HostEvent::Pending)).is_none());
    let off = air.secs();
    air.st[0].set_busy(false);
    air.run_until(1.0, |a| a.time_of(0, &Report::Host(HostEvent::Pending)).is_some());
    let t = air.time_of(0, &Report::Host(HostEvent::Pending)).unwrap() - off;
    assert!((0.19..0.22).contains(&t), "{t}");
}

fn sends_while_busy(bw: Bandwidth, ignore_dcd: bool) -> bool {
    let mut air = pair([bw, Bandwidth::Hz500], 0.0);
    air.st[0].set_ignore_dcd(ignore_dcd);
    air.st[0].set_busy(true);
    assert!(air.st[0].kiss(Command::Generic, b"now".to_vec()));
    air.step();
    air.time_of(0, &Report::Host(HostEvent::Pending)).is_some_and(|t| t < 0.02)
}

#[test]
fn ignore_dcd_sends_while_busy() {
    assert!(sends_while_busy(Bandwidth::Hz500, true));
}

#[test]
fn dcd_at_2300_does_not_wait() {
    assert!(sends_while_busy(Bandwidth::Hz2300, false));
}

#[test]
#[ignore = "needs the VARA lab captures in $XARA_CAPTURES; run with --release --ignored"]
fn vara_lab_captures() {
    let dir = captures_dir().join("kiss_lab");
    let cq = [
        "CQFRAME N0CALL 2300",
        "CQFRAME N1CALL-5 500",
        "CQFRAME N0CALL 2750",
        "CQFRAME AB1CDE-15 2750",
        "CQFRAME K1A 2300",
        "CQFRAME N0CALL 2300",
    ];
    for (run, want_cq) in
        [("k01_kiss_generic", &[][..]), ("k02_ax25_1to11", &[]), ("k03_ax25_12_z", &[]), ("k04_bw_after_kiss_cq", &cq)]
    {
        let x = xara::wav::read(&dir.join(run).join("in_ab.wav")).unwrap().samples;
        let mut cfg = Config::new(Bandwidth::Hz2300, "N1CALL");
        cfg.host.chat = true;
        let mut st = Station::new(cfg, Options::default());
        st.set_kiss_rx(true);
        let (mut got, mut lines) = (Vec::new(), Vec::new());
        let mut out = vec![0.0; BLOCK];
        for c in x.chunks(BLOCK).chain(std::iter::repeat_n(&[0.0; BLOCK][..], 600)) {
            st.process(c, &mut out[..c.len()]);
            while let Some(r) = st.pop() {
                match r {
                    Report::Kiss(cmd, d) => got.push((cmd.byte(), d)),
                    Report::Line(l) => lines.push(l),
                    _ => {}
                }
            }
        }
        let want = xara_host::kiss::Deframer::default().feed(&std::fs::read(dir.join(run).join("b_kiss.bin")).unwrap());
        assert!(!want.is_empty() || !want_cq.is_empty(), "{run}");
        assert_eq!(got, want, "{run}");
        assert_eq!(lines, want_cq, "{run}");
    }
}

/// Broadcasts whose announcement was lost on the air are handed over; announced ones once,
/// not twice; and none of it without a KISS client.
#[test]
fn a_broadcast_without_its_announcement_is_delivered() {
    use xara_arq::kiss;
    use xara_phy::hf::ctrl::{Fmt, frame_audio, leadin_grids};
    use xara_phy::hf::frame::Control;
    use xara_phy::hf::tx::Modulator;
    let beacon = b"20KEM63EHW4JBB      ".to_vec();
    let (level, fields) = kiss::fragments(&kiss::encode(Command::Generic, &beacon).unwrap()).unwrap();
    let frame = kiss::frame(&fields[0], level, Control::default(), 0x81);
    let mut rng = air::Rng(9);
    let data = Modulator::new(kiss::BW).transmission(level, &[&frame], &mut |n| n / 2);
    let head = frame_audio(&leadin_grids(), &kiss::unproto_codebook(), Fmt::F0, kiss::code_for_level(level), 0);
    for (client, announced, bw) in [
        (true, false, Bandwidth::Hz500),
        (true, false, Bandwidth::Hz2300),
        (true, true, Bandwidth::Hz500),
        (false, false, Bandwidth::Hz500),
    ] {
        let mut x = vec![0.0; 96_000];
        x.extend(head.iter().map(|v| if announced { *v } else { 0.0 }));
        x.extend(data.iter());
        x.extend(vec![0.0; 96_000]);
        let x: Vec<f64> = x.iter().map(|v| 0.1 * v + 0.01 * rng.gauss()).collect();
        let mut st = Station::new(Config::new(bw, "N1CALL"), Options::default());
        st.set_kiss_rx(client);
        let (mut got, mut sn, mut out) = (Vec::new(), 0, vec![0.0; BLOCK]);
        for c in x.chunks_exact(BLOCK) {
            st.process(c, &mut out);
            while let Some(r) = st.pop() {
                match r {
                    Report::Kiss(cmd, d) => got.push((cmd, d)),
                    Report::Host(HostEvent::Sn(_)) => sn += 1,
                    _ => {}
                }
            }
        }
        let want = if client { vec![(Command::Generic, beacon.clone())] } else { Vec::new() };
        assert_eq!((got, sn), (want, usize::from(client)), "client {client} announced {announced} {bw:?}");
    }
}

/// Announcements close together, as when several stations answer a Path Finder request at
/// once: one coming while the broadcast before it is still awaited is read by a receiver of
/// its own, not passed over (on 2026-12-15 five of four minutes' replies were). A frame two
/// receivers both find is handed over once.
#[test]
fn an_announcement_while_another_is_awaited_is_read() {
    use xara_arq::kiss;
    use xara_phy::hf::ctrl::{Fmt, frame_audio, leadin_grids};
    use xara_phy::hf::frame::Control;
    use xara_phy::hf::tx::Modulator;
    let grids = leadin_grids();
    let cb = kiss::unproto_codebook();
    let m = Modulator::new(kiss::BW);
    // An announcement, and the frame it announces.
    let parts = |data: &[u8]| {
        let (level, fields) = kiss::fragments(&kiss::encode(Command::Generic, data).unwrap()).unwrap();
        let frame = kiss::frame(&fields[0], level, Control::default(), 0x81);
        let head = frame_audio(&grids, &cb, Fmt::F0, kiss::code_for_level(level), 0);
        (head, m.transmission(level, &[&frame], &mut |n| n / 2))
    };
    let beacon = b"20KEM63EHW4JBB      ".to_vec();
    let hello = b"Hello".to_vec();
    let (head_a, _) = parts(&beacon);
    // B at level 1 (read only when announced) and at level 2, the level of A's lost frame.
    for b in [hello, b"21OEM78EGN9PMI      ".to_vec()] {
        let (head_b, data_b) = parts(&b);
        let mut x = vec![0.0; 96_000];
        x.extend(head_a.iter());
        x.extend(vec![0.0; 24_000]); // A's frame is lost
        x.extend(head_b.iter());
        x.extend(data_b.iter());
        x.extend(vec![0.0; 96_000 * 3]);
        let mut rng = air::Rng(4);
        let x: Vec<f64> = x.iter().map(|v| 0.1 * v + 0.01 * rng.gauss()).collect();
        let mut st = Station::new(Config::new(Bandwidth::Hz500, "N1CALL"), Options::default());
        st.set_kiss_rx(true);
        let (mut got, mut traces, mut out) = (Vec::new(), Vec::new(), vec![0.0; BLOCK]);
        for c in x.chunks_exact(BLOCK) {
            st.process(c, &mut out);
            while let Some(r) = st.pop() {
                match r {
                    Report::Kiss(_, d) => got.push(d),
                    Report::Trace(t) if t.contains("unproto") => traces.push(t),
                    _ => {}
                }
            }
        }
        assert_eq!(got, vec![b.clone()], "{traces:?}");
        assert!(!traces.iter().any(|t| t.ends_with("ignored")), "{traces:?}");
    }
}

/// A broadcast, announcement and all, as another station sends it.
fn broadcast_audio(data: &[u8]) -> (Vec<f64>, Vec<f64>) {
    use xara_arq::kiss;
    use xara_phy::hf::ctrl::{Fmt, frame_audio, leadin_grids};
    use xara_phy::hf::frame::Control;
    use xara_phy::hf::tx::Modulator;
    let (level, fields) = kiss::fragments(&kiss::encode(Command::Generic, data).unwrap()).unwrap();
    let frame = kiss::frame(&fields[0], level, Control::default(), 0x81);
    let cb = kiss::unproto_codebook();
    let head = frame_audio(&leadin_grids(), &cb, Fmt::F0, kiss::code_for_level(level), 0);
    (head, Modulator::new(kiss::BW).transmission(level, &[&frame], &mut |n| n / 2))
}

/// What one station did in [`call_with_broadcast`].
#[derive(Default)]
struct Did {
    kiss: Vec<(f64, Vec<u8>)>,
    ptt_on: usize,
    pending: Option<f64>,
    cancelled: Option<f64>,
    connected: Option<f64>,
    traces: Vec<String>,
}

/// N0CALL calls N1CALL for 80 s, with `extra` on top of what N1CALL hears from `delay` s after
/// it has answered. A caller that `gives_up` is not heard again once it has been answered.
fn call_with_broadcast(extra: &[f64], delay: f64, gives_up: bool, reads: bool) -> Did {
    let cfg = |call: &str, seed| Config { seed, ..Config::new(Bandwidth::Hz500, call) };
    let mut a = Station::new(cfg("N0CALL", 3), Options::default());
    let mut b = Station::new(cfg("N1CALL", 5), Options::default());
    b.set_kiss_rx(reads);
    let (mut to_a, mut to_b) = (vec![0.0; 2400], vec![0.0; 2400]);
    let mut rng = air::Rng(7);
    let mut did = Did::default();
    let (mut t, mut out, mut started) = (0usize, vec![0.0; BLOCK], None);
    assert!(a.connect("N0CALL", "N1CALL", &[]));
    while t < 80 * 48_000 {
        let mut hear =
            |line: &mut Vec<f64>| -> Vec<f64> { line.drain(..BLOCK).map(|v| v + 0.003 * rng.gauss()).collect() };
        let (ia, mut ib) = (hear(&mut to_a), hear(&mut to_b));
        if let Some(s) = started.map(|s: usize| s + (delay * 48_000.0) as usize) {
            for (k, v) in ib.iter_mut().enumerate() {
                *v += (t + k).checked_sub(s).and_then(|i| extra.get(i)).copied().unwrap_or(0.0);
            }
        }
        a.process(&ia, &mut out);
        to_b.extend(out.iter().map(|v| if gives_up && started.is_some() { 0.0 } else { 0.3 * v }));
        b.process(&ib, &mut out);
        to_a.extend(out.iter().map(|v| 0.3 * v));
        while a.pop().is_some() {}
        t += BLOCK;
        let now = t as f64 / 48_000.0;
        while let Some(r) = b.pop() {
            match r {
                Report::Kiss(_, d) => did.kiss.push((now, d)),
                Report::Ptt(true) => did.ptt_on += 1,
                Report::Host(HostEvent::Pending) => {
                    did.pending.get_or_insert(now);
                }
                Report::Host(HostEvent::CancelPending) => {
                    did.cancelled.get_or_insert(now);
                }
                Report::Host(HostEvent::Connected { .. }) => {
                    did.connected.get_or_insert(now);
                }
                Report::Trace(s) => did.traces.push(s),
                Report::Ptt(false) if did.pending.is_some() => {
                    started.get_or_insert(t);
                }
                _ => {}
            }
        }
    }
    did
}

/// A connect request that comes to nothing (noise taken for one, or a station that does not
/// hear the answer) leaves the station waiting for 30 s. Broadcasts are read meanwhile: on
/// 2026-12-16 two went by.
#[test]
fn broadcasts_are_read_while_a_caller_is_awaited() {
    let beacon = b"20ADN06IHKJ7RDY     ".to_vec();
    let (head, data) = broadcast_audio(&beacon);
    let whole: Vec<f64> = head.iter().chain(&data).map(|v| 0.1 * v).collect();
    let lone: Vec<f64> = head.iter().map(|_| 0.0).chain(data.iter().map(|v| 0.1 * v)).collect();
    for extra in [whole, lone] {
        let d = call_with_broadcast(&extra, 5.0, true, true);
        let (on, off) = (d.pending.expect("not answered"), d.cancelled.expect("still waiting"));
        assert!((28.0..33.0).contains(&(off - on)), "waited {on} to {off}");
        assert_eq!(d.kiss.len(), 1, "{:?}", d.traces);
        assert_eq!(d.kiss[0].1, beacon);
        assert!(d.kiss[0].0 < off, "read at {} after {off}", d.kiss[0].0);
        assert_eq!((d.ptt_on, d.connected), (1, None));
    }
}

/// A real caller comes first: with a broadcast's announcement arriving at any point of the
/// handshake, the link comes up exactly when it does with broadcasts off.
#[test]
fn a_broadcast_does_not_hold_up_a_caller() {
    let (head, data) = broadcast_audio(b"20ADN06IHKJ7RDY     ");
    let mut taken = 0;
    for level in [0.02, 0.06] {
        let extra: Vec<f64> = head.iter().chain(&data).map(|v| level * v).collect();
        for delay in [0.0, 0.3, 0.6, 1.0, 1.5, 2.5, 4.0] {
            let [off, on] = [false, true].map(|reads| call_with_broadcast(&extra, delay, false, reads));
            assert_eq!(on.connected, off.connected, "level {level} delay {delay}: {:?}", on.traces);
            assert!(on.connected.is_some(), "level {level} delay {delay}: {:?}", off.traces);
            assert_eq!(on.ptt_on, off.ptt_on, "level {level} delay {delay}");
            taken += on.traces.iter().filter(|t| t.ends_with("unproto")).count();
        }
    }
    assert!(taken > 0, "no announcement was heard during a handshake, so nothing was tested");
}

/// `x`, `hz` higher in pitch: single sideband mixing, good between 1 and 2 kHz.
fn shifted(x: &[f64], hz: f64) -> Vec<f64> {
    use std::f64::consts::PI;
    const N: usize = 100;
    let at = |i: usize, k: usize| i.checked_sub(k).and_then(|i| x.get(i)).copied().unwrap_or(0.0);
    (0..x.len())
        .map(|i| {
            let q: f64 = (1..=N)
                .step_by(2)
                .map(|m| {
                    let w = 2.0 / (PI * m as f64) * (0.5 + 0.5 * (PI * m as f64 / (N + 1) as f64).cos());
                    w * (at(i, N + m) - at(i, N - m))
                })
                .sum();
            let (s, c) = (2.0 * PI * hz * i as f64 / 48_000.0).sin_cos();
            at(i, N) * c - q * s
        })
        .collect()
}

/// Beacons that come one right after another: the reading and the lines go to each in turn as
/// soon as it is announced, and a frame of the last one that is read late does not take them back.
#[test]
fn the_offset_goes_to_the_next_station_at_once() {
    let (head, data) = broadcast_audio(b"20KEM63EHW4JBB      ");
    let whole: Vec<f64> = head.iter().chain(&data).map(|v| 0.1 * v).collect();
    let mut rng = air::Rng(9);
    let mut out = vec![0.0; BLOCK];
    for gap in [48_000, 14_400, 2_400] {
        let mut st = Station::new(Config::new(Bandwidth::Hz500, "N1CALL"), Options::default());
        st.set_kiss_rx(true);
        let offsets = [14.0, -11.0, 18.0, -6.0];
        let mut x = vec![0.0; 48_000];
        let mut starts = Vec::new();
        for hz in offsets {
            starts.push(x.len());
            x.extend(shifted(&whole, hz));
            x.extend(vec![0.0; gap]);
        }
        x.extend(vec![0.0; 96_000]);
        let x: Vec<f64> = x.iter().map(|v| v + 0.005 * rng.gauss()).collect();
        let (mut got, mut seen) = (0, Vec::new());
        for (i, c) in x.chunks_exact(BLOCK).enumerate() {
            st.process(c, &mut out);
            while let Some(r) = st.pop() {
                got += usize::from(matches!(r, Report::Kiss(..)));
            }
            let link = st.link();
            if link.following {
                seen.push((i * BLOCK, link.afc_hz.expect("no offset")));
            }
        }
        assert_eq!(got, offsets.len(), "gap {gap}");
        for (k, hz) in offsets.iter().enumerate() {
            // From just after its announcement to the end of its frame, only this station's.
            let (from, to) = (starts[k] + head.len() + 9_600, starts[k] + whole.len() - 4_800);
            let own: Vec<f64> = seen.iter().filter(|(t, _)| (from..to).contains(t)).map(|s| s.1).collect();
            assert!(own.len() >= (to - from) / BLOCK - 1, "gap {gap}: {hz} Hz not followed throughout");
            assert!(own.iter().all(|v| (v - hz).abs() < 3.0), "gap {gap}: {hz} Hz shown as {own:?}");
        }
    }
}

/// Between links the AFC reading is how far off frequency the broadcast being read is, from its
/// announcement on, and a little longer; it is followed until its end and no further.
#[test]
fn the_offset_of_each_broadcast_is_shown() {
    let (head, data) = broadcast_audio(b"20KEM63EHW4JBB      ");
    let whole: Vec<f64> = head.iter().chain(&data).map(|v| 0.1 * v).collect();
    let mut st = Station::new(Config::new(Bandwidth::Hz500, "N1CALL"), Options::default());
    st.set_kiss_rx(true);
    assert_eq!(st.link().afc_hz, None);
    let mut rng = air::Rng(4);
    let mut out = vec![0.0; BLOCK];
    for hz in [12.0, -9.0, 0.0, 20.0] {
        let x = [vec![0.0; 96_000], shifted(&whole, hz), vec![0.0; 96_000]].concat();
        let x: Vec<f64> = x.iter().map(|v| v + 0.005 * rng.gauss()).collect();
        let end = x.len() - 96_000;
        let (mut got, mut afc, mut shown) = (0, f64::NAN, (usize::MAX, 0));
        for (i, c) in x.chunks_exact(BLOCK).enumerate() {
            st.process(c, &mut out);
            while let Some(r) = st.pop() {
                got += usize::from(matches!(r, Report::Kiss(..)));
            }
            let link = st.link();
            afc = link.afc_hz.unwrap_or(afc);
            if link.following {
                // From its first moment, though the last station's reading was still up.
                assert!((afc - hz).abs() < 3.0, "{hz} Hz off, followed at {afc}");
                shown = (shown.0.min(i * BLOCK), i * BLOCK);
            }
        }
        assert!(shown.0 < 96_000 + head.len() + 24_000, "followed only from {}", shown.0);
        assert!((end - 4800..end + 24_000).contains(&shown.1), "followed until {} for an end at {end}", shown.1);
        assert!(got == 1 && (afc - hz).abs() < 1.5, "{hz} Hz off: {got} read, shown as {afc}");
    }
}

/// An announcement is found wherever the last station heard was: here one far off frequency
/// the one way, then one the other way, further from the first than an announcement is looked
/// for. Short ones, as only beacon-length broadcasts are read with no announcement.
#[test]
fn one_stations_offset_does_not_hide_the_next_ones_announcement() {
    let (head, data) = broadcast_audio(b"Hi");
    let whole: Vec<f64> = head.iter().chain(&data).map(|v| 0.1 * v).collect();
    let mut st = Station::new(Config::new(Bandwidth::Hz500, "N1CALL"), Options::default());
    st.set_kiss_rx(true);
    let mut rng = air::Rng(4);
    let mut out = vec![0.0; BLOCK];
    for hz in [75.0, -75.0, 75.0] {
        let x = [vec![0.0; 96_000], shifted(&whole, hz), vec![0.0; 96_000]].concat();
        let x: Vec<f64> = x.iter().map(|v| v + 0.005 * rng.gauss()).collect();
        let mut got = 0;
        for c in x.chunks_exact(BLOCK) {
            st.process(c, &mut out);
            while let Some(r) = st.pop() {
                got += usize::from(matches!(r, Report::Kiss(..)));
            }
        }
        assert_eq!(got, 1, "{hz} Hz off");
    }
}
