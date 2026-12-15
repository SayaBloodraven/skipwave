//! The monitor built into the modem (`xara --monitor`): fed the air of a 500 Hz link between two
//! other stations, its 500 Hz decoder follows the link, which a 2300 Hz-only monitor could not.

mod common;

use common::air::{self, BLOCK, payload};
use std::time::{Duration, Instant};
use xara::monitor::MonitorOpts;
use xara::monitor::live::{Drained, LiveMonitor};
use xara::monitor::record::Record;
use xara::station::hf::Station;
use xara::station::{Modem, Options, Report};
use xara_arq::hf::session::Config;
use xara_arq::host::HostEvent;
use xara_phy::hf::level::Bandwidth;

#[test]
fn the_built_in_monitor_follows_a_500_hz_link() {
    common::keying_from_env();
    let cfg = |call: &str, seed| {
        let mut c = Config { seed, ..Config::new(Bandwidth::Hz500, call) };
        c.host.registered = true;
        c
    };
    let st = [Station::new(cfg("N0CALL", 3), Options::default()), Station::new(cfg("N1CALL", 5), Options::default())];
    let mut link = air::Air::pair(st, [2400; 2], 0.002, |r| !matches!(r, Report::Host(HostEvent::Connected { .. })));
    let bws = [Bandwidth::Hz500, Bandwidth::Hz2300];
    let mut mon = LiveMonitor::start(&bws, &MonitorOpts::default()).unwrap();

    link.st[0].connect("N0CALL", "N1CALL", &[]);
    let mut got = Drained::default();
    let take = |d: Drained, got: &mut Drained| {
        got.lines.extend(d.lines);
        got.heard = d.heard.or(got.heard.take());
        got.dropped_ms += d.dropped_ms;
        got.seen = d.seen.or(got.seen.take());
    };
    let linked = |l: &air::Air<Station, 2>| {
        l.events.iter().all(|e| e.iter().any(|(_, r)| matches!(r, Report::Host(HostEvent::Connected { .. }))))
    };
    let step = |link: &mut air::Air<Station, 2>, mon: &mut LiveMonitor, got: &mut Drained| {
        link.step();
        let (w, rng, noise) = (&link.wire, &mut link.rng, link.noise);
        let tail = |i: usize| w[i].range(w[i].len() - BLOCK..);
        let heard: Vec<f64> = tail(0).zip(tail(1)).map(|(a, b)| a + b + noise * rng.gauss()).collect();
        mon.feed_waiting(&heard);
        take(mon.drain(), got);
    };
    let end = link.secs() + 60.0;
    while link.secs() < end && !linked(&link) {
        step(&mut link, &mut mon, &mut got);
    }
    assert!(linked(&link), "the two stations should link");
    // The session header goes out with the first data, as in VARA.
    let data = payload(300, 77);
    link.st[0].send(&data);
    let end = link.secs() + 90.0;
    while link.secs() < end && link.got[1].len() < data.len() {
        step(&mut link, &mut mon, &mut got);
    }
    assert_eq!(link.got[1], data, "the data should arrive");
    // The decoders run on their own threads; give them time to catch up.
    let deadline = Instant::now() + Duration::from_secs(60);
    let header = |g: &Drained| {
        g.lines
            .iter()
            .any(|h| h.bw == Bandwidth::Hz500 && matches!(&h.line.rec, Record::Header { call, .. } if call == "N0CALL"))
    };
    while !header(&got) && Instant::now() < deadline {
        std::thread::sleep(Duration::from_millis(100));
        take(mon.drain(), &mut got);
    }
    let text: Vec<String> = got.lines.iter().map(|h| format!("{} {}", h.bw.hz(), h.line.text)).collect();
    assert!(header(&got), "the 500 Hz decoder should read the caller's header:\n{}", text.join("\n"));
    assert!(
        !got.lines.iter().any(|h| h.bw == Bandwidth::Hz2300 && matches!(h.line.rec, Record::Header { .. })),
        "a 2300 Hz decoder cannot read a 500 Hz link's frames:\n{}",
        text.join("\n")
    );
    assert!(got.heard.as_deref().is_some_and(|h| h.contains("N0CALL")), "{:?}", got.heard);
    assert_eq!(got.dropped_ms, 0, "fed waiting, nothing is dropped");
    // Its frames are drawn on the constellation display too, as VARA draws all it hears.
    let (bw, seen) = got.seen.expect("a transmission for the constellation display");
    assert_eq!(bw, Bandwidth::Hz500);
    assert!(seen.points.len() >= 50, "{} points", seen.points.len());
}

/// A beacon is a broadcast: the monitor's broadcast receiver reads it, and its link receiver,
/// which reads the same waveform at 500 Hz, must not report it again as a link's data or
/// pin its control frame on some answerer (the "#197FB5" seen on the air).
#[test]
fn a_beacon_is_reported_once_as_a_broadcast() {
    use xara::monitor::Monitor;
    use xara_arq::kiss::Command;
    common::keying_from_env();
    let cfg = |call: &str, seed| Config { seed, ..Config::new(Bandwidth::Hz500, call) };
    let st = [Station::new(cfg("N0CALL", 3), Options::default()), Station::new(cfg("N1CALL", 5), Options::default())];
    let mut link = air::Air::pair(st, [2400; 2], 0.002, |_| false);
    let mut mon = Monitor::new(Bandwidth::Hz500, &MonitorOpts::default());
    let beacon = b"20CFM08TEK4DND      ".to_vec();
    let (mut recs, mut late) = (Vec::new(), Vec::new());
    for i in 0..3 {
        assert!(link.st[0].kiss(Command::Generic, beacon.clone()), "beacon {i}");
        let end = link.secs() + 20.0;
        while link.secs() < end {
            link.step();
            let (w, rng, noise) = (&link.wire, &mut link.rng, link.noise);
            let tail = |i: usize| w[i].range(w[i].len() - BLOCK..);
            let heard: Vec<f64> = tail(0).zip(tail(1)).map(|(a, b)| a + b + noise * rng.gauss()).collect();
            mon.feed(&heard);
            while let Some(l) = mon.pop() {
                if matches!(l.rec, Record::Kiss { .. }) {
                    late.push(mon.now() - l.t);
                }
                recs.push(l);
            }
        }
    }
    mon.finish();
    while let Some(l) = mon.pop() {
        recs.push(l);
    }
    let text: Vec<String> = recs.iter().map(|l| format!("{:8.2} {}", l.t, l.text)).collect();
    let text = text.join("\n");
    let kiss = recs.iter().filter(|l| matches!(&l.rec, Record::Kiss { data, .. } if *data == beacon)).count();
    assert_eq!(kiss, 3, "each beacon read by the broadcast receiver:\n{text}");
    let as_link = recs
        .iter()
        .filter(|l| matches!(l.rec, Record::Data { .. } | Record::Payload { .. } | Record::Ctrl { .. }))
        .count();
    assert_eq!(as_link, 0, "nothing reported again as a link:\n{text}");
    // Broadcasts are shown about a second after they end, not after the hold links need.
    assert!(late.len() == 3 && late.iter().all(|&d| d < 2.0), "shown after {late:?} s");
}

/// A beacon goes out at 500 Hz whichever decoder draws it: the 2300 Hz decoder's broadcast
/// receiver reads 500 Hz beacons too, and the constellation box once labelled such a beacon
/// "2300".
#[test]
fn a_beacon_drawn_by_the_2300_hz_decoder_is_labelled_500() {
    use xara::monitor::Monitor;
    use xara_arq::kiss::Command;
    common::keying_from_env();
    let cfg = |call: &str, seed| Config { seed, ..Config::new(Bandwidth::Hz500, call) };
    let st = [Station::new(cfg("N0CALL", 3), Options::default()), Station::new(cfg("N1CALL", 5), Options::default())];
    let mut link = air::Air::pair(st, [2400; 2], 0.002, |_| false);
    let mut mon = Monitor::new(Bandwidth::Hz2300, &MonitorOpts::default());
    assert!(link.st[0].kiss(Command::Generic, b"20CFM08TEK4DND      ".to_vec()));
    let end = link.secs() + 20.0;
    while link.secs() < end && mon.seen.is_none() {
        link.step();
        let (w, rng, noise) = (&link.wire, &mut link.rng, link.noise);
        let tail = |i: usize| w[i].range(w[i].len() - BLOCK..);
        let heard: Vec<f64> = tail(0).zip(tail(1)).map(|(a, b)| a + b + noise * rng.gauss()).collect();
        mon.feed(&heard);
        while mon.pop().is_some() {}
    }
    let seen = mon.seen.take().expect("the 2300 Hz decoder draws the beacon");
    assert_eq!(seen.bw, Some(Bandwidth::Hz500), "a beacon is a 500 Hz signal");
}

/// A 2300 Hz beacon is read by the 2300 Hz decoder's broadcast receiver; the 500 Hz decoder,
/// which cannot read it as a broadcast, must not take it for a 500 Hz link either (the
/// "500 CALLER c31 CONNECT caller -> #CD809D" and DATA lines seen on the air).
#[test]
fn a_wide_beacon_is_not_a_narrow_link() {
    use xara_arq::kiss::Command;
    common::keying_from_env();
    let cfg = |call: &str, seed| Config { seed, ..Config::new(Bandwidth::Hz2300, call) };
    let st = [Station::new(cfg("N0CALL", 3), Options::default()), Station::new(cfg("N1CALL", 5), Options::default())];
    let mut link = air::Air::pair(st, [2400; 2], 0.002, |_| false);
    let mut mon = LiveMonitor::start(&[Bandwidth::Hz500, Bandwidth::Hz2300], &MonitorOpts::default()).unwrap();
    let beacon = b"20CEN34JQN9MEC      ".to_vec();
    let mut got = Vec::new();
    for i in 0..3 {
        assert!(link.st[0].kiss(Command::Generic, beacon.clone()), "beacon {i}");
        let end = link.secs() + 20.0;
        while link.secs() < end {
            link.step();
            let (w, rng, noise) = (&link.wire, &mut link.rng, link.noise);
            let tail = |i: usize| w[i].range(w[i].len() - BLOCK..);
            let heard: Vec<f64> = tail(0).zip(tail(1)).map(|(a, b)| a + b + noise * rng.gauss()).collect();
            mon.feed_waiting(&heard);
            got.extend(mon.drain().lines);
        }
    }
    // Quiet air, long enough for every decoder to release what it holds.
    for _ in 0..(30 * 48000 / BLOCK) {
        let quiet: Vec<f64> = (0..BLOCK).map(|_| link.noise * link.rng.gauss()).collect();
        mon.feed_waiting(&quiet);
    }
    let deadline = Instant::now() + Duration::from_secs(30);
    while Instant::now() < deadline {
        std::thread::sleep(Duration::from_millis(200));
        got.extend(mon.drain().lines);
    }
    let text: Vec<String> = got.iter().map(|h| format!("{:8.2} {} {}", h.line.t, h.bw.hz(), h.line.text)).collect();
    let text = text.join("\n");
    let kiss = got.iter().filter(|h| matches!(&h.line.rec, Record::Kiss { data, .. } if *data == beacon)).count();
    assert_eq!(kiss, 3, "each beacon reported once:\n{text}");
    let as_link = got
        .iter()
        .filter(|h| {
            matches!(
                h.line.rec,
                Record::Data { .. }
                    | Record::Payload { .. }
                    | Record::Ctrl { .. }
                    | Record::Header { .. }
                    | Record::LinkEnd { .. }
            )
        })
        .count();
    assert_eq!(as_link, 0, "nothing reported as a link:\n{text}");
}

/// A beacon whose announcement was lost is still shown as a broadcast, once, and not as a
/// link's data, by the decoder of either bandwidth.
#[test]
fn a_beacon_without_its_announcement_is_a_broadcast() {
    use xara::monitor::Monitor;
    use xara_arq::kiss::{self, Command};
    use xara_phy::hf::frame::Control;
    use xara_phy::hf::tx::Modulator;
    common::keying_from_env();
    let beacon = b"20CFM08TEK4DND      ".to_vec();
    let (level, fields) = kiss::fragments(&kiss::encode(Command::Generic, &beacon).unwrap()).unwrap();
    let frame = kiss::frame(&fields[0], level, Control::default(), 0x81);
    let tx = Modulator::new(kiss::BW).transmission(level, &[&frame], &mut |n| n / 2);
    let mut rng = air::Rng(4);
    let quiet = vec![0.0; 48_000 * 15];
    let x: Vec<f64> =
        quiet.iter().chain(&tx).chain(&quiet).map(|v| 0.1 * v + 0.01 * rng.gauss()).collect();
    for bw in [Bandwidth::Hz500, Bandwidth::Hz2300] {
        let mut mon = Monitor::new(bw, &MonitorOpts::default());
        x.chunks(BLOCK).for_each(|c| mon.feed(c));
        mon.finish();
        let recs: Vec<_> = std::iter::from_fn(|| mon.pop()).collect();
        let kiss = recs.iter().filter(|l| matches!(&l.rec, Record::Kiss { data, .. } if *data == beacon)).count();
        let link = recs.iter().filter(|l| matches!(l.rec, Record::Data { .. } | Record::Payload { .. })).count();
        assert_eq!((kiss, link), (1, 0), "{bw:?}: {:?}", recs.iter().map(|l| &l.text).collect::<Vec<_>>());
    }
}
