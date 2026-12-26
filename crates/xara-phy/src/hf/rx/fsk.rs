use super::receiver::{Ctx, Decoded, Detection, Hint};
use super::{FS3, rot, snr};
use crate::decode::FrameDecoder;
use crate::demap::energy_llrs;
use crate::dsp::{Hold, Track, Window, argmax, median};
use crate::hf::fsk::{GRAY, Grid};
use crate::hf::level::{Bandwidth, FSK_PILOTS, Level, Record};
use num_complex::Complex64;
use rustfft::{Fft, FftPlanner};
use std::sync::Arc;

const HOP: i64 = 4;
/// How many of a frame's 24 pilots must come in on their tone for it to be taken for one.
const MIN_HITS: usize = 14;
/// How many are enough where a frame has been announced (`Receiver::weak_frames`), when it
/// also decodes. A frame that lies between two bins loses pilots in both: KB3PCY's beacon,
/// 2026-12-23 14:02Z, had 13 in the bin tried and decoded with room to spare. Plain noise
/// reaches 12 every half minute or so, too often to hand such a frame on undecoded.
const WEAK_HITS: usize = 12;
const FRACTIONS: [f64; 7] = [-0.375, -0.25, -0.125, 0.0, 0.125, 0.25, 0.375];
/// Where a frame that did not decode is tried again, around the place its pilots gave. The
/// steps are close at first: KC0TAF's beacon, 2026-12-25 16:00Z, which VARA read, decoded only
/// 1 to 3 samples before that place.
const NEAR_SAMPLES: [i64; 9] = [0, 2, -2, 4, -4, 6, -6, 12, -12];
const NEAR_BINS: [f64; 5] = [0.0, 0.125, -0.125, 0.25, -0.25];

pub(crate) struct FskEngine {
    pub record: Record,
    l: &'static Level,
    grid: Grid,
    sps: usize,
    nrow: usize,
    tones: usize,
    pub span: i64,
    hop_rows: i64,
    binhz: f64,
    base: Vec<u16>,
    is_pilot: Vec<bool>,
    pilot_rows: Vec<usize>,
    pilot_bins: Vec<usize>,
    pilot_tones: Vec<Vec<usize>>,
    fft: Arc<dyn Fft<f64>>,
    win: Window,
    energy: Track<Vec<f64>>,
    /// The same, every bin half a bin higher: a frame that lies between two bins has its
    /// pilots whole here. Kept only where weak frames are looked for.
    energy_half: Track<Vec<f64>>,
    pub(crate) stft_next: i64,
    pub(crate) search_next: i64,
    hold: Hold<i64>,
    weak: Hold<i64>,
    half: Hold<i64>,
}

impl FskEngine {
    pub fn new(bw: Bandwidth, record: Record, other: &[u16]) -> Self {
        let l = bw.level(record);
        let grid = Grid::of(l);
        let (sps, nrow, tones) = (grid.sps as usize, grid.symbols - 1, 1usize << l.bps);
        let bin = |b: u16, t: u32| grid.bin(b, t) as usize;
        let base = other[..nrow].to_vec();
        let pairs = &other[nrow + FSK_PILOTS as usize..];
        let is_pilot: Vec<bool> = (0..nrow).map(|i| pairs[2 * i] != 0).collect();
        let pval: Vec<u16> = (0..nrow).map(|i| pairs[2 * i + 1]).collect();
        let pilot_rows: Vec<usize> = (0..nrow).filter(|&i| is_pilot[i]).collect();
        let pilot_bins = pilot_rows.iter().map(|&i| bin(base[i], u32::from(pval[i]))).collect();
        let pilot_tones = pilot_rows.iter().map(|&i| (0..tones as u32).map(|t| bin(base[i], t)).collect()).collect();
        let hop_rows = sps as i64 / HOP;
        Self {
            record,
            l,
            grid,
            sps,
            nrow,
            tones,
            span: (nrow * sps) as i64,
            hop_rows,
            binhz: FS3 / sps as f64,
            base,
            is_pilot,
            pilot_rows,
            pilot_bins,
            pilot_tones,
            fft: FftPlanner::new().plan_fft_forward(sps),
            win: Window::new(sps),
            energy: Track::new(nrow * hop_rows as usize + 64 * hop_rows as usize),
            energy_half: Track::new(nrow * hop_rows as usize + 64 * hop_rows as usize),
            stft_next: 0,
            search_next: 0,
            hold: Hold::new(4, (nrow as i64 - 2) * hop_rows),
            weak: Hold::new(hop_rows, hop_rows),
            half: Hold::new(hop_rows, hop_rows),
        }
    }

    pub fn start_at(&mut self, start: i64) {
        self.stft_next = start.div_euclid(HOP);
        self.search_next = self.stft_next;
    }

    /// The frame found at `t` did not decode: search again from a symbol after it, rather
    /// than hold off for the frame's length.
    pub fn release(&mut self, t: i64) {
        let j = t.div_euclid(HOP) + self.hop_rows;
        self.hold.reopen(j);
        self.search_next = self.search_next.min(j).max(self.energy.base);
    }

    fn power(&self, seg: &mut [Complex64]) -> Vec<f64> {
        self.fft.process(seg);
        seg.iter().map(|v| v.norm_sqr()).collect()
    }

    fn stft(&mut self, buf: &Track<Complex64>, half: bool) {
        let j_hi = (buf.end() - self.sps as i64).div_euclid(HOP);
        if j_hi < self.stft_next {
            return;
        }
        self.stft_next = self.stft_next.max((buf.base + HOP - 1).div_euclid(HOP));
        let mut rows = |up: f64| -> Vec<Vec<f64>> {
            (self.stft_next..=j_hi)
                .map(|j| self.win.tuned_up(buf, j * HOP, self.sps, up).iter().map(|v| v.norm_sqr()).collect())
                .collect()
        };
        self.energy.append(self.stft_next, rows(0.0));
        if half {
            self.energy_half.append(self.stft_next, rows(0.5));
        }
        self.stft_next = j_hi + 1;
    }

    fn metric(&self, energy: &Track<Vec<f64>>, j: i64, d: i64) -> (f64, usize) {
        let clip = |k: usize| (k as i64 + d).clamp(0, self.sps as i64 - 1) as usize;
        let (mut pe, mut ce, mut hits) = (0.0, 0.0, 0);
        for (n, &i) in self.pilot_rows.iter().enumerate() {
            let row = energy.at(j + i as i64 * self.hop_rows);
            let p = row[clip(self.pilot_bins[n])];
            let mut cmax = f64::NEG_INFINITY;
            for &k in &self.pilot_tones[n] {
                let v = row[clip(k)];
                ce += v;
                cmax = cmax.max(v);
            }
            pe += p;
            if p >= cmax && p > 1e-9 {
                hits += 1;
            }
        }
        (pe / (ce + 1e-30), hits)
    }

    pub fn step(&mut self, ctx: &Ctx) -> Vec<Detection> {
        self.stft(ctx.buf, ctx.weak);
        let need = (self.nrow as i64 - 1) * self.hop_rows;
        let c_hi = self.energy.end() - 1 - need;
        let lo = self.search_next.max(self.energy.base);
        let dmax = ((ctx.search_hz / self.binhz).ceil() as i64).max(1);
        let mut out = Vec::new();
        if c_hi < lo {
            return out;
        }
        for j in lo..=c_hi {
            let mut best: Option<(f64, i64)> = None;
            let mut weak: Option<(f64, i64)> = None;
            for d in -dmax..=dmax {
                let (frac, hits) = self.metric(&self.energy, j, d);
                let kept = if hits >= MIN_HITS { &mut best } else { &mut weak };
                if hits >= WEAK_HITS && kept.is_none_or(|b| frac > b.0) {
                    *kept = Some((frac, d));
                }
            }
            if let Some((j, _, d)) = self.hold.offer(j, best.filter(|b| b.0 > 0.0)) {
                out.push(Detection { record: self.record, t: j * HOP, hint: Hint::Fsk(d) });
            }
            // Kept apart from the search above, so that nothing it would find is held off. It
            // waits a symbol, for a place found above to be read first: the flank of a good
            // frame, a bin or a few milliseconds off, can decode too, its offset read wrong.
            if let Some((j, _, d)) = self.weak.offer(j, weak.filter(|_| ctx.weak)) {
                out.push(Detection { record: self.record, t: j * HOP, hint: Hint::FskWeak(2 * d) });
            }
            // And between the bins. `energy_half` starts where weak frames were first looked for.
            let mut half: Option<(f64, i64)> = None;
            if ctx.weak && j >= self.energy_half.base {
                for d in -dmax..dmax {
                    let (frac, hits) = self.metric(&self.energy_half, j, d);
                    if hits >= WEAK_HITS && half.is_none_or(|b| frac > b.0) {
                        half = Some((frac, d));
                    }
                }
            }
            if let Some((j, _, d)) = self.half.offer(j, half) {
                out.push(Detection { record: self.record, t: j * HOP, hint: Hint::FskWeak(2 * d + 1) });
            }
        }
        self.search_next = c_hi + 1;
        out
    }

    fn rows_at(&self, buf: &Track<Complex64>, t: i64, shift_hz: f64) -> Vec<Vec<f64>> {
        let mut seg = buf.get(t, t + self.span);
        if shift_hz != 0.0 {
            for (v, r) in seg.iter_mut().zip(rot(t, self.span as usize, shift_hz)) {
                *v *= r;
            }
        }
        seg.chunks_mut(self.sps).map(|c| self.power(c)).collect()
    }

    fn pilot_frac(&self, rows: &[Vec<f64>]) -> f64 {
        let mut pe = 0.0;
        let mut ce = 0.0;
        for (n, &i) in self.pilot_rows.iter().enumerate() {
            pe += rows[i][self.pilot_bins[n]];
            ce += self.pilot_tones[n].iter().map(|&k| rows[i][k]).sum::<f64>();
        }
        pe / (ce + 1e-30)
    }

    fn tone(&self, row: usize, t: u32) -> usize {
        self.grid.bin(self.base[row], t) as usize
    }

    fn demap(&self, rows: &[Vec<f64>]) -> Vec<f64> {
        let below: Vec<f64> = rows.iter().flat_map(|r| r[..self.grid.first as usize].iter().copied()).collect();
        let noise = median(&below) + 1e-12;
        let mut llr = Vec::with_capacity(self.l.n() as usize);
        let mut m = vec![0.0; self.tones];
        // Each symbol's strongest tone, to tell a burst from another station from the frame.
        let peak = |r: usize| (0..self.tones).map(|v| rows[r][self.tone(r, GRAY[v])]).fold(0.0, f64::max);
        let peaks: Vec<f64> = (0..rows.len()).filter(|&r| !self.is_pilot[r]).map(peak).collect();
        let typical = if peaks.is_empty() { 0.0 } else { median(&peaks) };
        let weight: Vec<f64> = (0..rows.len()).map(|r| burst_weight(peak(r), typical)).collect();
        for (r, row) in rows.iter().enumerate() {
            if self.is_pilot[r] {
                continue;
            }
            let edge = r.saturating_sub(BURST_EDGE)..(r + BURST_EDGE + 1).min(rows.len());
            let w = weight[edge].iter().copied().fold(1.0, f64::min);
            for (v, mv) in m.iter_mut().enumerate() {
                *mv = w * row[self.tone(r, GRAY[v])] / (noise * 10.0);
            }
            energy_llrs(&m, self.l.bps, &mut llr);
        }
        llr
    }

    /// For a second look at a frame that did not decode: every symbol gets the same say
    /// however strong it came in, its tones taken as shares of its total. Another station on
    /// top of part of the frame, too weak or too long for `burst_weight` to set aside, puts
    /// energy in many of a symbol's tones at once: by share such a symbol says little, where
    /// by strength it outvoted the clean ones. Five beacons VARA read were lost that way on
    /// 40 m between 2026-12-20 and 22 (VP9NM, K8SRR, N9PMI, N9XG, K0RVW). Not used for the
    /// first look, as under fading the strong symbols are the ones to trust.
    fn demap_shares(&self, rows: &[Vec<f64>]) -> Vec<f64> {
        let mut llr = Vec::with_capacity(self.l.n() as usize);
        for (r, row) in rows.iter().enumerate().filter(|(r, _)| !self.is_pilot[*r]) {
            let mut m: Vec<f64> = (0..self.tones).map(|v| row[self.tone(r, GRAY[v])]).collect();
            let total = m.iter().sum::<f64>() + 1e-30;
            m.iter_mut().for_each(|v| *v /= total);
            energy_llrs(&m, self.l.bps, &mut llr);
        }
        llr
    }

    /// For the constellation display: each bit's strongest "0" tone against its strongest
    /// "1" tone, as a share of the two: +1 or -1 for a clean symbol however strong the
    /// signal, nearer 0 the more noise there is. The noise in the losing tone holds even a
    /// clean symbol short of +-1, so the frame is scaled out by what its average symbol
    /// loses that way, as VARA's display fills its box; by at most `FILL`, so that noise
    /// stays a cloud and is not stretched into bands.
    fn shown(&self, rows: &[Vec<f64>]) -> Vec<f64> {
        const FILL: f64 = 1.5;
        let mut pairs = Vec::new();
        for (r, row) in rows.iter().enumerate().filter(|(r, _)| !self.is_pilot[*r]) {
            let m: Vec<f64> = (0..self.tones).map(|v| row[self.tone(r, GRAY[v])]).collect();
            for k in 0..self.l.bps {
                let sh = self.l.bps - 1 - k;
                let best = |bit| {
                    m.iter().enumerate().filter(|(i, _)| (i >> sh) & 1 == bit).map(|(_, &e)| e).fold(0.0, f64::max)
                };
                pairs.push((best(0), best(1)));
            }
        }
        let n = pairs.len().max(1) as f64;
        let won = pairs.iter().map(|&(a, b)| a.max(b)).sum::<f64>() / n;
        let lost = pairs.iter().map(|&(a, b)| a.min(b)).sum::<f64>() / n;
        let typical = if won + lost > 0.0 { (won - lost) / (won + lost) } else { 0.0 };
        let scale = if typical > 0.0 { (1.0 / typical).min(FILL) } else { FILL };
        pairs
            .iter()
            .filter(|&&(a, b)| a + b > 0.0)
            .map(|&(a, b)| ((a - b) / (a + b) * scale).clamp(-1.0, 1.0))
            .collect()
    }

    pub fn raw_snr(&self, rows: &[Vec<f64>]) -> f64 {
        let ratios: Vec<f64> = self
            .pilot_rows
            .iter()
            .enumerate()
            .map(|(n, &i)| {
                let p = rows[i][self.pilot_bins[n]];
                let other =
                    (self.pilot_tones[n].iter().map(|&k| rows[i][k]).sum::<f64>() - p) / (self.tones - 1) as f64;
                if other > 0.0 { p / other } else { 0.0 }
            })
            .collect();
        10.0 * snr::lg(median(&ratios)) + 10.0 * snr::lg(64.0 / self.sps as f64) - snr::FSK_K_DB
    }

    /// Reads the frame found at `t0`, `d` bins from the nominal frequency.
    pub fn decode(&self, buf: &Track<Complex64>, dec: &FrameDecoder, t0: i64, d: f64, index: usize) -> Option<Decoded> {
        let refine = HOP;
        if t0 + self.span + refine > buf.end() || t0 - refine < buf.base {
            return None;
        }
        let sh0 = d * self.binhz;
        let ts: Vec<i64> = (t0 - refine + 1..t0 + refine).collect();
        let vals: Vec<f64> = ts.iter().map(|&t| self.pilot_frac(&self.rows_at(buf, t, sh0))).collect();
        let t = ts[argmax(&vals)];
        let (mut metric, mut sh) = (f64::NEG_INFINITY, sh0);
        for f in FRACTIONS {
            let s = sh0 + f * self.binhz;
            let v = self.pilot_frac(&self.rows_at(buf, t, s));
            if v > metric || (v == metric && s > sh) {
                (metric, sh) = (v, s);
            }
        }
        let rows = self.rows_at(buf, t, sh);
        let llr = self.demap(&rows);
        let mut out = dec.decode(self.record, &llr);
        let mut second_look = false;
        if !out.ok {
            let again = dec.decode(self.record, &self.demap_shares(&rows));
            if again.ok {
                out = again;
                second_look = true;
            }
        }
        let (mut t, mut sh, mut rows) = (t, sh, rows);
        if !out.ok {
            // The pilots of a weak frame, or of one under another station, put it a little off
            // where it is, and near the limit that alone sinks it: one beacon read at 1 of 13
            // tunings 1 to 3 Hz apart. So the places around are tried too.
            let near = NEAR_SAMPLES.iter().flat_map(|&a| NEAR_BINS.map(|b| (a, b))).skip(1);
            for (dt, df) in near {
                let (t2, sh2) = (t + dt, sh + df * self.binhz);
                if t2 < buf.base || t2 + self.span > buf.end() {
                    continue;
                }
                let r2 = self.rows_at(buf, t2, sh2);
                let mut again = dec.decode(self.record, &self.demap(&r2));
                if !again.ok {
                    again = dec.decode(self.record, &self.demap_shares(&r2));
                }
                if again.ok {
                    (out, second_look, t, sh, rows) = (again, true, t2, sh2, r2);
                    break;
                }
            }
        }
        let raw = self.raw_snr(&rows);
        let norm = |r: f64| snr::normalise(r, self.l);
        let sv: f64 =
            [-2, -1, 1].iter().map(|&dd| norm(self.raw_snr(&self.rows_at(buf, t + dd, sh)))).sum::<f64>() + norm(raw);
        Some(Decoded {
            record: self.record,
            index,
            t,
            t_end: t + self.span,
            ok: out.ok,
            bytes: out.bytes,
            raw_snr_db: raw,
            snr_db: norm(raw),
            snr_avg_db: Some(sv / 4.0),
            afc_res: sh,
            iterations: out.iterations,
            metric,
            points: super::band_points(&self.shown(&rows)),
            shape: super::Shape::Bands,
            second_look,
        })
    }
}

/// How far above the frame's typical symbol (9 dB) a symbol may come in before it is taken for
/// another station's signal on top of this one, a link's acknowledgement say, rather than this
/// frame. A burst like that read as this frame floods the decoder with confident wrong bits
/// and sinks a frame the rest of which is fine (KC4AP's broadcast on 12-15, which VARA read).
/// HF fading (Rayleigh) all but never lifts a symbol that far above the frame's median.
const BURST: f64 = 8.0;
/// How steeply a symbol above BURST loses its say: (BURST typical / e)^3, next to nothing for
/// a burst well above the frame, as if those symbols were missing.
const BURST_FALL: i32 = 3;
/// Symbols either side of a burst that share its weight: its rise and fall spill into them.
const BURST_EDGE: usize = 6;

/// The weight of a symbol whose strongest tone is `e` against the frame's typical `typical`.
fn burst_weight(e: f64, typical: f64) -> f64 {
    if typical <= 0.0 || e <= BURST * typical { 1.0 } else { (BURST * typical / e).powi(BURST_FALL) }
}
