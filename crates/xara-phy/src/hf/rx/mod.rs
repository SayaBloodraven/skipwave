pub mod blind;
pub mod ctrl;
pub mod frontend;
pub mod fsk;
pub mod ofdm;
pub mod psk;
pub mod receiver;
pub mod snr;

use num_complex::Complex64;
use std::f64::consts::PI;

pub use crate::ofdm::FS;
pub const FS3: f64 = 3000.0;
pub const DEC: i64 = 16;

/// How a frame's points are drawn, as VARA draws them.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Shape {
    /// FSK: each symbol's soft value left to right through the frame, two bands.
    Bands,
    /// BPSK: two points, drawn on a diagonal.
    Pair,
    /// QPSK and up: I/Q points around a cross.
    #[default]
    Grid,
}

impl Shape {
    pub fn name(self) -> &'static str {
        match self {
            Shape::Bands => "bands",
            Shape::Pair => "pair",
            Shape::Grid => "grid",
        }
    }
}

/// Symbols of a frame kept for the constellation display, spread over the frame.
pub const POINTS: usize = 400;

/// Up to `POINTS` of `z` as constellation points, scaled so a clean symbol of a PSK
/// constellation lands at unit distance from the centre.
pub fn iq_points(z: &[Complex64]) -> Vec<[f32; 2]> {
    let rms = (z.iter().map(|v| v.norm_sqr()).sum::<f64>() / z.len().max(1) as f64).sqrt();
    if !(rms > 0.0 && rms.is_finite()) {
        return Vec::new();
    }
    spread(z.len()).map(|i| z[i] / rms).map(|v| [v.re as f32, v.im as f32]).collect()
}

/// For one bit per symbol (FSK, BPSK): each soft value against its place in the frame, which
/// draws two horizontal bands, as VARA does for its slow levels.
pub fn band_points(v: &[f64]) -> Vec<[f32; 2]> {
    let n = v.len();
    let m = v.iter().map(|x| x.abs()).sum::<f64>() / n.max(1) as f64;
    if !(m > 0.0 && m.is_finite()) {
        return Vec::new();
    }
    spread(n).map(|i| [(2.0 * (i as f64 + 0.5) / n as f64 - 1.0) as f32, (v[i] / m).clamp(-2.0, 2.0) as f32]).collect()
}

/// PSK symbols as VARA draws them: QPSK's four points one to a quadrant rather than on
/// the axes, where xara's constellation table puts them.
pub fn psk_points(z: &[Complex64], bps: u32) -> Vec<[f32; 2]> {
    if bps != 2 {
        return iq_points(z);
    }
    let r = Complex64::from_polar(1.0, PI / 4.0);
    iq_points(&z.iter().map(|v| v * r).collect::<Vec<_>>())
}

fn spread(n: usize) -> impl Iterator<Item = usize> {
    let k = n.min(POINTS);
    (0..k).map(move |j| j * n / k)
}

pub fn rot(n0: i64, n: usize, f_hz: f64) -> impl Iterator<Item = Complex64> {
    (0..n).map(move |k| Complex64::from_polar(1.0, -2.0 * PI * f_hz * (n0 + k as i64) as f64 / FS3))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn points_are_scaled_and_spread_over_the_frame() {
        let qpsk: Vec<Complex64> =
            (0..1000).map(|k| Complex64::from_polar(3.0, PI / 4.0 + PI / 2.0 * (k % 4) as f64)).collect();
        let p = iq_points(&qpsk);
        assert_eq!(p.len(), POINTS);
        assert!(p.iter().all(|[x, y]| (x.abs() - 0.707).abs() < 0.01 && (y.abs() - 0.707).abs() < 0.01), "{p:?}");
        let bits: Vec<f64> = (0..100).map(|k| if k % 3 == 0 { -5.0 } else { 5.0 }).collect();
        let b = band_points(&bits);
        assert_eq!(b.len(), 100);
        assert!(b.iter().all(|[x, y]| x.abs() < 1.0 && (y.abs() - 1.0).abs() < 1e-6));
        assert!(b.windows(2).all(|w| w[0][0] < w[1][0]), "left to right through the frame");
        assert!(iq_points(&[]).is_empty() && band_points(&[0.0; 4]).is_empty());
        let axes: Vec<Complex64> = (0..8).map(|k| Complex64::from_polar(1.0, PI / 2.0 * (k % 4) as f64)).collect();
        let q = psk_points(&axes, 2);
        assert!(q.iter().all(|[x, y]| (x.abs() - 0.707).abs() < 0.01 && (y.abs() - 0.707).abs() < 0.01), "{q:?}");
    }
}
