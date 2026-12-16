use crate::dsp::median;
use num_complex::Complex64;
use std::sync::{Arc, Mutex};

const CAND: usize = 4;

pub struct Demapper {
    cst: Vec<Complex64>,
    bps: u32,
    cand: Vec<[u8; CAND]>,
}

impl Demapper {
    fn new(cst: &[Complex64]) -> Self {
        let bps = cst.len().trailing_zeros();
        let mut cand = Vec::with_capacity(cst.len() * bps as usize);
        for h in 0..cst.len() {
            for b in 0..bps {
                let sh = bps - 1 - b;
                let mut c: Vec<usize> = (0..cst.len()).filter(|&j| ((j ^ h) >> sh) & 1 == 1).collect();
                c.sort_by(|&x, &y| (cst[x] - cst[h]).norm_sqr().total_cmp(&(cst[y] - cst[h]).norm_sqr()));
                cand.push(std::array::from_fn(|i| c[i.min(c.len() - 1)] as u8));
            }
        }
        Self { cst: cst.to_vec(), bps, cand }
    }

    pub fn nearest(&self, z: Complex64) -> (usize, f64) {
        let mut best = (0, f64::INFINITY);
        for (i, &c) in self.cst.iter().enumerate() {
            let d = (z - c).norm_sqr();
            if d < best.1 {
                best = (i, d);
            }
        }
        best
    }

    pub fn soft_bits(&self, z: &[Complex64], nvar: f64, w: Option<&[f64]>, out: &mut Vec<f64>) {
        let bps = self.bps as usize;
        for (i, &zi) in z.iter().enumerate() {
            let (h, dh) = self.nearest(zi);
            let s = w.map_or(1.0, |w| w[i]) / nvar;
            for (b, cand) in self.cand[h * bps..(h + 1) * bps].iter().enumerate() {
                let dalt = cand.iter().map(|&j| (zi - self.cst[j as usize]).norm_sqr()).fold(f64::INFINITY, f64::min);
                let v = (dalt - dh) * s;
                out.push(if (h >> (bps - 1 - b)) & 1 == 0 { v } else { -v });
            }
        }
    }
}

pub fn demapper(cst: &[Complex64]) -> Arc<Demapper> {
    static CACHE: Mutex<Vec<Arc<Demapper>>> = Mutex::new(Vec::new());
    let mut c = CACHE.lock().unwrap();
    if let Some(d) = c.iter().find(|d| d.cst == cst) {
        return d.clone();
    }
    let d = Arc::new(Demapper::new(cst));
    c.push(d.clone());
    d
}

pub fn soft_bits(z: &[Complex64], cst: &[Complex64], nvar: f64, out: &mut Vec<f64>) {
    if cst.len() > 2 * CAND {
        return demapper(cst).soft_bits(z, nvar, None, out);
    }
    let bps = cst.len().trailing_zeros();
    let mut d = vec![0.0; cst.len()];
    for &zi in z {
        for (dv, &c) in d.iter_mut().zip(cst) {
            *dv = -(zi - c).norm_sqr() / nvar;
        }
        energy_llrs(&d, bps, out);
    }
}

pub fn energy_llrs(m: &[f64], bps: u32, out: &mut Vec<f64>) {
    for k in 0..bps {
        let sh = bps - 1 - k;
        let (mut m0, mut m1) = (f64::NEG_INFINITY, f64::NEG_INFINITY);
        for (idx, &v) in m.iter().enumerate() {
            if (idx >> sh) & 1 == 0 {
                m0 = m0.max(v);
            } else {
                m1 = m1.max(v);
            }
        }
        out.push(m0 - m1);
    }
}

/// How far above a carrier's typical symbol (1.8 dB) a symbol may come in before it loses some
/// of its say in a second look at a frame. Low, as the second look costs nothing a fade-up
/// could lose: only a frame that has failed gets one.
const BURST: f64 = 1.5;
/// How steeply a symbol above BURST loses its say: (BURST typical / e)^3.
const BURST_FALL: i32 = 3;
/// Symbols (21 to 24 ms each) either side that a symbol's strength is averaged over.
const BURST_SMOOTH: usize = 1;
/// Symbols either side of a burst that share its weight: its rise and fall spill into them.
const BURST_EDGE: usize = 4;
/// What makes a second look worth taking: a stretch this many symbols long (0.3 s)...
const BURST_LEN: usize = 14;
/// ...this far (4 dB) above the typical one, all carriers together. Noise taken for a frame
/// never has one, so it gets no second chance at passing the CRC.
const BURST_RISE: f64 = 2.5;

/// The weights for a second look at a PSK or OFDM frame that did not decode, or None if no
/// part of it stands out. Another station's signal on top of part of a frame (a link's
/// acknowledgement, say) floods the decoder with strong wrong bits and sinks a frame the rest
/// of which is fine. Weighting it out of every frame costs frames under fading, where the
/// strongest symbols are often the frame's own best ones; so the frame is first read as it
/// is, and only one that fails is read again with its strong stretches all but left out.
///
/// `strength` is each symbol's power, by carrier, then time, as are the weights.
pub(crate) fn burst_weights(strength: &[Vec<f64>]) -> Option<Vec<Vec<f64>>> {
    let n = strength.first().map_or(0, Vec::len);
    if n < 2 * BURST_LEN {
        return None;
    }
    let total: Vec<f64> = (0..n).map(|i| strength.iter().map(|s| s[i]).sum()).collect();
    let runs: Vec<f64> = total.windows(BURST_LEN).map(|w| w.iter().sum()).collect();
    if runs.iter().copied().fold(0.0, f64::max) < BURST_RISE * median(&runs) {
        return None;
    }
    let near = |i: usize, r: usize| i.saturating_sub(r)..(i + r + 1).min(n);
    let weigh = |s: &Vec<f64>| {
        let smooth: Vec<f64> = (0..n)
            .map(|i| {
                let around = &s[near(i, BURST_SMOOTH)];
                around.iter().sum::<f64>() / around.len() as f64
            })
            .collect();
        let top = BURST * median(&smooth);
        let w: Vec<f64> = smooth.iter().map(|&e| if e <= top { 1.0 } else { (top / e).powi(BURST_FALL) }).collect();
        (0..n).map(|i| w[near(i, BURST_EDGE)].iter().copied().fold(1.0, f64::min)).collect()
    };
    Some(strength.iter().map(weigh).collect())
}

#[cfg(test)]
mod tests {
    use super::burst_weights;

    #[test]
    fn only_the_stretch_that_stands_out_loses_weight() {
        let mut s = vec![vec![1.0; 150]; 3];
        assert!(burst_weights(&s).is_none(), "a steady frame needs no second look");
        s[1][40] = 50.0;
        assert!(burst_weights(&s).is_none(), "one strong symbol is not a burst");
        for c in &mut s {
            c[60..90].fill(30.0);
        }
        let w = burst_weights(&s).unwrap();
        assert!(w.iter().all(|w| w[60..90].iter().all(|&w| w < 0.01)));
        assert!(w[0][..50].iter().chain(&w[0][100..]).all(|&w| w == 1.0));
    }
}
