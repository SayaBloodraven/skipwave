//! Each data frame of a link is reported with some of its symbols, for the web UI's
//! constellation display, as VARA draws after every packet.

mod common;

use common::air::{self, payload};
use xara::station::hf::Station;
use xara::station::{Modem, Options, Report};
use xara_arq::hf::session::Config;
use xara_arq::host::HostEvent;
use xara_phy::hf::level::Bandwidth;

#[test]
fn received_data_frames_are_drawn() {
    common::keying_from_env();
    let cfg = |call: &str, seed| {
        let mut c = Config { seed, ..Config::new(Bandwidth::Hz500, call) };
        c.host.registered = true;
        c
    };
    let st = [Station::new(cfg("N0CALL", 3), Options::default()), Station::new(cfg("N1CALL", 5), Options::default())];
    let mut link = air::Air::pair(st, [2400; 2], 0.002, |r| matches!(r, Report::Trace(_)));
    link.st[0].connect("N0CALL", "N1CALL", &[]);
    let data = payload(2000, 9);
    let mut sent = false;
    let end = link.secs() + 180.0;
    while link.secs() < end && link.got[1].len() < data.len() {
        link.step();
        let linked = link.events[0].iter().any(|(_, r)| matches!(r, Report::Host(HostEvent::Connected { .. })));
        if !sent && linked {
            link.st[0].send(&data);
            sent = true;
        }
    }
    assert_eq!(link.got[1], data, "the data should arrive");
    let frames: Vec<(bool, Vec<[f32; 2]>)> = link.events[1]
        .iter()
        .filter_map(|(_, r)| match r {
            Report::Constellation { ok, points, .. } => Some((*ok, points.clone())),
            _ => None,
        })
        .collect();
    let good: Vec<_> = frames.iter().filter(|f| f.0).collect();
    assert!(good.len() >= 3, "{} frames drawn, {} decoded", frames.len(), good.len());
    for (_, p) in &good {
        assert!(p.len() >= 50, "{} points", p.len());
        // A clean frame's symbols sit away from the centre: on the bands or the
        // constellation's points, not smeared across it.
        let away = p.iter().filter(|[x, y]| x.hypot(*y) > 0.25).count();
        assert!(away * 10 >= p.len() * 9, "{away} of {} away from the centre", p.len());
    }
}
