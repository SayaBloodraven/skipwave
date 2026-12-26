mod common;

use common::{Rng, random_frame};
use xara_phy::hf::level::{Bandwidth, Record, Waveform};
use xara_phy::hf::rx::receiver::{Event, Receiver};
use xara_phy::hf::tx::Modulator;

fn normalise(x: &[f64]) -> Vec<f64> {
    let rms = (x.iter().map(|v| v * v).sum::<f64>() / x.len() as f64).sqrt();
    x.iter().map(|v| v / (rms + 1e-12) * 0.12).collect()
}

fn burst(rng: &mut Rng, m: &Modulator, rec: Record, frames: &[&[u8]], noise: f64) -> Vec<f64> {
    let tx = normalise(&m.transmission(rec, frames, &mut |n| rng.below(n)));
    let mut x = vec![0.0; 24000];
    x.extend(tx);
    x.extend(vec![0.0; 24000]);
    x.iter().map(|v| v + noise * rng.gauss()).collect()
}

fn run(rx: &mut Receiver, x: &[f64]) -> Vec<Event> {
    let mut ev: Vec<Event> = x.chunks(480).flat_map(|b| rx.feed(b)).collect();
    ev.extend(rx.flush());
    ev
}

fn decoded(ev: &[Event]) -> Vec<Vec<u8>> {
    ev.iter()
        .filter_map(|e| match e {
            Event::Frame(f) if f.frame.ok => Some(f.frame.bytes.clone()),
            _ => None,
        })
        .collect()
}

#[test]
fn single_frames_every_level() {
    let mut rng = Rng::new(7);
    let mut fails = Vec::new();
    for bw in Bandwidth::ALL {
        let m = Modulator::new(bw);
        for rec in bw.levels() {
            let frame = random_frame(&mut rng, bw.level(rec).frame_bytes() as usize);
            let x = burst(&mut rng, &m, rec, &[&frame], 0.002);
            let mut rx = Receiver::new(bw, &[rec], 1, None);
            let ev = run(&mut rx, &x);
            let txs = ev.iter().filter(|e| matches!(e, Event::Tx(_))).count();
            // A clean frame is read the first time, and the log must not claim a second look.
            let second = ev.iter().any(|e| matches!(e, Event::Frame(f) if f.frame.second_look));
            if decoded(&ev) != [frame.clone()] || txs != 1 || second {
                fails.push((bw, rec, decoded(&ev).len(), txs));
            }
        }
    }
    assert!(fails.is_empty(), "{fails:?}");
}

fn shift(x: &[f64], hz: f64) -> Vec<f64> {
    let n = x.len().next_power_of_two() * 2;
    let mut a: Vec<rustfft::num_complex::Complex64> = x.iter().map(|&v| v.into()).collect();
    a.resize(n, Default::default());
    let mut p = rustfft::FftPlanner::new();
    p.plan_fft_forward(n).process(&mut a);
    for (k, v) in a.iter_mut().enumerate() {
        *v *= if k == 0 {
            1.0
        } else if k < n / 2 {
            2.0
        } else {
            0.0
        };
    }
    p.plan_fft_inverse(n).process(&mut a);
    a.iter()
        .take(x.len())
        .enumerate()
        .map(|(i, v)| {
            (v / n as f64
                * rustfft::num_complex::Complex64::from_polar(
                    1.0,
                    2.0 * std::f64::consts::PI * hz * i as f64 / 48000.0,
                ))
            .re
        })
        .collect()
}

#[test]
fn double_frames() {
    let mut rng = Rng::new(8);
    let mut fails = Vec::new();
    for (bw, recs) in [
        (Bandwidth::Hz2300, vec![1, 4, 5, 9, 12, 15]),
        (Bandwidth::Hz500, vec![2, 4, 9]),
        (Bandwidth::Hz2750, vec![7, 16]),
    ] {
        let m = Modulator::new(bw);
        for rec in recs.into_iter().map(|r| Record::new(r).unwrap()) {
            let n = bw.level(rec).frame_bytes() as usize;
            let (f1, f2) = (random_frame(&mut rng, n), random_frame(&mut rng, n));
            let x = burst(&mut rng, &m, rec, &[&f1, &f2], 0.002);
            let mut rx = Receiver::new(bw, &[rec], 2, None);
            let ev = run(&mut rx, &x);
            let tx: Vec<_> = ev.iter().filter_map(|e| if let Event::Tx(t) = e { Some(t) } else { None }).collect();
            if decoded(&ev) != [f1.clone(), f2.clone()] || tx.len() != 1 || !tx[0].complete {
                fails.push((bw, rec, decoded(&ev).len(), tx.len()));
            }
        }
    }
    assert!(fails.is_empty(), "{fails:?}");
}

#[test]
fn unexpected_second_frame_is_picked_up() {
    let mut rng = Rng::new(9);
    let bw = Bandwidth::Hz2300;
    let m = Modulator::new(bw);
    for rec in [3, 6, 10].map(|r| Record::new(r).unwrap()) {
        let n = bw.level(rec).frame_bytes() as usize;
        let (mut f1, f2) = (random_frame(&mut rng, n), random_frame(&mut rng, n));
        // A transmission's first frame of two never says it is the last.
        mark_last(&mut f1, false);
        let x = burst(&mut rng, &m, rec, &[&f1, &f2], 0.002);
        let mut rx = Receiver::new(bw, &[rec], 1, None);
        let ev = run(&mut rx, &x);
        assert_eq!(decoded(&ev), [f1, f2], "record {rec}");
    }
}

#[test]
fn offsets_and_noise() {
    let mut rng = Rng::new(10);
    let bw = Bandwidth::Hz2300;
    let m = Modulator::new(bw);
    let mut fails = Vec::new();
    for rec in bw.levels() {
        for hz in [-30.0, 25.0] {
            let frame = random_frame(&mut rng, bw.level(rec).frame_bytes() as usize);
            let x = shift(&burst(&mut rng, &m, rec, &[&frame], 0.0), hz);
            let noise = if bw.level(rec).bps >= 4 && !bw.level(rec).is_fsk() { 0.004 } else { 0.03 };
            let x: Vec<f64> = x.iter().map(|v| v + noise * rng.gauss()).collect();
            let near: Vec<Record> =
                [rec.get().saturating_sub(1), rec.get(), rec.get() + 1].into_iter().filter_map(Record::new).collect();
            let mut rx = Receiver::new(bw, &near, 1, None);
            let ev = run(&mut rx, &x);
            if !decoded(&ev).contains(&frame) {
                fails.push((rec, hz));
            }
        }
    }
    assert!(fails.is_empty(), "{fails:?}");
}

#[test]
fn control_frames() {
    use xara_phy::call::call_hash;
    use xara_phy::hf::ctrl::{Codebook, Fmt, Role, leadin_grids, leadin_symbols, synth};
    use xara_phy::hf::rx::ctrl::rx_entries;
    let mut rng = Rng::new(11);
    let grids = leadin_grids();
    for bw in Bandwidth::ALL {
        let mut cb = Codebook::new(call_hash(b"N1CALL"), [call_hash(b"N2CALL"), 0, 0, 0, 0], Role::Caller, bw);
        cb.set_connect_codes(call_hash(b"N2CALL"), Role::Caller);
        let entries = rx_entries(&cb, 0);
        for (fmt, code, hz) in
            [(Fmt::F0, 1, 0.0), (Fmt::F1, 7, 30.0), (Fmt::F2, 49, -60.0), (Fmt::F0, 12, 90.0), (Fmt::F2, 5, 0.0)]
        {
            let lead = &grids[fmt.index()][..leadin_symbols(fmt, code, 0) as usize];
            let mut x = vec![0.0; 24000];
            x.extend(normalise(&synth(lead, cb.rx(fmt, code))));
            x.extend(vec![0.0; 24000]);
            let x: Vec<f64> = shift(&x, hz).iter().map(|v| v + 0.02 * rng.gauss()).collect();
            let mut rx = Receiver::new(bw, &[], 1, Some(&entries));
            let ev = run(&mut rx, &x);
            let got: Vec<_> = ev.iter().filter_map(|e| if let Event::Ctrl(c) = e { Some(c) } else { None }).collect();
            assert_eq!(got.len(), 1, "{bw:?} fmt {fmt} code {code}: {got:?}");
            assert_eq!((got[0].det.code, got[0].det.fmt), (code, fmt), "{bw:?}");
            assert!((got[0].afc_hz - hz).abs() < 6.0, "{bw:?} fmt {fmt}: afc {} for {hz}", got[0].afc_hz);
            assert!(got[0].det.hits >= fmt.params().min_hits as usize);
        }
    }
}

/// The control byte's last bit (third byte from the end), which only a transmission's final
/// frame carries.
const LAST: u8 = 2;

/// Sets or clears a test frame's last bit, keeping its CRC right.
fn mark_last(frame: &mut Vec<u8>, last: bool) {
    let n = frame.len();
    frame[n - 3] = if last { frame[n - 3] | LAST } else { frame[n - 3] & !LAST };
    frame.truncate(n - 2);
    let crc = xara_phy::crc::crc16_genibus(frame).to_be_bytes();
    frame.extend(crc);
}

/// Signals carrying on after a frame (other stations on a busy frequency) for a second.
fn other_stations(rng: &mut Rng, x: &mut [f64], from: usize, ms: usize) {
    let tones: Vec<(f64, f64)> =
        (6..60).map(|k| (k as f64 * 50.0, rng.below(1000) as f64 / 1000.0 * std::f64::consts::TAU)).collect();
    let g = 0.12 / (tones.len() as f64 / 2.0).sqrt();
    for i in 0..ms * 48 {
        let t = i as f64 / 48000.0;
        x[from + i] += g * tones.iter().map(|&(f, ph)| (std::f64::consts::TAU * f * t + ph).sin()).sum::<f64>();
    }
}

/// A frame marked last is handed over as soon as it is decoded, even with signals carrying on
/// after it: nothing can follow it in its transmission. On ZS4WW's 500 Hz link (2026-12-01,
/// 14.105 MHz) each level-1 frame was held back 5.3 s, a whole frame's length, while the
/// receiver watched for a second frame in other stations' signals, so frames decoded right
/// were answered as missed and sent again. Unmarked, the receiver still waits and looks.
#[test]
fn a_frame_marked_last_is_handed_over_at_once() {
    let mut rng = Rng::new(12);
    for bw in Bandwidth::ALL {
        let m = Modulator::new(bw);
        for rec in [1, 3].map(|r| Record::new(r).unwrap()) {
            for last in [true, false] {
                let n = bw.level(rec).frame_bytes() as usize;
                let mut frame = random_frame(&mut rng, n);
                mark_last(&mut frame, last);
                let tx = normalise(&m.transmission(rec, &[&frame], &mut |k| rng.below(k)));
                let mut x = vec![0.0; 24000];
                x.extend(&tx);
                let end = x.len();
                x.extend(vec![0.0; 600_000]);
                other_stations(&mut rng, &mut x, end, 1000);
                let x: Vec<f64> = x.iter().map(|v| v + 0.002 * rng.gauss()).collect();
                let mut rx = Receiver::new(bw, &[rec], 1, None);
                let mut handed = Vec::new();
                for (i, b) in x.chunks(480).enumerate() {
                    for e in rx.feed(b) {
                        if let Event::Tx(t) = e {
                            handed.push((t.ok(), ((i + 1) * 480).saturating_sub(end)));
                        }
                    }
                }
                assert_eq!(handed.len(), 1, "{bw:?} {rec:?} last {last}: {handed:?}");
                assert_eq!(handed[0].0, [true], "{bw:?} {rec:?} last {last}");
                if last {
                    assert!(handed[0].1 < 24000, "{bw:?} {rec:?}: handed over {} samples after the frame", handed[0].1);
                }
            }
        }
    }
}

/// Silence from the radio (an SDR that mutes its receiver while this station transmits, and
/// a little after) is not the band's noise floor. Taken as one, every weak frame followed by
/// plain band noise looked like the start of a second frame and was held back a whole
/// frame's length: K7QB's 500 Hz level-1 text on 2026-12-01 through ZeusSDR, each frame 5.3 s
/// late and answered as missed. Here a weak frame, not marked last, follows two seconds of
/// such silence and is followed by nothing but noise: it is handed over at once.
#[test]
fn radio_silence_before_a_weak_frame_does_not_hold_it_back() {
    let mut rng = Rng::new(13);
    let mut slow = Vec::new();
    for bw in Bandwidth::ALL {
        let m = Modulator::new(bw);
        for rec in [1, 3].map(|r| Record::new(r).unwrap()) {
            let n = bw.level(rec).frame_bytes() as usize;
            let mut frame = random_frame(&mut rng, n);
            mark_last(&mut frame, false);
            let tx = normalise(&m.transmission(rec, &[&frame], &mut |k| rng.below(k)));
            // Weak: about as strong as the band's noise within the signal's own bandwidth
            // (K7QB's frames were near -10 dB).
            let noise = if bw == Bandwidth::Hz500 { 0.8 } else { 0.35 };
            // Noise, then a second and a half of the radio's silence ending just before the
            // frame (this station's reply, and the SDR's resume delay), then the frame.
            let mut x: Vec<f64> = (0..48000).map(|_| noise * rng.gauss()).collect();
            x.extend(vec![0.0; 72000]);
            x.extend((0..4800).map(|_| noise * rng.gauss()));
            x.extend(tx.iter().map(|v| v + noise * rng.gauss()));
            let end = x.len();
            x.extend((0..600_000).map(|_| noise * rng.gauss()));
            let mut rx = Receiver::new(bw, &[rec], 1, None);
            let mut handed = None;
            for (i, b) in x.chunks(480).enumerate() {
                for e in rx.feed(b) {
                    if let Event::Tx(t) = e {
                        if t.ok() == [true] && handed.is_none() {
                            handed = Some(((i + 1) * 480).saturating_sub(end));
                        }
                    }
                }
            }
            match handed {
                Some(late) if late < 24000 => {}
                other => slow.push((bw, rec, other)),
            }
        }
    }
    assert!(slow.is_empty(), "handed over late or not decoded (samples after the frame): {slow:?}");
}

#[test]
fn noise_after_a_single_frame_is_not_frame_2() {
    let mut rng = Rng::new(11);
    let mut fails = Vec::new();
    for bw in Bandwidth::ALL {
        let m = Modulator::new(bw);
        for rec in bw.levels() {
            for (burst_ms, clicks, late_ok) in [(30, 0, false), (100, 0, false), (0, 20, false), (1000, 0, true)] {
                let frame = random_frame(&mut rng, bw.level(rec).frame_bytes() as usize);
                let tx = normalise(&m.transmission(rec, &[&frame], &mut |n| rng.below(n)));
                let mut x = vec![0.0; 24000];
                x.extend(&tx);
                let end = x.len();
                x.extend(vec![0.0; 384000]);
                let tones: Vec<(f64, f64)> = (6..60)
                    .map(|k| (k as f64 * 50.0, rng.below(1000) as f64 / 1000.0 * std::f64::consts::TAU))
                    .collect();
                let g = 0.12 / (tones.len() as f64 / 2.0).sqrt();
                let noise = |i: usize| {
                    let t = i as f64 / 48000.0;
                    g * tones.iter().map(|&(f, ph)| (std::f64::consts::TAU * f * t + ph).sin()).sum::<f64>()
                };
                for i in 0..burst_ms * 48 {
                    x[end + i] += noise(i);
                }
                for k in 0..clicks {
                    let at = end + k * 48000 / clicks;
                    for i in 0..96 {
                        x[at + i] += noise(i);
                    }
                }
                let x: Vec<f64> = x.iter().map(|v| v + 0.002 * rng.gauss()).collect();
                let mut rx = Receiver::new(bw, &[rec], 1, None);
                let mut txs = Vec::new();
                for (i, b) in x.chunks(480).enumerate() {
                    for e in rx.feed(b) {
                        if let Event::Tx(t) = e {
                            txs.push((t.ok(), ((i + 1) * 480).saturating_sub(end)));
                        }
                    }
                }
                let ok = txs.len() == 1 && txs[0].0 == [true] && (late_ok || txs[0].1 < 24000);
                if !ok {
                    fails.push((bw, rec, burst_ms, clicks, txs));
                }
            }
        }
    }
    assert!(fails.is_empty(), "{fails:?}");
}

/// The constellation display's FSK bands stay flat while the signal's strength changes
/// across the frame (fading, the radio's AGC), as VARA's do: a clean symbol is drawn at
/// +1 or -1 however strong it arrived.
#[test]
fn fsk_bands_do_not_follow_the_signal_strength() {
    use xara_phy::hf::rx::Shape;
    let mut rng = Rng::new(11);
    let mut checked = 0;
    for bw in Bandwidth::ALL {
        let m = Modulator::new(bw);
        for rec in bw.levels().filter(|&r| bw.level(r).is_fsk()) {
            let frame = random_frame(&mut rng, bw.level(rec).frame_bytes() as usize);
            let x = burst(&mut rng, &m, rec, &[&frame], 0.002);
            // Strong at the ends, a fifth as strong in the middle.
            let n = x.len() as f64;
            let x: Vec<f64> =
                x.iter().enumerate().map(|(i, v)| v * (0.2 + 0.8 * (2.0 * i as f64 / n - 1.0).abs())).collect();
            let mut rx = Receiver::new(bw, &[rec], 1, None);
            let f = run(&mut rx, &x)
                .into_iter()
                .find_map(|e| match e {
                    Event::Frame(f) if f.frame.ok => Some(f.frame),
                    _ => None,
                })
                .unwrap_or_else(|| panic!("{bw:?} {rec:?} should decode"));
            assert_eq!(f.shape, Shape::Bands);
            let depth = |lo: f32, hi: f32| {
                let v: Vec<f32> = f.points.iter().filter(|[x, _]| (lo..hi).contains(x)).map(|[_, y]| y.abs()).collect();
                v.iter().sum::<f32>() / v.len().max(1) as f32
            };
            let (ends, middle) = ((depth(-1.0, -0.7) + depth(0.7, 1.0)) / 2.0, depth(-0.15, 0.15));
            assert!(ends > 0.8 && (ends - middle).abs() < 0.1, "{bw:?} {rec:?}: ends {ends}, middle {middle}");
            checked += 1;
        }
    }
    assert!(checked > 0, "no FSK levels");
}

/// Through moderate noise a clean FSK frame still fills the display's box, as VARA's does:
/// the noise in the losing tone, which would hold every point short of the edge, is
/// allowed for.
#[test]
fn fsk_bands_fill_the_box_through_noise() {
    let mut rng = Rng::new(5);
    let bw = Bandwidth::Hz500;
    let m = Modulator::new(bw);
    let rec = bw.levels().find(|&r| bw.level(r).is_fsk()).expect("an FSK level");
    let frame = random_frame(&mut rng, bw.level(rec).frame_bytes() as usize);
    let x = burst(&mut rng, &m, rec, &[&frame], 0.7);
    let mut rx = Receiver::new(bw, &[rec], 1, None);
    let f = run(&mut rx, &x)
        .into_iter()
        .find_map(|e| match e {
            Event::Frame(f) if f.frame.ok => Some(f.frame),
            _ => None,
        })
        .expect("should decode");
    let mut y: Vec<f32> = f.points.iter().map(|[_, y]| y.abs()).collect();
    y.sort_by(f32::total_cmp);
    let (median, edge) = (y[y.len() / 2], y.iter().filter(|&&v| v >= 0.95).count() * 100 / y.len());
    assert!(median > 0.97 && edge > 70, "median {median}, {edge}% at the edge");
}

/// After an announcement the search starts where it ends. A false sync before that point
/// once held the search off past the announced frame's start.
#[test]
fn nothing_before_the_start_given_is_searched() {
    let mut rng = Rng::new(12);
    let bw = Bandwidth::Hz500;
    let rec = Record::new(2).unwrap();
    let m = Modulator::new(bw);
    let frames = [0, 1].map(|_| random_frame(&mut rng, bw.level(rec).frame_bytes() as usize));
    let [a, b] = [&frames[0], &frames[1]].map(|f| burst(&mut rng, &m, rec, &[f], 0.002));
    for (from, want) in [(i64::MIN, &frames[..]), (a.len() as i64, &frames[1..])] {
        let mut rx = Receiver::new(bw, &[], 1, None);
        rx.confirm_end = false;
        run(&mut rx, &a);
        rx.expect_from(&[rec], Some(1), from);
        assert_eq!(decoded(&run(&mut rx, &b)), want, "from {from}");
    }
}

/// Another station's frame, as strong as the broadcast wanted, starting just before it:
/// the search found the other frame first, which failed to decode, and held off a frame's
/// length, past the start of the frame wanted. On 2026-12-14 (7.105 MHz) VARA read
/// broadcasts Skipwave lost under another link's frames. With `retry_failed` the search
/// starts again after the failed frame, and the frame wanted is read once.
#[test]
fn a_frame_just_before_the_one_wanted_does_not_hide_it() {
    let bw = Bandwidth::Hz500;
    let m = Modulator::new(bw);
    let mut fails = Vec::new();
    for rec in [1, 2, 4].map(|n| Record::new(n).unwrap()) {
        for d in [-0.15, -0.05] {
            let mut rng = Rng::new(31);
            for trial in 0..4 {
                let n = bw.level(rec).frame_bytes() as usize;
                let want = random_frame(&mut rng, n);
                let mut other = random_frame(&mut rng, n);
                other[n - 1] ^= 0x5a; // another link's frame: it does not decode here
                let a = normalise(&m.transmission(rec, &[&want], &mut |k| rng.below(k)));
                let b = normalise(&m.transmission(rec, &[&other], &mut |k| rng.below(k)));
                let a0 = 96000usize;
                let b0 = (a0 as f64 + d * 48000.0) as usize;
                let mut x = vec![0.0; a0 + a.len().max(b.len()) + 96000];
                for (i, v) in a.iter().enumerate() {
                    x[a0 + i] += v;
                }
                for (i, v) in b.iter().enumerate() {
                    x[b0 + i] += v;
                }
                for v in &mut x {
                    *v += 0.01 * rng.gauss();
                }
                let mut rx = Receiver::new(bw, &[], 1, None);
                rx.confirm_end = false;
                rx.retry_failed = true;
                let head = a0 - 4800;
                let mut ev = run(&mut rx, &x[..head]);
                rx.expect_from(&[rec], Some(1), head as i64);
                ev.extend(run(&mut rx, &x[head..]));
                let got = decoded(&ev);
                if got != [want.clone()] {
                    fails.push((rec, d, trial, got.len()));
                }
            }
        }
    }
    assert!(fails.is_empty(), "{fails:?}");
}

#[test]
fn a_short_burst_from_another_station_does_not_sink_a_frame() {
    // KC4AP's broadcast on 12-15: about 3/4 s of another station's signal, 15 dB above it, came
    // in on top of the last part of the frame. VARA read it; the burst, taken for this frame,
    // used to flood the decoder with confident wrong bits.
    let bw = Bandwidth::Hz500;
    let m = Modulator::new(bw);
    let mut fails = Vec::new();
    for rec in [1, 2].map(|n| Record::new(n).unwrap()) {
        let mut rng = Rng::new(41);
        for trial in 0..4 {
            let n = bw.level(rec).frame_bytes() as usize;
            let want = random_frame(&mut rng, n);
            let other = random_frame(&mut rng, n);
            let a = normalise(&m.transmission(rec, &[&want], &mut |k| rng.below(k)));
            let b = normalise(&m.transmission(rec, &[&other], &mut |k| rng.below(k)));
            let a0 = 96000usize;
            let mut x = vec![0.0; a0 + a.len() + 96000];
            for (i, v) in a.iter().enumerate() {
                x[a0 + i] += v;
            }
            // 0.75 s of the other station, 15 dB up, three quarters of the way through.
            let b0 = a0 + a.len() * 3 / 4 - 18000;
            for (i, v) in b[48000..48000 + 36000].iter().enumerate() {
                x[b0 + i] += v * 10f64.powf(15.0 / 20.0);
            }
            // About -9 dB S/N in 2500 Hz, -15 on VARA's scale: an easy read but for the burst.
            for v in &mut x {
                *v += 1.1 * rng.gauss();
            }
            let mut rx = Receiver::new(bw, &[], 1, None);
            rx.confirm_end = false;
            rx.retry_failed = true;
            let head = a0 - 4800;
            let mut ev = run(&mut rx, &x[..head]);
            rx.expect_from(&[rec], Some(1), head as i64);
            ev.extend(run(&mut rx, &x[head..]));
            if decoded(&ev) != [want.clone()] {
                fails.push((rec.get(), trial));
            }
        }
    }
    // Every one of these failed before; a burst on the frame's pilots can still pull its
    // timing off, so a few may.
    assert!(fails.len() <= 2, "{fails:?}");
}

#[test]
fn a_short_burst_from_another_station_does_not_sink_a_psk_or_ofdm_frame() {
    // The same on the PSK and OFDM levels, which are read again without the burst when the
    // first read fails. Levels 500/9, 500/11 and up and 2300/12 and up have too little
    // redundancy to lose that much of a frame, so they are not here.
    let mut fails = Vec::new();
    let mut unmarked = Vec::new();
    for (bw, records) in [(Bandwidth::Hz500, 4..=8), (Bandwidth::Hz2300, 5..=11)] {
        let m = Modulator::new(bw);
        for rec in records.map(|n| Record::new(n).unwrap()) {
            let mut rng = Rng::new(43);
            for trial in 0..2 {
                let n = bw.level(rec).frame_bytes() as usize;
                let want = random_frame(&mut rng, n);
                let other = random_frame(&mut rng, n);
                let a = normalise(&m.transmission(rec, &[&want], &mut |k| rng.below(k)));
                let b = normalise(&m.transmission(rec, &[&other], &mut |k| rng.below(k)));
                let a0 = 48000usize;
                let mut x = vec![0.0; a0 + a.len() + 48000];
                for (i, v) in a.iter().enumerate() {
                    x[a0 + i] += v;
                }
                let b0 = a0 + a.len() * 3 / 4 - 18000;
                for (i, v) in b[24000..24000 + 36000].iter().enumerate() {
                    x[b0 + i] += v * 10f64.powf(15.0 / 20.0);
                }
                // 6 dB above what the level needs; the frame is 0.12 strong (normalise).
                let snr = f64::from(bw.level(rec).snr_thr_db) + 6.0;
                let sigma = 0.12 * (10f64.powf(-snr / 10.0) * 24000.0 / 2500.0).sqrt();
                for v in &mut x {
                    *v += sigma * rng.gauss();
                }
                let mut rx = Receiver::new(bw, &[], 1, None);
                rx.confirm_end = false;
                let head = a0 - 4800;
                let mut ev = run(&mut rx, &x[..head]);
                rx.expect_from(&[rec], Some(1), head as i64);
                ev.extend(run(&mut rx, &x[head..]));
                if decoded(&ev) != [want.clone()] {
                    fails.push((bw, rec, trial));
                } else if !ev.iter().any(|e| matches!(e, Event::Frame(f) if f.frame.ok && f.frame.second_look)) {
                    // Every one of these needs the second look, and the log says when it saved one.
                    unmarked.push((bw, rec, trial));
                }
            }
        }
    }
    // Without the second read all 24 fail.
    assert!(fails.len() <= 2, "{fails:?}");
    assert!(unmarked.is_empty(), "read but not marked as a second look: {unmarked:?}");
}

/// A receiver that reads whichever station is next (the station's for broadcasts heard
/// without their announcement) must not keep one station's frequency offset for the next.
/// A link receiver keeps it, since the next transmission is the partner's again.
#[test]
fn an_offset_is_kept_only_where_the_next_frame_is_the_same_station() {
    let mut rng = Rng::new(31);
    let bw = Bandwidth::Hz500;
    let m = Modulator::new(bw);
    let rec = bw.levels().next().unwrap();
    let frame = random_frame(&mut rng, bw.level(rec).frame_bytes() as usize);
    let x = shift(&burst(&mut rng, &m, rec, &[&frame], 0.002), 8.0);
    for carry in [true, false] {
        let mut rx = Receiver::new(bw, &[rec], 1, None);
        rx.carry_afc = carry;
        let ev = run(&mut rx, &x);
        assert!(decoded(&ev).contains(&frame), "carry {carry}: not read");
        if carry {
            assert!(rx.afc_hz > 4.0, "carry: afc {} for 8 Hz", rx.afc_hz);
        } else {
            assert_eq!(rx.afc_hz, 0.0);
        }
    }
}

/// Another station only a little stronger over the last 40% of a frame, as with the beacons of
/// VP9NM, K0RVW and three more on 2026-12-20 to 22: too weak for the burst weighting to set
/// aside, too long for the code to ride out. The second look reads it.
#[test]
fn a_long_overlap_by_a_slightly_stronger_station_does_not_sink_a_frame() {
    let bw = Bandwidth::Hz500;
    let m = Modulator::new(bw);
    let (mut fails, mut second) = (Vec::new(), 0);
    for rec in [1, 2].map(|n| Record::new(n).unwrap()) {
        let mut rng = Rng::new(47);
        for trial in 0..6 {
            let n = bw.level(rec).frame_bytes() as usize;
            let want = random_frame(&mut rng, n);
            let other = random_frame(&mut rng, n);
            let a = normalise(&m.transmission(rec, &[&want], &mut |k| rng.below(k)));
            let b = normalise(&m.transmission(rec, &[&other], &mut |k| rng.below(k)));
            let a0 = 96000usize;
            let mut x = vec![0.0; a0 + a.len() + 96000];
            for (i, v) in a.iter().enumerate() {
                x[a0 + i] += v;
            }
            let b0 = a0 + a.len() * 3 / 5;
            for (i, v) in b[24000..24000 + a.len() * 2 / 5].iter().enumerate() {
                x[b0 + i] += v * 10f64.powf(7.0 / 20.0);
            }
            for v in &mut x {
                *v += 0.3 * rng.gauss();
            }
            let mut rx = Receiver::new(bw, &[], 1, None);
            rx.confirm_end = false;
            rx.retry_failed = true;
            let head = a0 - 4800;
            let mut ev = run(&mut rx, &x[..head]);
            rx.expect_from(&[rec], Some(1), head as i64);
            ev.extend(run(&mut rx, &x[head..]));
            if decoded(&ev) != [want.clone()] {
                fails.push((rec.get(), trial));
            }
            second += ev.iter().filter(|e| matches!(e, Event::Frame(f) if f.frame.ok && f.frame.second_look)).count();
        }
    }
    eprintln!("fails {fails:?}, second looks {second}");
    assert!(fails.len() <= 1, "{fails:?}");
    assert!(second >= 6, "only {second} needed the second look");
}

/// A weak control frame is heard about as often whatever its exact frequency. The whole-bin
/// search loses many that fall between two of its steps (KG9B's announcement, 2026-12-24).
#[test]
fn a_fine_search_hears_weak_control_frames_between_the_bins() {
    use xara_phy::call::call_hash;
    use xara_phy::hf::ctrl::{Codebook, Fmt, Role, leadin_grids, leadin_symbols, synth};
    use xara_phy::hf::rx::ctrl::{HB_HZ, rx_entries};
    const TRIALS: usize = 40;
    // -14.6 dB in 2500 Hz.
    const NOISE: f64 = 2.0;
    let bw = Bandwidth::Hz500;
    let cb = Codebook::new(call_hash(b"N1CALL"), [call_hash(b"N2CALL"), 0, 0, 0, 0], Role::Caller, bw);
    let entries: Vec<_> = rx_entries(&cb, 0).into_iter().filter(|e| e.fmt == Fmt::F0 && e.code == 12).collect();
    let lead = &leadin_grids()[Fmt::F0.index()][..leadin_symbols(Fmt::F0, 12, 0) as usize];
    let mut x = vec![0.0; 24000];
    x.extend(normalise(&synth(lead, cb.rx(Fmt::F0, 12))));
    x.extend(vec![0.0; 24000]);
    let heard = |fine: bool, hz: f64| {
        let clean = shift(&x, hz);
        let mut rng = Rng::new(61);
        (0..TRIALS)
            .filter(|_| {
                let x: Vec<f64> = clean.iter().map(|v| v + NOISE * rng.gauss()).collect();
                let mut rx = Receiver::new(bw, &[], 1, None);
                rx.fine_ctrl = fine;
                rx.set_ctrl_entries(Some(&entries));
                run(&mut rx, &x).iter().any(|e| matches!(e, Event::Ctrl(c) if (c.afc_hz - hz).abs() < 8.0))
            })
            .count()
    };
    let (on, between) = (heard(false, 0.0), heard(false, HB_HZ / 2.0));
    let (fine_on, fine_between) = (heard(true, 0.0), heard(true, HB_HZ / 2.0));
    eprintln!("whole bins: {on} on, {between} between; fine: {fine_on} on, {fine_between} between, of {TRIALS}");
    assert!(between < TRIALS / 2, "too strong a signal to test anything: {between}");
    assert!(fine_on >= on && fine_between >= TRIALS * 7 / 10, "{fine_on} on, {fine_between} between");
}

/// A frame at the limit is tried again around the place its pilots gave: a few hertz off is
/// enough to sink it there.
#[test]
fn weak_frames_are_tried_around_where_they_were_found() {
    let bw = Bandwidth::Hz500;
    let m = Modulator::new(bw);
    let rec = Record::new(2).unwrap();
    let mut rng = Rng::new(71);
    let (mut read, mut second) = (0, 0);
    for _ in 0..60 {
        let frame = random_frame(&mut rng, bw.level(rec).frame_bytes() as usize);
        let x = burst(&mut rng, &m, rec, &[&frame], 0.0);
        let x: Vec<f64> = x.iter().map(|v| v + 1.6 * rng.gauss()).collect();
        let mut rx = Receiver::new(bw, &[rec], 1, None);
        for e in run(&mut rx, &x) {
            if let Event::Frame(f) = e {
                assert!(!f.frame.ok || f.frame.bytes == frame, "a frame that was never sent");
                read += usize::from(f.frame.ok);
                second += usize::from(f.frame.ok && f.frame.second_look);
            }
        }
    }
    eprintln!("read {read} of 60, {second} on another try");
    assert!(read >= 38 && second >= 9, "{read} read, {second} on another try");
}

/// `x`, a slow frame's transmission, with `wrong` of its 24 pilots sent on another tone.
fn spoil_pilots(m: &Modulator, rec: Record, x: &mut [f64], wrong: usize) {
    let l = m.bw.level(rec);
    let Waveform::Fsk { symbols, sps, first, last, step } = l.waveform else { panic!("not a slow level") };
    let other = &m.tables[rec.index()].other;
    let (rows, len) = (symbols as usize - 1, 16 * sps as usize);
    let pairs = &other[rows + 24..];
    let level = x.iter().fold(0.0, |a: f64, v| a.max(v.abs()));
    for i in (0..rows).filter(|&i| pairs[2 * i] != 0).take(wrong) {
        let tone = u32::from(other[i]) + step * ((u32::from(pairs[2 * i + 1]) + 3) % 8) - first;
        let bin = first + tone % (last - first + 1);
        let at = (l.lead_in() as usize + i) * len;
        for (n, v) in x[at..at + len].iter_mut().enumerate() {
            *v = level * (std::f64::consts::TAU * f64::from(bin) * n as f64 / len as f64).sin();
        }
    }
}

#[test]
fn an_announced_frame_with_few_pilots_left_is_read() {
    // KB3PCY's beacon on 2026-12-23, which VARA read: 13 of its pilots came in on their tone,
    // one too few for it to be tried, and it would have decoded.
    let bw = Bandwidth::Hz500;
    let m = Modulator::new(bw);
    for rec in [1, 2, 3].map(|n| Record::new(n).unwrap()) {
        for (weak_frames, wrong, reads) in [(false, 10, true), (false, 12, false), (true, 12, true), (true, 13, false)]
        {
            let mut rng = Rng::new(53);
            let want = random_frame(&mut rng, bw.level(rec).frame_bytes() as usize);
            let mut tx = m.transmission(rec, &[&want], &mut |n| rng.below(n));
            spoil_pilots(&m, rec, &mut tx, wrong);
            let mut x = vec![0.0; 24000];
            x.extend(normalise(&tx));
            x.extend(vec![0.0; 24000]);
            for v in &mut x {
                *v += 0.01 * rng.gauss();
            }
            let mut rx = Receiver::new(bw, &[rec], 1, None);
            rx.confirm_end = false;
            rx.retry_failed = true;
            rx.weak_frames = weak_frames;
            let got = decoded(&run(&mut rx, &x));
            let expected = if reads { vec![want] } else { Vec::new() };
            assert!(got == expected, "{rec:?} weak_frames {weak_frames}, {wrong} pilots wrong: {} read", got.len());
        }
    }
}

/// An announced frame that lies half a bin from the nominal frequency is read about as often as
/// one that lies on it, though its pilots are split between two bins.
#[test]
fn an_announced_weak_frame_between_two_bins_is_read() {
    const TRIALS: usize = 60;
    let bw = Bandwidth::Hz500;
    let m = Modulator::new(bw);
    let rec = Record::new(1).unwrap();
    let read = |hz: f64| {
        let mut rng = Rng::new(83);
        (0..TRIALS)
            .filter(|_| {
                let frame = random_frame(&mut rng, bw.level(rec).frame_bytes() as usize);
                let x = shift(&burst(&mut rng, &m, rec, &[&frame], 0.0), hz);
                let x: Vec<f64> = x.iter().map(|v| v + NOISE * rng.gauss()).collect();
                let mut rx = Receiver::new(bw, &[rec], 1, None);
                rx.confirm_end = false;
                rx.retry_failed = true;
                rx.weak_frames = true;
                decoded(&run(&mut rx, &x)).contains(&frame)
            })
            .count()
    };
    const NOISE: f64 = 2.4;
    let (on, between) = (read(0.0), read(3000.0 / 128.0 / 2.0));
    eprintln!("{on} on a bin, {between} between two, of {TRIALS}");
    assert!(on < TRIALS, "too strong a signal to test anything");
    assert!(between + 6 >= on, "{on} on a bin, {between} between two");
}
