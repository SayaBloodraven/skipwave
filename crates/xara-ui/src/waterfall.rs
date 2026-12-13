use rustfft::num_complex::Complex32;
use rustfft::{Fft, FftPlanner};
use std::sync::Arc;

pub const RATE: f64 = 48_000.0;
pub const NFFT: usize = 8192;
pub const HOP: usize = 4096;
pub const BINS: usize = 512;
pub const WF_FLOOR_DB: f64 = -130.0;
pub const STEP_DB: f64 = 0.5;

pub struct Waterfall {
    fft: Arc<dyn Fft<f32>>,
    window: Vec<f32>,
    buf: Vec<f32>,
    work: Vec<Complex32>,
    group: usize,
}

fn group(span_hz: u32) -> usize {
    let want = (f64::from(span_hz) * NFFT as f64 / RATE).ceil() as usize;
    want.div_ceil(BINS).clamp(1, NFFT / 2 / BINS)
}

fn group_span(group: usize) -> f64 {
    (group * BINS) as f64 * RATE / NFFT as f64
}

pub(crate) fn span_for(span_hz: u32) -> f64 {
    group_span(group(span_hz))
}

impl Waterfall {
    pub fn new(span_hz: u32) -> Self {
        let window = (0..NFFT)
            .map(|i| (0.5 - 0.5 * (2.0 * std::f64::consts::PI * i as f64 / NFFT as f64).cos()) as f32)
            .collect();
        Self {
            fft: FftPlanner::new().plan_fft_forward(NFFT),
            window,
            buf: Vec::with_capacity(NFFT + HOP),
            work: vec![Complex32::default(); NFFT],
            group: group(span_hz),
        }
    }

    pub fn span_hz(&self) -> f64 {
        group_span(self.group)
    }

    pub fn rows_per_sec(&self) -> f64 {
        RATE / HOP as f64
    }

    pub fn reset(&mut self) {
        self.buf.clear();
    }

    pub fn feed(&mut self, x: &[f32], rows: &mut Vec<Vec<u8>>) {
        self.buf.extend_from_slice(x);
        while self.buf.len() >= NFFT {
            rows.push(self.row());
            self.buf.drain(..HOP);
        }
    }

    fn row(&mut self) -> Vec<u8> {
        for ((w, &x), &h) in self.work.iter_mut().zip(&self.buf).zip(&self.window) {
            *w = Complex32::new(x * h, 0.0);
        }
        self.fft.process(&mut self.work);
        let full_scale = (NFFT as f64 / 4.0).powi(2);
        self.work[..self.group * BINS]
            .chunks_exact(self.group)
            .map(|g| {
                let p = g.iter().map(|c| f64::from(c.norm_sqr())).sum::<f64>() / self.group as f64;
                let db = 10.0 * (p / full_scale).max(1e-30).log10();
                ((db - WF_FLOOR_DB) / STEP_DB).round().clamp(0.0, 255.0) as u8
            })
            .collect()
    }
}

/// Levels up to this (-110 dBFS a bin) are not a band's noise: the radio's filter, or the
/// radio muted, left nothing there.
const CUT: u8 = 40;
/// A filter's stopband is this far (30 dB) below what it passes.
const DEEP: u8 = 60;
/// Rows with nothing in them (35 s) after which they are taken for the new noise level, not
/// for a receiver muted while this station transmits.
const MUTED_ROWS: u32 = 400;

/// The noise level the waterfall's colours start from: the 20th percentile of a row, smoothed.
/// With a filter in the radio narrower than the waterfall most of a row is the stopband, and
/// the noise inside the filter, 60 dB above it, was drawn white like the strongest signal. So
/// only the bins the filter passes count.
#[derive(Default)]
pub struct Noise {
    level: Option<f64>,
    muted: u32,
}

impl Noise {
    pub fn next(&mut self, row: &[u8]) -> u8 {
        let mut v = row.to_vec();
        v.sort_unstable();
        let Some(&p20) = v.get(v.len() / 5) else { return 0 };
        let p95 = v[v.len() * 19 / 20];
        self.muted = if p95 <= CUT { self.muted.saturating_add(1) } else { 0 };
        if (1..MUTED_ROWS).contains(&self.muted) {
            return self.level.map_or(p20, |x| x.round() as u8);
        }
        let filtered = p20 <= CUT && p95 - p20 > DEEP;
        let now = f64::from(if filtered {
            let passed = &v[v.partition_point(|&x| x <= CUT.max(p95 - DEEP))..];
            passed[passed.len() / 5]
        } else {
            p20
        });
        let level = self.level.map_or(now, |x| {
            // A signal can fill the whole filter: follow it up slowly, so it isn't taken for noise.
            let a = if filtered && now > x { 0.005 } else { 0.05 };
            x + (now - x) * a
        });
        self.level = Some(level);
        level.round() as u8
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tone(hz: f64, amp: f64, n: usize) -> Vec<f32> {
        (0..n).map(|i| (amp * (2.0 * std::f64::consts::PI * hz * i as f64 / RATE).sin()) as f32).collect()
    }

    fn peak(r: &[u8]) -> (usize, u8) {
        r.iter().enumerate().fold((0, 0), |m, (i, &v)| if v > m.1 { (i, v) } else { m })
    }

    #[test]
    fn hf_span_and_tone() {
        let mut w = Waterfall::new(3000);
        assert_eq!((w.span_hz(), w.group), (3000.0, 1));
        let mut rows = Vec::new();
        for c in tone(1500.0, 0.5, 48_000).chunks(480) {
            w.feed(c, &mut rows);
        }
        assert_eq!(rows.len(), (48_000 - NFFT) / HOP + 1);
        let (bin, v) = peak(&rows[3]);
        assert_eq!((bin, rows[3].len()), (256, BINS));
        let db = WF_FLOOR_DB + f64::from(v) * STEP_DB;
        assert!((db + 6.02).abs() < 0.6, "{db}");
        assert!(rows[3][100] < 40);
    }

    #[test]
    fn fm_span_groups_bins() {
        let mut w = Waterfall::new(6000);
        assert_eq!((w.span_hz(), w.group), (6000.0, 2));
        let mut rows = Vec::new();
        w.feed(&tone(4500.0, 0.1, NFFT), &mut rows);
        assert_eq!(peak(&rows[0]).0, 384);
    }

    /// A row of `noise` with a ragged top, `cut` outside the bins `pass`.
    fn noisy(noise: u8, pass: std::ops::Range<usize>, cut: u8) -> Vec<u8> {
        (0..BINS).map(|i| if pass.contains(&i) { noise + (i * 7 % 20) as u8 } else { cut + (i % 8) as u8 }).collect()
    }

    #[test]
    fn noise_is_measured_inside_the_radios_filter() {
        // 1216-1775 Hz of 3000, as a ZeusSDR filter left it: noise at -70 dB, nothing beside it.
        let mut n = Noise::default();
        let narrow = noisy(120, 207..303, 0);
        assert!((120..=126).contains(&n.next(&narrow)));
        // A signal that fills the filter for 5 s stays well above the noise level...
        let signal = noisy(180, 207..303, 0);
        let up = (0..58).map(|_| n.next(&signal)).last().unwrap();
        assert!(up < 142, "{up}");
        // ...and the level is soon back once it ends.
        let down = (0..58).map(|_| n.next(&narrow)).last().unwrap();
        assert!(down <= 126, "{down}");
    }

    #[test]
    fn noise_without_a_filter_is_the_rows_20th_percentile() {
        let mut n = Noise::default();
        let mut row = noisy(100, 0..BINS, 0);
        row[200..290].fill(230); // a strong signal, 500 Hz wide
        let mut v = row.clone();
        v.sort_unstable();
        assert_eq!(n.next(&row), v[BINS / 5]);
    }

    #[test]
    fn noise_is_kept_while_the_receiver_is_muted() {
        let mut n = Noise::default();
        let level = n.next(&noisy(100, 0..BINS, 0));
        let muted = vec![0; BINS];
        assert!((0..300).all(|_| n.next(&muted) == level));
        let last = (0..400).map(|_| n.next(&muted)).last().unwrap();
        assert!(last < 5, "audio that stays this quiet is the new level: {last}");
        assert_eq!((Noise::default().next(&muted), Noise::default().next(&[])), (0, 0));
    }

    #[test]
    fn silence_and_reset() {
        let mut w = Waterfall::new(3000);
        let mut rows = Vec::new();
        w.feed(&vec![0.0; NFFT - 1], &mut rows);
        assert!(rows.is_empty());
        w.reset();
        w.feed(&[0.0], &mut rows);
        assert!(rows.is_empty());
        w.feed(&vec![0.0; NFFT], &mut rows);
        assert_eq!(rows, [vec![0u8; BINS]]);
    }
}
