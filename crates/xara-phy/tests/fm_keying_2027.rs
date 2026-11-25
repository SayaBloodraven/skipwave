//! Audio loopback under the FM 2027 keying (the waveform VARA FM 4.4.1 uses
//! from 2027). The tables come from the user's own VARA FM installation and
//! are never part of this repository, so these tests only run when
//! `XARA_FM_KEYING_DIR` points at one:
//!
//!     XARA_FM_KEYING_DIR="/path/to/VARA FM" cargo test -p xara-phy --test fm_keying_2027
//!
//! Setting `XARA_KEYING_NAME=some-name` instead runs the same tests under an
//! FM named keying generated on the spot (see `xara-keygen`), with no files.
//!
//! They prove that xara talks to itself with the user's tables. They do not
//! prove compatibility with VARA FM.
//!
//! `cross_keying` checks that the two keyings are really different on air. It
//! is driven by `XARA_KEYING_XFER` (a scratch directory) and
//! `XARA_KEYING_ROLE` (`tx`, `rx-ok` or `rx-fail`), run once per process so
//! one process can transmit under one keying and another receive under the
//! other.

mod common;

use common::Rng;
use std::path::{Path, PathBuf};
use std::sync::OnceLock;
use xara_phy::call::call_hash;
use xara_phy::dat::fm_tables;
use xara_phy::fm::code::tables;
use xara_phy::fm::ctrl::{Codebook, Side, frame_audio};
use xara_phy::fm::frame::{Trailer, build_data};
use xara_phy::fm::level::{FmBandwidth, Record};
use xara_phy::fm::rx::receiver::{Event, Receiver};
use xara_phy::fm::tx::{Modulator, TxOptions};
use xara_phy::fm::{Keying, install_keying, keying_2027};

const BOTH: [FmBandwidth; 2] = [FmBandwidth::Narrow, FmBandwidth::Wide];

/// Install a keying once per test process, before anything else touches the
/// FM tables: the user's VARA FM files (`XARA_FM_KEYING_DIR`), or a named
/// keying generated on the spot (`XARA_KEYING_NAME`). Returns false when
/// neither is set, and the process stays on the keying used up to VARA FM 4.3.9.
fn keyed() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| {
        let k = match (std::env::var_os("XARA_FM_KEYING_DIR"), std::env::var("XARA_KEYING_NAME")) {
            (Some(dir), _) => Keying::load(Path::new(&dir)).expect("load keying"),
            (None, Ok(name)) => Keying::generate(&name),
            (None, Err(_)) => return false,
        };
        install_keying(k).expect("install keying");
        true
    })
}

fn rec(i: usize) -> Record {
    Record::from_index(i).unwrap()
}

fn payload(rng: &mut Rng, record: usize, bw: FmBandwidth) -> Vec<u8> {
    let len = bw.level(rec(record)).frame_bytes();
    let data = rng.bytes(len - 10);
    build_data(rec(record), len, &data, false, 3, false, Trailer { lead_report: 5, level: 0, chain_snr: None })
}

fn data_audio(rng: &mut Rng, m: &Modulator, record: usize, key: u32, frame: &[u8]) -> Vec<f64> {
    let mut x = vec![0.0; 12000];
    let opt = TxOptions { drive_db: -5.0, pre_signal: false };
    x.extend(m.transmission(rec(record), key, &[frame], 2, opt, &mut |n| rng.below(n)));
    x.extend(vec![0.0; 9000]);
    x.iter().map(|v| v + 0.002 * rng.gauss()).collect()
}

fn ctrl_audio(rng: &mut Rng, cb: &Codebook, code: u32) -> Vec<f64> {
    let mut x = vec![0.0; 12000];
    x.extend(frame_audio(cb, code, 28, -5.0));
    x.extend(vec![0.0; 9000]);
    x.iter().map(|v| v + 0.01 * rng.gauss()).collect()
}

fn run(rx: &mut Receiver, x: &[f64]) -> Vec<Event> {
    let mut ev: Vec<Event> = x.chunks(480).flat_map(|b| rx.feed(b)).collect();
    ev.extend(rx.flush());
    ev
}

fn frames(ev: &[Event]) -> Vec<Vec<u8>> {
    ev.iter().filter_map(|e| if let Event::Frame(f) = e { f.ok.then(|| f.bytes.clone()) } else { None }).collect()
}

fn heard(bw: FmBandwidth, cb: &Codebook, x: &[f64]) -> Vec<u32> {
    let mut rx = Receiver::new(bw, cb.key_d, &[], 1);
    rx.set_ctrl(Side::Source, Some(cb.clone()), &(1..=24).collect::<Vec<_>>());
    run(&mut rx, x).iter().filter_map(|e| if let Event::Ctrl(c) = e { Some(c.det.code) } else { None }).collect()
}

#[test]
fn user_tables_are_in_use() {
    if !keyed() {
        return;
    }
    assert!(keying_2027());
    for bw in BOTH {
        let (user, generated) = (tables(bw), fm_tables(bw));
        assert_eq!(user.len(), generated.len());
        for (i, (u, g)) in user.iter().zip(&generated).enumerate() {
            assert_eq!((u.chan.len(), u.turbo.len(), u.other.len()), (g.chan.len(), g.turbo.len(), g.other.len()));
            assert_ne!(u.chan, g.chan, "{bw:?} record {i}: channel interleaver is still the generated one");
        }
    }
}

#[test]
fn every_record_loops_back() {
    if !keyed() {
        return;
    }
    let key = call_hash(b"N1CALL");
    let mut rng = Rng::new(2027);
    let mut fails = Vec::new();
    for bw in BOTH {
        let m = Modulator::new(bw);
        for r in (1..=bw.num_levels()).chain([14, 15, 16]) {
            let frame = payload(&mut rng, r, bw);
            let x = data_audio(&mut rng, &m, r, key, &frame);
            let mut rx = Receiver::new(bw, key, &[rec(r)], 1);
            if frames(&run(&mut rx, &x)) != [frame] {
                fails.push((bw, r));
            }
        }
    }
    assert!(fails.is_empty(), "{fails:?}");
}

#[test]
fn control_codes_loop_back() {
    if !keyed() {
        return;
    }
    let mut rng = Rng::new(2029);
    let cb = Codebook::for_link(b"N0CALL", b"N1CALL");
    for bw in BOTH {
        for code in [1, 4, 7, 14, 22, 23, 24] {
            assert_eq!(heard(bw, &cb, &ctrl_audio(&mut rng, &cb, code)), [code], "{bw:?} code {code}");
        }
    }
}

const XFER_RECORDS: [usize; 3] = [1, 5, 11];
const XFER_CODE: u32 = 23;

fn xfer_path(dir: &Path, bw: FmBandwidth, what: &str) -> PathBuf {
    dir.join(format!("fm-{bw:?}-{what}.f64"))
}

fn put(p: &Path, x: &[f64]) {
    std::fs::write(p, x.iter().flat_map(|v| v.to_le_bytes()).collect::<Vec<u8>>()).unwrap();
}

fn get(p: &Path) -> Vec<f64> {
    let b = std::fs::read(p).unwrap_or_else(|e| panic!("{}: {e}", p.display()));
    b.chunks_exact(8).map(|c| f64::from_le_bytes(c.try_into().unwrap())).collect()
}

#[test]
fn cross_keying() {
    let (Some(dir), Ok(role)) = (std::env::var_os("XARA_KEYING_XFER"), std::env::var("XARA_KEYING_ROLE")) else {
        return;
    };
    let dir = PathBuf::from(dir);
    eprintln!("cross_keying: role {role}, 2027 keying {}", if keyed() { "on" } else { "off" });
    let key = call_hash(b"N1CALL");
    let cb = Codebook::for_link(b"N0CALL", b"N1CALL");
    for bw in BOTH {
        // The frames depend only on this seed, so both processes agree on them.
        let mut rng = Rng::new(bw as u64 + 40);
        let m = Modulator::new(bw);
        for r in XFER_RECORDS {
            let frame = payload(&mut rng, r, bw);
            let p = xfer_path(&dir, bw, &format!("L{r}"));
            match role.as_str() {
                "tx" => put(&p, &data_audio(&mut Rng::new(99), &m, r, key, &frame)),
                "rx-ok" | "rx-fail" => {
                    let mut rx = Receiver::new(bw, key, &[rec(r)], 1);
                    let got = frames(&run(&mut rx, &get(&p)));
                    match role.as_str() {
                        "rx-ok" => assert_eq!(got, [frame], "{bw:?} L{r}"),
                        _ => assert!(got.is_empty(), "{bw:?} L{r} decoded across keyings"),
                    }
                }
                r => panic!("unknown XARA_KEYING_ROLE {r}"),
            }
        }
        let p = xfer_path(&dir, bw, "ctrl");
        match role.as_str() {
            "tx" => put(&p, &ctrl_audio(&mut Rng::new(98), &cb, XFER_CODE)),
            "rx-ok" => assert_eq!(heard(bw, &cb, &get(&p)), [XFER_CODE], "{bw:?} ctrl"),
            _ => assert!(heard(bw, &cb, &get(&p)).is_empty(), "{bw:?} ctrl heard across keyings"),
        }
    }
}
