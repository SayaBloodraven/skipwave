//! How much CPU the HF receiver takes: idle (noise only) and decoding frames at every level.
//! Not a pass/fail test; run with
//!     cargo test --release -p xara-phy --test rx_cost -- --ignored --nocapture
//! On a 7950X3D (2026-12-03): no link 0.1%; every level watched 3.8% (500), 12.6% (2300),
//! 15.1% (2750) of one core, the same with 1 or 32 decoder threads: the cost is the search.

mod common;

use std::time::Instant;

use common::{Rng, random_frame};
use xara_phy::hf::level::Bandwidth;
use xara_phy::hf::rx::receiver::{Event, Receiver};
use xara_phy::hf::tx::Modulator;

const FS: f64 = 48000.0;

fn feed(rx: &mut Receiver, x: &[f64]) -> (usize, f64) {
    let t = Instant::now();
    let mut ok = 0;
    for b in x.chunks(480) {
        ok += rx.feed(b).iter().filter(|e| matches!(e, Event::Frame(f) if f.frame.ok)).count();
    }
    ok += rx.flush().iter().filter(|e| matches!(e, Event::Frame(f) if f.frame.ok)).count();
    (ok, t.elapsed().as_secs_f64())
}

#[test]
#[ignore = "a measurement, not a test"]
fn receiver_cpu() {
    println!("\nload = seconds of work per second of audio");
    let mut rng = Rng::new(11);
    for bw in Bandwidth::ALL {
        let levels: Vec<_> = bw.levels().collect();
        // Idle: a minute of band noise
        let noise: Vec<f64> = (0..(60.0 * FS) as usize).map(|_| 0.05 * rng.gauss()).collect();
        let (_, t) = feed(&mut Receiver::idle(bw), &noise);
        println!("{:>5} Hz  modem with no link: {:5.1}% of one core", bw.hz(), 100.0 * t / 60.0);
        let mut rx = Receiver::new(bw, &levels, 1, None);
        let (_, t) = feed(&mut rx, &noise);
        println!(
            "{:>5} Hz  idle: {:5.1}% of one core (every level watched, as the monitor does)",
            bw.hz(),
            100.0 * t / 60.0
        );
        // Busy: each level's frame back to back, a second of quiet between, at a modest S/N
        let m = Modulator::new(bw);
        let mut x = Vec::new();
        for &rec in &levels {
            let f = random_frame(&mut rng, bw.level(rec).frame_bytes() as usize);
            x.extend(vec![0.0; 48000]);
            let tx = m.transmission(rec, &[&f], &mut |n| rng.below(n));
            let rms = (tx.iter().map(|v| v * v).sum::<f64>() / tx.len() as f64).sqrt();
            x.extend(tx.iter().map(|v| v / rms * 0.12));
        }
        x.extend(vec![0.0; 48000]);
        let x: Vec<f64> = x.iter().map(|v| v + 0.03 * rng.gauss()).collect();
        let mut rx = Receiver::new(bw, &levels, 1, None);
        let (ok, t) = feed(&mut rx, &x);
        let secs = x.len() as f64 / FS;
        println!(
            "{:>5} Hz  busy: {:5.1}% of one core   ({ok}/{} frames over {secs:.0} s of audio in {t:.2} s)",
            bw.hz(),
            100.0 * t / secs,
            levels.len()
        );
    }
}
