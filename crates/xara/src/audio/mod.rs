#![cfg_attr(not(any(pulse, alsa, coreaudio, wasapi)), expect(dead_code))]

#[cfg(alsa)]
pub mod alsa;
#[cfg(asio)]
pub mod asio;
#[cfg(coreaudio)]
pub mod coreaudio;
#[cfg(coreaudio)]
mod coreaudio_ffi;
#[cfg(pulse)]
pub mod pulse;
#[cfg(pulse)]
mod pulse_ffi;
pub mod ratematch;
#[cfg(all(windows, feature = "trusdx"))]
compile_error!("the trusdx feature is not ported to Windows yet");
#[cfg(feature = "trusdx")]
pub mod trusdx;
pub mod txpath;
#[cfg(wasapi)]
pub mod wasapi;

#[cfg(not(any(pulse, alsa, coreaudio, wasapi, feature = "trusdx")))]
compile_error!(
    "skipwave needs an audio backend: enable the pulse or alsa feature, or build on macOS (CoreAudio) or Windows (WASAPI)"
);

use std::collections::VecDeque;
use std::io;
use std::time::{Duration, Instant};

use ratematch::{Queue, TxBuffer};

pub const RATE: u32 = 48000;
pub const BLOCK: usize = 480;
pub(crate) const IO_TIMEOUT: Duration = Duration::from_secs(1);
const BEHIND: usize = RATE as usize / 10;
const REPORT: Duration = Duration::from_secs(1);

pub type DeviceList = Vec<(String, String)>;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Path {
    pub capture: Option<usize>,
    pub keying: usize,
    pub out: usize,
    pub queue: bool,
}

fn capture_only() -> io::Error {
    io::Error::new(io::ErrorKind::Unsupported, "write to a capture-only audio device")
}

#[derive(Default)]
struct Report {
    seen: u64,
    at: Option<Instant>,
}

impl Report {
    fn due(&mut self, n: u64) -> bool {
        if n <= self.seen {
            return false;
        }
        self.seen = n;
        let due = self.at.is_none_or(|t| t.elapsed() >= REPORT);
        if due {
            self.at = Some(Instant::now());
        }
        due
    }
}

fn remaining(until: Instant, what: &str) -> io::Result<Duration> {
    until
        .checked_duration_since(Instant::now())
        .filter(|d| !d.is_zero())
        .ok_or_else(|| io::Error::new(io::ErrorKind::TimedOut, format!("{what}: timed out")))
}

pub trait Audio {
    fn read(&mut self, x: &mut [i16]) -> io::Result<()>;
    fn write(&mut self, x: &[i16]) -> io::Result<()>;
    fn queued(&mut self) -> io::Result<Option<Queue>>;
    fn backlog(&mut self) -> io::Result<Option<usize>>;
    fn path(&mut self) -> io::Result<Path>;
    fn ptt(&self) -> Option<Box<dyn crate::ptt::Ptt>> {
        None
    }
}

pub struct Behind {
    report: usize,
    start: Option<usize>,
    armed: bool,
}

impl Default for Behind {
    fn default() -> Self {
        Self::new()
    }
}

impl Behind {
    pub fn new() -> Self {
        Self { report: BEHIND, start: None, armed: false }
    }

    pub fn tick(&mut self, backlog: Option<usize>) {
        if let Some(n) = self.over(backlog) {
            say!(
                "audio: {} ms of capture waiting to be read (skipwave is falling behind real time: CPU overload?)",
                n * 1000 / RATE as usize
            );
        }
    }

    fn over(&mut self, backlog: Option<usize>) -> Option<usize> {
        let n = backlog?;
        let start = *self.start.get_or_insert(n);
        self.armed |= n < BEHIND || n >= start + BEHIND;
        if !self.armed || n < self.report {
            return None;
        }
        while self.report <= n {
            self.report *= 2;
        }
        Some(n)
    }
}

/// Capture history searched for a repeat: one second.
const FROZEN_HIST: usize = RATE as usize;
/// Blocks between searches: 100 ms.
const FROZEN_EVERY: usize = 10;
/// Searches in a row that find the audio repeating before it is reported: two seconds.
const FROZEN_RUNS: u32 = 20;
/// A block quieter than this, peak to peak, is silence: neither frozen nor live.
const FROZEN_QUIET: i32 = 64;

/// Notices capture audio that repeats itself exactly. A virtual cable whose source has
/// stopped (an SDR program's virtual audio no longer running) can hand over the last of its
/// buffer again and again; received audio, noise and all, never repeats sample for sample.
/// Silence is let be: an SDR program sends it while transmitting.
pub struct Frozen {
    hist: VecDeque<i16>,
    since: usize,
    run: u32,
    frozen: bool,
}

impl Default for Frozen {
    fn default() -> Self {
        Self::new()
    }
}

impl Frozen {
    pub fn new() -> Self {
        Self { hist: VecDeque::with_capacity(FROZEN_HIST + BLOCK), since: 0, run: 0, frozen: false }
    }

    /// Looks at the block just read; returns Some(true) when the capture has just been found
    /// repeating itself, Some(false) when it has just come back to life.
    pub fn tick(&mut self, x: &[i16]) -> Option<bool> {
        self.since += 1;
        let mut changed = None;
        if self.since >= FROZEN_EVERY {
            self.since = 0;
            if let Some(repeating) = self.repeats(x) {
                self.run = if repeating { self.run + 1 } else { 0 };
                let frozen = self.run >= FROZEN_RUNS;
                if frozen != self.frozen {
                    self.frozen = frozen;
                    changed = Some(frozen);
                }
            }
        }
        self.hist.extend(x);
        let over = self.hist.len().saturating_sub(FROZEN_HIST);
        self.hist.drain(..over);
        changed
    }

    /// Whether `x` appears, sample for sample, earlier in the history; None for silence.
    fn repeats(&mut self, x: &[i16]) -> Option<bool> {
        let (lo, hi) = x.iter().fold((i32::MAX, i32::MIN), |(l, h), &v| (l.min(v.into()), h.max(v.into())));
        if x.is_empty() || hi - lo < FROZEN_QUIET {
            return None;
        }
        let h = self.hist.make_contiguous();
        if h.len() < x.len() {
            return Some(false);
        }
        Some((0..=h.len() - x.len()).any(|p| h[p] == x[0] && h[p..p + x.len()] == *x))
    }
}

pub fn sample(v: i16) -> f64 {
    f64::from(v) / 32768.0
}

pub fn quantize(v: f64) -> i16 {
    (v * 32768.0).round().clamp(-32768.0, 32767.0) as i16
}

pub fn samples(d: Duration) -> usize {
    d.as_millis() as usize * (RATE / 1000) as usize
}

pub fn skip_backlog(io: &mut dyn Audio) -> io::Result<()> {
    let mut x = [0; BLOCK];
    for _ in 0..io.backlog()?.unwrap_or(0) / BLOCK {
        io.read(&mut x)?;
    }
    Ok(())
}

pub struct TxAudio {
    delay: VecDeque<f64>,
}

impl TxAudio {
    pub fn new(lead_samples: usize) -> Self {
        Self { delay: std::iter::repeat_n(0.0, lead_samples).collect() }
    }

    pub fn process(&mut self, out: &mut [f64], mute: bool) {
        if mute {
            out.fill(0.0);
            self.delay.iter_mut().for_each(|v| *v = 0.0);
        }
        if !self.delay.is_empty() {
            self.delay.extend(out.iter().copied());
            for o in out.iter_mut() {
                *o = self.delay.pop_front().unwrap();
            }
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Backend {
    Pulse,
    Alsa,
    CoreAudio,
    Wasapi,
    Asio,
    Trusdx,
}

impl Default for Backend {
    fn default() -> Self {
        if cfg!(coreaudio) {
            Self::CoreAudio
        } else if cfg!(wasapi) {
            Self::Wasapi
        } else if cfg!(pulse) {
            Self::Pulse
        } else {
            Self::Alsa
        }
    }
}

impl std::str::FromStr for Backend {
    type Err = String;

    fn from_str(s: &str) -> Result<Self, String> {
        let b = match s {
            "pulse" => Self::Pulse,
            "alsa" => Self::Alsa,
            "coreaudio" => Self::CoreAudio,
            "wasapi" => Self::Wasapi,
            "asio" => Self::Asio,
            "trusdx" => Self::Trusdx,
            _ => {
                let built: Vec<_> = Self::ALL.into_iter().filter(|b| b.built()).map(Self::name).collect();
                return Err(format!("--audio {s:?}: expected {}", crate::cli::either(&built)));
            }
        };
        if b.built() { Ok(b) } else { Err(format!("--audio {s}: {}", unbuilt_why(b))) }
    }
}

impl Backend {
    const ALL: [Self; 6] = [Self::Pulse, Self::Alsa, Self::CoreAudio, Self::Wasapi, Self::Asio, Self::Trusdx];

    pub fn built(self) -> bool {
        match self {
            Self::Pulse => cfg!(pulse),
            Self::Alsa => cfg!(alsa),
            Self::CoreAudio => cfg!(coreaudio),
            Self::Wasapi => cfg!(wasapi),
            Self::Asio => cfg!(asio),
            Self::Trusdx => cfg!(feature = "trusdx"),
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            Self::Pulse => "pulse",
            Self::Alsa => "alsa",
            Self::CoreAudio => "coreaudio",
            Self::Wasapi => "wasapi",
            Self::Asio => "asio",
            Self::Trusdx => "trusdx",
        }
    }
}

fn unbuilt_why(b: Backend) -> String {
    if b == Backend::CoreAudio {
        "coreaudio is only available on macOS".into()
    } else if b == Backend::Wasapi {
        "wasapi is only available on Windows".into()
    } else if b == Backend::Asio {
        "asio is only in Windows builds made with the asio feature".into()
    } else if cfg!(target_os = "macos") && b != Backend::Trusdx {
        format!("{} is not available on macOS", b.name())
    } else if cfg!(windows) && b != Backend::Trusdx {
        format!("{} is not available on Windows", b.name())
    } else {
        format!("skipwave was built without the {} feature", b.name())
    }
}

fn unbuilt(b: Backend) -> io::Error {
    io::Error::other(unbuilt_why(b))
}

#[cfg_attr(not(all(feature = "trusdx", any(pulse, alsa, coreaudio, wasapi))), expect(unused_variables))]
pub fn open(
    b: Backend,
    capture: &str,
    playback: &str,
    radio: bool,
    tx: TxBuffer,
    speaker: bool,
    tone: Option<u32>,
) -> io::Result<Box<dyn Audio>> {
    if tone.is_some() && !matches!(b, Backend::Wasapi) {
        return Err(io::Error::other(format!("--ptt tone: {b:?} audio cannot play it yet; Windows (WASAPI) can")));
    }
    match b {
        #[cfg(pulse)]
        Backend::Pulse => Ok(Box::new(pulse::PulseIo::open(capture, playback, radio, tx)?)),
        #[cfg(alsa)]
        Backend::Alsa => Ok(Box::new(alsa::AlsaIo::open(capture, playback, radio, tx)?)),
        #[cfg(coreaudio)]
        Backend::CoreAudio => Ok(Box::new(coreaudio::CoreAudioIo::open(capture, playback, radio, tx)?)),
        #[cfg(wasapi)]
        Backend::Wasapi => Ok(Box::new(wasapi::WasapiIo::open(capture, playback, radio, tx, tone)?)),
        #[cfg(asio)]
        Backend::Asio => Ok(Box::new(asio::AsioIo::open(capture, playback, radio, tx)?)),
        #[cfg(feature = "trusdx")]
        Backend::Trusdx => Ok(Box::new(trusdx::TrusdxIo::open(capture, playback, radio, speaker)?)),
        _ => Err(unbuilt(b)),
    }
}

#[cfg_attr(not(any(pulse, alsa, coreaudio, wasapi)), expect(unused_variables))]
pub fn check_playback(b: Backend, playback: &str, radio: bool) -> io::Result<()> {
    match b {
        #[cfg(pulse)]
        Backend::Pulse => pulse::check(playback, radio),
        #[cfg(alsa)]
        Backend::Alsa => alsa::resolve_playback(playback, radio).map(drop),
        #[cfg(coreaudio)]
        Backend::CoreAudio => coreaudio::check(playback, radio),
        #[cfg(wasapi)]
        Backend::Wasapi => wasapi::check(playback, radio),
        #[cfg(asio)]
        Backend::Asio => asio::check(playback, radio),
        #[cfg(feature = "trusdx")]
        Backend::Trusdx => trusdx::check(playback),
        _ => Err(unbuilt(b)),
    }
}

pub fn list(b: Backend) -> io::Result<(DeviceList, DeviceList)> {
    match b {
        #[cfg(pulse)]
        Backend::Pulse => pulse::list(),
        #[cfg(alsa)]
        Backend::Alsa => alsa::list(),
        #[cfg(coreaudio)]
        Backend::CoreAudio => coreaudio::list(),
        #[cfg(wasapi)]
        Backend::Wasapi => wasapi::list(),
        #[cfg(asio)]
        Backend::Asio => asio::list(),
        #[cfg(feature = "trusdx")]
        Backend::Trusdx => trusdx::list(),
        _ => Err(unbuilt(b)),
    }
}

pub fn open_capture(b: Backend, capture: &str) -> io::Result<Box<dyn Audio>> {
    match b {
        #[cfg(pulse)]
        Backend::Pulse => Ok(Box::new(pulse::PulseIo::open_capture(capture)?)),
        #[cfg(alsa)]
        Backend::Alsa => Ok(Box::new(alsa::AlsaIo::open_capture(capture)?)),
        #[cfg(coreaudio)]
        Backend::CoreAudio => Ok(Box::new(coreaudio::CoreAudioIo::open_capture(capture)?)),
        #[cfg(wasapi)]
        Backend::Wasapi => Ok(Box::new(wasapi::WasapiIo::open_capture(capture)?)),
        #[cfg(asio)]
        Backend::Asio => Ok(Box::new(asio::AsioIo::open_capture(capture)?)),
        #[cfg(feature = "trusdx")]
        Backend::Trusdx => Ok(Box::new(trusdx::TrusdxIo::open_capture(capture)?)),
        _ => Err(unbuilt(b)),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn noise(seed: &mut u64, n: usize) -> Vec<i16> {
        (0..n)
            .map(|_| {
                *seed = seed.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
                ((*seed >> 33) as i32 % 2000 - 1000) as i16
            })
            .collect()
    }

    /// Live audio is never taken for frozen, however long; a buffer played over and over
    /// (here 768 samples, which does not divide the block) is, within a few seconds, and
    /// the capture is live again once real audio returns. Silence counts as neither.
    #[test]
    fn frozen_capture_is_noticed_and_live_audio_is_not() {
        let mut seed = 1;
        let mut f = Frozen::new();
        for _ in 0..1000 {
            assert_eq!(f.tick(&noise(&mut seed, BLOCK)), None, "live noise is never frozen");
        }
        let stuck = noise(&mut seed, 768);
        let mut ring = stuck.iter().copied().cycle();
        let mut when = None;
        for i in 0..1000 {
            let x: Vec<i16> = (&mut ring).take(BLOCK).collect();
            if let Some(v) = f.tick(&x) {
                assert!(v);
                when = Some(i);
                break;
            }
        }
        let when = when.expect("a repeating buffer is noticed");
        assert!((180..=300).contains(&when), "noticed after {when} blocks (about 2 s)");
        for _ in 0..1000 {
            assert_eq!(f.tick(&[0; BLOCK]), None, "silence changes nothing");
        }
        let mut back = None;
        for i in 0..100 {
            if let Some(v) = f.tick(&noise(&mut seed, BLOCK)) {
                assert!(!v);
                back = Some(i);
                break;
            }
        }
        assert!(back.is_some_and(|i| i <= FROZEN_EVERY), "live again at the next search: {back:?}");
    }

    #[test]
    fn samples_convert_at_the_device_boundary() {
        for s in [i16::MIN, -1, 0, 1, 12345, i16::MAX] {
            assert_eq!(quantize(sample(s)), s);
        }
        assert_eq!((quantize(1.0), quantize(-1.0), quantize(4.0), quantize(-4.0)), (32767, -32768, 32767, -32768));
        assert_eq!((quantize(0.5 / 32768.0), quantize(-0.4 / 32768.0), quantize(f64::NAN)), (1, 0, 0));
        assert_eq!(sample(-32768), -1.0);
    }

    fn reports(ms: &[usize]) -> Vec<usize> {
        let (mut b, k) = (Behind::new(), RATE as usize / 1000);
        ms.iter().filter_map(|&m| b.over(Some(m * k))).map(|n| n / k).collect()
    }

    #[test]
    fn capture_backlog_reports_at_doubling_thresholds() {
        assert_eq!(reports(&[0, 10, 21, 99, 0]), Vec::<usize>::new());
        assert_eq!(
            reports(&[0, 100, 150, 199, 0, 100, 200, 390, 400, 0, 1000, 1500, 1600]),
            [100, 200, 400, 1000, 1600]
        );
        assert_eq!(reports(&[10, 180, 199]), [180]);
        let mut b = Behind::new();
        assert_eq!(
            (b.over(None), b.over(Some(0)), b.over(None), b.over(Some(BEHIND))),
            (None, None, None, Some(BEHIND))
        );
    }

    #[test]
    fn a_startup_backlog_is_ignored_until_it_drains_or_grows() {
        assert_eq!(reports(&[300, 250, 150, 100, 60, 0, 120]), [120]);
        assert_eq!(reports(&[300, 250, 150, 99, 100]), [100]);
        assert_eq!(reports(&[300, 320, 390, 400, 420, 800]), [400, 800]);
        assert_eq!(reports(&[2000, 1000, 500]), Vec::<usize>::new());
    }

    struct Backlogged {
        waiting: Option<usize>,
        reads: usize,
        drains: bool,
    }

    impl Audio for Backlogged {
        fn read(&mut self, _: &mut [i16]) -> io::Result<()> {
            self.reads += 1;
            if self.drains {
                self.waiting = self.waiting.map(|n| n - BLOCK);
            }
            Ok(())
        }

        fn write(&mut self, _: &[i16]) -> io::Result<()> {
            Ok(())
        }

        fn queued(&mut self) -> io::Result<Option<Queue>> {
            Ok(None)
        }

        fn backlog(&mut self) -> io::Result<Option<usize>> {
            Ok(self.waiting)
        }

        fn path(&mut self) -> io::Result<Path> {
            Ok(Path { queue: true, ..Path::default() })
        }
    }

    #[test]
    fn startup_capture_is_skipped_in_whole_blocks() {
        for (waiting, drains, reads, left) in [
            (None, true, 0, None),
            (Some(BLOCK - 1), true, 0, Some(BLOCK - 1)),
            (Some(14 * BLOCK + 100), true, 14, Some(100)),
            (Some(3 * BLOCK), false, 3, Some(3 * BLOCK)),
        ] {
            let mut io = Backlogged { waiting, reads: 0, drains };
            skip_backlog(&mut io).unwrap();
            assert_eq!((io.reads, io.waiting), (reads, left), "{waiting:?} {drains}");
        }
    }
}
