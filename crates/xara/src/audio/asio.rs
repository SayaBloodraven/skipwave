//! ASIO (Windows, the `asio` feature): one ASIO driver for both capture and playback, on
//! channel 1, at 48 kHz, with the driver's own buffer size. An SDR program that talks ASIO
//! (ZeusSDR to VB-Audio Matrix's VASIO, say) and Skipwave on a second ASIO device reach each
//! other without a WDM virtual cable's buffering. Steinberg's ASIO SDK is used under GPLv3,
//! so a build with this feature is distributed under GPLv3.
//!
//! ASIO loads one driver per program, and most drivers serve one program at a time: the
//! device Skipwave opens should not be the one the SDR program already has. Listing the
//! devices only reads their names from the registry: no driver is loaded for it.

use std::collections::VecDeque;
use std::io;
use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

use asio_sys as sys;

use super::ratematch::{Queue, TxBuffer};
use super::{Audio, BLOCK, DeviceList, IO_TIMEOUT, Path, RATE, Report, capture_only, remaining};
use crate::lock;

const RX_LIMIT: usize = 2 * RATE as usize;
const SETUP: Duration = Duration::from_secs(5);

/// The sample formats ASIO drivers hand over (little-endian; the big-endian ones are for
/// machines Skipwave does not run on).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Format {
    I16,
    I24,
    I32,
    F32,
    F64,
}

impl Format {
    fn of(t: &sys::AsioSampleType) -> Option<Self> {
        use sys::AsioSampleType as T;
        Some(match t {
            T::ASIOSTInt16LSB => Self::I16,
            T::ASIOSTInt24LSB => Self::I24,
            T::ASIOSTInt32LSB => Self::I32,
            T::ASIOSTFloat32LSB => Self::F32,
            T::ASIOSTFloat64LSB => Self::F64,
            _ => return None,
        })
    }

    fn bytes(self) -> usize {
        match self {
            Self::I16 => 2,
            Self::I24 => 3,
            Self::I32 | Self::F32 => 4,
            Self::F64 => 8,
        }
    }

    /// Sample `i` of a channel's buffer, as 16 bits.
    fn get(self, b: &[u8], i: usize) -> i16 {
        let at = i * self.bytes();
        let f = |v: f64| super::quantize(v);
        match self {
            Self::I16 => i16::from_le_bytes([b[at], b[at + 1]]),
            Self::I24 => i16::from_le_bytes([b[at + 1], b[at + 2]]),
            Self::I32 => i16::from_le_bytes([b[at + 2], b[at + 3]]),
            Self::F32 => f(f64::from(f32::from_le_bytes(b[at..at + 4].try_into().unwrap()))),
            Self::F64 => f(f64::from_le_bytes(b[at..at + 8].try_into().unwrap())),
        }
    }

    /// Writes a 16-bit sample as sample `i` of a channel's buffer.
    fn put(self, b: &mut [u8], i: usize, v: i16) {
        let at = i * self.bytes();
        let [lo, hi] = v.to_le_bytes();
        match self {
            Self::I16 => b[at..at + 2].copy_from_slice(&[lo, hi]),
            Self::I24 => b[at..at + 3].copy_from_slice(&[0, lo, hi]),
            Self::I32 => b[at..at + 4].copy_from_slice(&[0, 0, lo, hi]),
            Self::F32 => b[at..at + 4].copy_from_slice(&(super::sample(v) as f32).to_le_bytes()),
            Self::F64 => b[at..at + 8].copy_from_slice(&super::sample(v).to_le_bytes()),
        }
    }
}

#[derive(Default)]
struct State {
    rx: VecDeque<i16>,
    tx: VecDeque<i16>,
    heard: bool,
    reading: bool,
    writing: bool,
    overruns: u64,
    underruns: u64,
}

struct Shared {
    state: Mutex<State>,
    moved: Condvar,
}

impl Shared {
    fn new() -> Self {
        let rx = VecDeque::with_capacity(RX_LIMIT + BLOCK);
        Self { state: Mutex::new(State { rx, ..State::default() }), moved: Condvar::new() }
    }

    fn wait<'a>(&self, st: MutexGuard<'a, State>, until: Instant, what: &str) -> io::Result<MutexGuard<'a, State>> {
        let left = remaining(until, what)?;
        Ok(self.moved.wait_timeout(st, left).unwrap_or_else(PoisonError::into_inner).0)
    }

    /// One driver cycle: `input` is channel 1's captured buffer (if capturing), `output` its
    /// buffer to fill (if playing).
    fn cycle(&self, fmt: (Format, Format), input: Option<&[u8]>, output: Option<&mut [u8]>, frames: usize) {
        let mut st = lock(&self.state);
        if let Some(b) = input {
            st.heard = true;
            st.rx.extend((0..frames).map(|i| fmt.0.get(b, i)));
            let over = st.rx.len().saturating_sub(RX_LIMIT);
            if over > 0 {
                st.rx.drain(..over);
                st.overruns += u64::from(st.reading);
            }
        }
        if let Some(b) = output {
            let n = st.tx.len().min(frames);
            for (i, v) in st.tx.drain(..n).enumerate() {
                fmt.1.put(b, i, v);
            }
            for i in n..frames {
                fmt.1.put(b, i, 0);
            }
            st.underruns += u64::from(n < frames && st.writing);
        }
        drop(st);
        self.moved.notify_all();
    }
}

fn on(what: &str, name: &str) -> impl Fn(sys::AsioError) -> io::Error {
    let at = format!("asio {what} {name:?}");
    move |e| io::Error::other(format!("{at}: {e}"))
}

/// The ASIO drivers installed, by name; read from the registry, none of them loaded.
fn names() -> Vec<String> {
    sys::Asio::new().driver_names()
}

pub fn list() -> io::Result<(DeviceList, DeviceList)> {
    let l: DeviceList = names().into_iter().map(|n| (n.clone(), format!("{n}, ASIO"))).collect();
    Ok((l.clone(), l))
}

/// Without radio mode Skipwave plays only into a virtual device; an ASIO driver does not
/// say whether it is one, so only VB-Audio's virtual ASIO devices are taken as virtual.
fn virtual_device(name: &str) -> bool {
    let n = name.to_ascii_lowercase();
    n.contains("vasio") || n.contains("virtual") || n.contains("vb-audio")
}

fn check_names(installed: &[String], capture: &str, playback: Option<&str>, radio: bool) -> io::Result<()> {
    let known = |n: &str| installed.iter().any(|i| i == n);
    if !known(capture) {
        return Err(io::Error::other(format!(
            "no ASIO device named {capture:?} (installed: {})",
            if installed.is_empty() { "none".to_string() } else { installed.join(", ") }
        )));
    }
    if let Some(p) = playback {
        if p != capture {
            return Err(io::Error::other(format!(
                "asio: capture {capture:?} and playback {p:?} must be the same device (ASIO opens one driver at a time)"
            )));
        }
        if !radio && !virtual_device(p) {
            return Err(io::Error::other(format!(
                "refusing playback to {p:?} without radio mode: not a virtual ASIO device such as VB-Audio's VASIO"
            )));
        }
    }
    Ok(())
}

pub fn check(playback: &str, radio: bool) -> io::Result<()> {
    check_names(&names(), playback, Some(playback), radio)
}

pub struct AsioIo {
    shared: Arc<Shared>,
    driver: sys::Driver,
    callback: Option<sys::CallbackId>,
    name: String,
    frames: usize,
    overruns: Report,
    play: Option<Play>,
}

struct Play {
    buf: TxBuffer,
    underruns: Report,
}

impl AsioIo {
    pub fn open(capture: &str, playback: &str, radio: bool, tx: TxBuffer) -> io::Result<Self> {
        check_names(&names(), capture, Some(playback), radio)?;
        Self::connect(capture, Some(tx))
    }

    pub fn open_capture(capture: &str) -> io::Result<Self> {
        check_names(&names(), capture, None, false)?;
        Self::connect(capture, None)
    }

    fn connect(name: &str, tx: Option<TxBuffer>) -> io::Result<Self> {
        let driver = sys::Asio::new()
            .load_driver(name)
            .map_err(|e| io::Error::other(format!("asio {name:?}: loading the driver: {e}")))?;
        let ch = driver.channels().map_err(on("device", name))?;
        if ch.ins < 1 || (tx.is_some() && ch.outs < 1) {
            return Err(io::Error::other(format!("asio {name:?}: {} inputs, {} outputs", ch.ins, ch.outs)));
        }
        let rate = driver.sample_rate().map_err(on("device", name))?;
        if (rate - f64::from(RATE)).abs() > 0.5 {
            if !driver.can_sample_rate(f64::from(RATE)).map_err(on("device", name))? {
                return Err(io::Error::other(format!("asio {name:?}: runs at {rate} Hz and cannot run at {RATE} Hz")));
            }
            driver.set_sample_rate(f64::from(RATE)).map_err(on("device", name))?;
            info!("asio {name:?}: sample rate set from {rate} to {RATE} Hz");
        }
        let in_fmt = driver.input_data_type().map_err(on("capture", name))?;
        let out_fmt = driver.output_data_type().map_err(on("playback", name))?;
        let fmt = match (Format::of(&in_fmt), Format::of(&out_fmt)) {
            (Some(i), Some(o)) => (i, o),
            _ => {
                return Err(io::Error::other(format!(
                    "asio {name:?}: unsupported sample format {in_fmt:?}/{out_fmt:?}"
                )));
            }
        };
        let streams = driver.prepare_input_stream(None, 1, None).map_err(on("capture", name))?;
        let streams = match tx {
            Some(_) => driver.prepare_output_stream(streams.input, 1, None).map_err(on("playback", name))?,
            None => streams,
        };
        let frames = streams.input.as_ref().map_or(0, |s| s.buffer_size as usize);
        info!(
            "asio {name:?}: {} inputs, {} outputs, using channel 1; buffer {frames} frames; formats {:?}/{:?}",
            ch.ins, ch.outs, fmt.0, fmt.1
        );
        let shared = Arc::new(Shared::new());
        let (sh, streams) = (shared.clone(), Mutex::new(streams));
        let callback = driver.add_callback(move |info: &sys::CallbackInfo| {
            let s = lock(&streams);
            let half = info.buffer_index as usize & 1;
            let channel = |st: &sys::AsioStream, f: Format| {
                let p = st.buffer_infos[0].buffers[half].cast::<u8>();
                // SAFETY: the driver hands each channel two halves of buffer_size samples of
                // its format; the half it names is ours until this callback returns.
                unsafe { std::slice::from_raw_parts_mut(p, st.buffer_size as usize * f.bytes()) }
            };
            let input = s.input.as_ref().map(|st| (&*channel(st, fmt.0), st.buffer_size as usize));
            let output = s.output.as_ref().map(|st| channel(st, fmt.1));
            let n = input.map_or_else(|| s.output.as_ref().map_or(0, |o| o.buffer_size as usize), |i| i.1);
            sh.cycle(fmt, input.map(|i| i.0), output, n);
        });
        let io = Self {
            shared,
            driver,
            callback: Some(callback),
            name: name.into(),
            frames,
            overruns: Report::default(),
            play: tx.map(|buf| Play { buf, underruns: Report::default() }),
        };
        io.driver.start().map_err(on("device", name))?;
        let until = Instant::now() + SETUP;
        let mut st = lock(&io.shared.state);
        while !st.heard {
            st = io.shared.wait(st, until, &format!("starting asio {name:?}"))?;
        }
        drop(st);
        Ok(io)
    }
}

impl Drop for AsioIo {
    fn drop(&mut self) {
        let _ = self.driver.stop();
        if let Some(id) = self.callback.take() {
            self.driver.remove_callback(id);
        }
        let _ = self.driver.dispose_buffers();
    }
}

impl Audio for AsioIo {
    fn read(&mut self, x: &mut [i16]) -> io::Result<()> {
        let (n, until) = (x.len(), Instant::now() + IO_TIMEOUT);
        let mut st = lock(&self.shared.state);
        st.reading = true;
        while st.rx.len() < n {
            st = self.shared.wait(st, until, "asio capture (no audio)")?;
        }
        for (v, s) in x.iter_mut().zip(st.rx.drain(..n)) {
            *v = s;
        }
        let overruns = st.overruns;
        drop(st);
        if self.overruns.due(overruns) {
            say!("asio capture {:?}: overrun, dropped audio ({overruns} so far)", self.name);
        }
        Ok(())
    }

    fn write(&mut self, x: &[i16]) -> io::Result<()> {
        let Some(play) = &self.play else { return Err(capture_only()) };
        let until = Instant::now() + IO_TIMEOUT;
        let mut st = lock(&self.shared.state);
        while st.tx.len() + x.len() > play.buf.capacity() {
            st = self.shared.wait(st, until, "asio playback (device not draining)")?;
        }
        st.tx.extend(x);
        st.writing = true;
        Ok(())
    }

    fn queued(&mut self) -> io::Result<Option<Queue>> {
        let frames = self.frames;
        let Some(play) = &mut self.play else { return Err(capture_only()) };
        let st = lock(&self.shared.state);
        // The driver plays one half of its buffer while the other is filled.
        let q = Queue { frames: st.tx.len() + 2 * frames, floor: 2 * frames, underruns: st.underruns };
        drop(st);
        if play.underruns.due(q.underruns) {
            say!("asio playback {:?}: underrun ({} so far)", self.name, q.underruns);
        }
        Ok(Some(q))
    }

    fn backlog(&mut self) -> io::Result<Option<usize>> {
        Ok(Some(lock(&self.shared.state).rx.len()))
    }

    fn path(&mut self) -> io::Result<Path> {
        let out = if self.play.is_some() { 2 * self.frames } else { 0 };
        Ok(Path { capture: Some(2 * self.frames), out, queue: true, ..Path::default() })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_format_carries_16_bit_samples_both_ways() {
        for f in [Format::I16, Format::I24, Format::I32, Format::F32, Format::F64] {
            let mut b = vec![0u8; 8 * f.bytes()];
            let v = [i16::MIN, -12345, -1, 0, 1, 300, 12345, i16::MAX];
            for (i, &s) in v.iter().enumerate() {
                f.put(&mut b, i, s);
            }
            let back: Vec<i16> = (0..v.len()).map(|i| f.get(&b, i)).collect();
            assert_eq!(back, v, "{f:?}");
        }
        // A 32-bit driver sample is read by its top 16 bits.
        let mut b = vec![0u8; 4];
        b.copy_from_slice(&0x1234_5678i32.to_le_bytes());
        assert_eq!(Format::I32.get(&b, 0), 0x1234);
    }

    #[test]
    fn device_checks() {
        let installed = vec!["VASIO-64B".to_string(), "Focusrite USB ASIO".to_string()];
        let err = |c: &str, p: Option<&str>, radio| check_names(&installed, c, p, radio).err().map(|e| e.to_string());
        assert!(err("Nope", None, true).is_some_and(|e| e.contains("no ASIO device") && e.contains("VASIO-64B")));
        assert!(err("VASIO-64B", Some("Focusrite USB ASIO"), true).is_some_and(|e| e.contains("same device")));
        assert!(err("Focusrite USB ASIO", Some("Focusrite USB ASIO"), false).is_some_and(|e| e.contains("radio mode")));
        assert_eq!(err("Focusrite USB ASIO", Some("Focusrite USB ASIO"), true), None);
        assert_eq!(err("VASIO-64B", Some("VASIO-64B"), false), None);
        assert_eq!(err("Focusrite USB ASIO", None, false), None);
    }

    #[test]
    fn a_cycle_moves_capture_in_and_playback_out() {
        let sh = Shared::new();
        let fmt = (Format::I32, Format::F32);
        let mut inp = vec![0u8; 4 * 4];
        for (i, v) in [100i16, -200, 300, -400].iter().enumerate() {
            fmt.0.put(&mut inp, i, *v);
        }
        lock(&sh.state).tx.extend([7i16, 8]);
        lock(&sh.state).writing = true;
        let mut out = vec![0xffu8; 4 * 4];
        sh.cycle(fmt, Some(&inp), Some(&mut out), 4);
        let st = lock(&sh.state);
        assert_eq!(st.rx.iter().copied().collect::<Vec<_>>(), [100, -200, 300, -400]);
        assert_eq!((0..4).map(|i| fmt.1.get(&out, i)).collect::<Vec<_>>(), [7, 8, 0, 0]);
        assert_eq!((st.underruns, st.heard), (1, true));
    }
}
