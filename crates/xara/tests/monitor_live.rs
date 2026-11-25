//! The monitor built into the modem (`xara --monitor`): fed the air of a 500 Hz link between two
//! other stations, its 500 Hz decoder follows the link, which a 2300 Hz-only monitor could not.

mod common;

use common::air::{self, BLOCK, payload};
use std::time::{Duration, Instant};
use xara::monitor::MonitorOpts;
use xara::monitor::live::{Drained, LiveMonitor, bandwidths};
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
    let bws = bandwidths(Bandwidth::Hz2300);
    assert_eq!(bws, [Bandwidth::Hz500, Bandwidth::Hz2300]);
    let mut mon = LiveMonitor::start(&bws, &MonitorOpts::default()).unwrap();

    link.st[0].connect("N0CALL", "N1CALL", &[]);
    let mut got = Drained::default();
    let take = |d: Drained, got: &mut Drained| {
        got.lines.extend(d.lines);
        got.heard = d.heard.or(got.heard.take());
        got.dropped_ms += d.dropped_ms;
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
}
