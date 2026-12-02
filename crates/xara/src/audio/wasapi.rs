//! Windows audio through WASAPI shared mode. Windows converts our 48 kHz mono 16-bit stream
//! to and from each device's own format (AUTOCONVERTPCM), so any endpoint works, including
//! the virtual cables VARA itself is usually set up with.
//!
//! Each stream runs on its own thread, which owns its COM objects (they are not Send) and is
//! woken by the device's event. The design follows the NR5P fork's Windows port: a 40 ms
//! device buffer of which playback keeps only two device periods queued, the latency WASAPI
//! reports, and 25 ms more for each end that is a virtual cable.

use std::collections::VecDeque;
use std::io;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError, mpsc};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use windows::Win32::Devices::FunctionDiscovery::PKEY_Device_FriendlyName;
use windows::Win32::Foundation::{CloseHandle, HANDLE, WAIT_OBJECT_0};
use windows::Win32::Media::Audio::{
    AUDCLNT_BUFFERFLAGS_DATA_DISCONTINUITY, AUDCLNT_BUFFERFLAGS_SILENT, AUDCLNT_SHAREMODE_SHARED,
    AUDCLNT_STREAMFLAGS_AUTOCONVERTPCM, AUDCLNT_STREAMFLAGS_EVENTCALLBACK, AUDCLNT_STREAMFLAGS_SRC_DEFAULT_QUALITY,
    DEVICE_STATE_ACTIVE, EDataFlow, IAudioCaptureClient, IAudioClient, IAudioRenderClient, IMMDevice,
    IMMDeviceEnumerator, MMDeviceEnumerator, WAVE_FORMAT_PCM, WAVEFORMATEX, eCapture, eConsole, eRender,
};
use windows::Win32::System::Com::{
    CLSCTX_ALL, COINIT_MULTITHREADED, CoCreateInstance, CoInitializeEx, CoTaskMemFree, STGM_READ,
};
use windows::Win32::System::Threading::{AvSetMmThreadCharacteristicsW, CreateEventW, WaitForSingleObject};
use windows::core::{HSTRING, w};

use super::ratematch::{Queue, TxBuffer};
use super::{Audio, BLOCK, DeviceList, IO_TIMEOUT, Path, RATE, Report, capture_only, remaining};
use crate::lock;

/// The device buffer WASAPI is asked for, in 100 ns units: 40 ms. Playback keeps only
/// `render_target` of it queued, since everything queued is delay.
const BUFFER_HNS: i64 = 400_000;
/// A virtual cable buffers audio between its two ends, which WASAPI's stream latency does
/// not include: 25 ms for each end (measured by the NR5P port with VB-Audio's cables).
const VIRTUAL_CABLE: usize = RATE as usize * 25 / 1000;
const VIRTUAL_NAMES: [&str; 5] = ["cable", "virtual", "vb-audio", "voicemeeter", "blackhole"];
const RX_LIMIT: usize = 2 * RATE as usize;
const SETUP: Duration = Duration::from_secs(5);
/// How often a stream thread looks at the closed flag while its device is quiet, in ms.
const POLL_MS: u32 = 100;

#[derive(Default)]
struct State {
    rx: VecDeque<i16>,
    tx: VecDeque<i16>,
    /// The right channel beside `tx`, sample for sample, when playback is stereo for tone PTT.
    tone: VecDeque<i16>,
    /// Frames sitting in the device's playback buffer after the last refill.
    padding: usize,
    heard: bool,
    played: bool,
    reading: bool,
    writing: bool,
    overruns: u64,
    underruns: u64,
    /// Times Windows reported a break in the capture (audio it lost before handing it over).
    gaps: u64,
    /// Captured samples at full scale: the receive audio is clipping.
    clipped: u64,
    failed: Option<String>,
}

struct Shared {
    state: Mutex<State>,
    moved: Condvar,
    closed: AtomicBool,
}

impl Shared {
    fn new() -> Self {
        let rx = VecDeque::with_capacity(RX_LIMIT + BLOCK);
        Self {
            state: Mutex::new(State { rx, ..State::default() }),
            moved: Condvar::new(),
            closed: AtomicBool::new(false),
        }
    }

    fn wait<'a>(&self, st: MutexGuard<'a, State>, until: Instant, what: &str) -> io::Result<MutexGuard<'a, State>> {
        let left = remaining(until, what)?;
        Ok(self.moved.wait_timeout(st, left).unwrap_or_else(PoisonError::into_inner).0)
    }

    fn fail(&self, why: String) {
        lock(&self.state).failed.get_or_insert(why);
        self.moved.notify_all();
    }

    fn captured(&self, x: impl Iterator<Item = i16>, gap: bool) {
        let mut st = lock(&self.state);
        st.heard = true;
        st.gaps += u64::from(gap);
        let mut clipped = 0;
        st.rx.extend(x.inspect(|&v| clipped += u64::from(v >= i16::MAX - 1 || v <= i16::MIN + 1)));
        st.clipped += clipped;
        let over = st.rx.len().saturating_sub(RX_LIMIT);
        if over > 0 {
            st.rx.drain(..over);
            st.overruns += u64::from(st.reading);
        }
        drop(st);
        self.moved.notify_all();
    }

    /// Fills `out`, `channels` samples a frame, from the queue: the modem on the first
    /// channel, the tone PTT on the second; zeros once it runs dry. `padding` is the frames
    /// the device still holds besides.
    fn refill(&self, out: &mut [i16], padding: usize, channels: usize) {
        let mut guard = lock(&self.state);
        let st = &mut *guard;
        let frames = out.len() / channels;
        let n = st.tx.len().min(frames);
        for (f, v) in out.chunks_exact_mut(channels).zip(st.tx.drain(..n)) {
            f[0] = v;
            if let Some(r) = f.get_mut(1) {
                *r = st.tone.pop_front().unwrap_or(0);
            }
        }
        out[n * channels..].fill(0);
        st.underruns += u64::from(n < frames && st.writing);
        st.padding = padding + frames;
        st.played = true;
        drop(guard);
        self.moved.notify_all();
    }
}

fn win(what: &str) -> impl Fn(windows::core::Error) -> io::Error + '_ {
    move |e| io::Error::other(format!("{what}: {e}"))
}

fn com_init() {
    // SAFETY: plain COM initialisation of the calling thread; S_FALSE (already done) is fine too.
    let _ = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) };
}

fn enumerator() -> io::Result<IMMDeviceEnumerator> {
    com_init();
    // SAFETY: MMDeviceEnumerator is the documented CLSID for IMMDeviceEnumerator.
    unsafe { CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL) }.map_err(win("audio devices"))
}

#[derive(Clone, Debug)]
struct DeviceInfo {
    id: String,
    name: String,
}

impl DeviceInfo {
    /// Virtual cables (VB-Audio CABLE, VoiceMeeter, Virtual Audio Cable) are safe to play
    /// into without a radio: nothing goes on the air.
    fn is_virtual(&self) -> bool {
        let n = self.name.to_lowercase();
        VIRTUAL_NAMES.iter().any(|k| n.contains(k))
    }
}

fn describe(d: &IMMDevice) -> io::Result<DeviceInfo> {
    // SAFETY: d is a live endpoint; GetId's string is ours to free.
    unsafe {
        let p = d.GetId().map_err(win("device id"))?;
        let id = p.to_string().unwrap_or_default();
        CoTaskMemFree(Some(p.0 as *const _));
        let name = d
            .OpenPropertyStore(STGM_READ)
            .and_then(|s| s.GetValue(&PKEY_Device_FriendlyName))
            .map(|v| v.to_string())
            .unwrap_or_else(|_| id.clone());
        Ok(DeviceInfo { id, name })
    }
}

fn devices(flow: EDataFlow) -> io::Result<Vec<DeviceInfo>> {
    let e = enumerator()?;
    // SAFETY: plain enumeration calls on live COM objects.
    unsafe {
        let c = e.EnumAudioEndpoints(flow, DEVICE_STATE_ACTIVE).map_err(win("audio devices"))?;
        let n = c.GetCount().map_err(win("audio devices"))?;
        (0..n).map(|i| describe(&c.Item(i).map_err(win("audio device"))?)).collect()
    }
}

fn is_default(name: &str) -> bool {
    name.is_empty() || name == "default"
}

/// A device by its endpoint id, its exact name, or a piece of its name that fits only one.
fn find(devs: &[DeviceInfo], name: &str, input: bool) -> io::Result<DeviceInfo> {
    let what = if input { "capture" } else { "playback" };
    let exact: Vec<_> = devs.iter().filter(|d| d.id == name || d.name == name).collect();
    let named: Vec<_> = match exact.is_empty() {
        false => exact,
        true => {
            let low = name.to_lowercase();
            devs.iter().filter(|d| d.name.to_lowercase().contains(&low)).collect()
        }
    };
    match named[..] {
        [d] => Ok(d.clone()),
        [] => Err(io::Error::other(format!("no {what} device named {name:?} (skipwave --list-devices lists them)"))),
        _ => {
            let names: Vec<_> = named.iter().map(|d| format!("{:?}", d.name)).collect();
            Err(io::Error::other(format!("{what} name {name:?} is ambiguous: {}", names.join(", "))))
        }
    }
}

fn check_playback(devs: &[DeviceInfo], name: &str, radio: bool) -> io::Result<DeviceInfo> {
    if is_default(name) {
        return Err(io::Error::other(match radio {
            true => "--radio needs the playback device named explicitly, not a default",
            false => "refusing playback to the default output: use a virtual cable such as VB-Audio CABLE",
        }));
    }
    let d = find(devs, name, false)?;
    if !radio && !d.is_virtual() {
        return Err(io::Error::other(format!(
            "refusing playback to {:?}: not a virtual audio device such as VB-Audio CABLE \
             (a radio's sound card needs --radio)",
            d.name
        )));
    }
    Ok(d)
}

pub fn list() -> io::Result<(DeviceList, DeviceList)> {
    let pick = |devs: Vec<DeviceInfo>| {
        devs.into_iter()
            .map(|d| {
                let desc = if d.is_virtual() { format!("{}, virtual", d.name) } else { d.name.clone() };
                (d.name, desc)
            })
            .collect()
    };
    Ok((pick(devices(eCapture)?), pick(devices(eRender)?)))
}

pub fn check(playback: &str, radio: bool) -> io::Result<()> {
    check_playback(&devices(eRender)?, playback, radio).map(drop)
}

/// An initialised stream: the client, its event, its buffer and period, and its latency.
struct Client {
    client: IAudioClient,
    ev: Event,
    size: u32,
    period: u32,
    /// The stream latency WASAPI reports, in samples.
    latency: u32,
    channels: u16,
}

/// Samples in a WASAPI duration (100 ns units).
fn samples(hns: i64) -> u32 {
    (hns.max(0) as u64 * u64::from(RATE) / 10_000_000) as u32
}

struct Event(HANDLE);

impl Drop for Event {
    fn drop(&mut self) {
        // SAFETY: the handle came from CreateEventW and is closed only here.
        let _ = unsafe { CloseHandle(self.0) };
    }
}

fn open_client(id: Option<&str>, flow: EDataFlow, channels: u16) -> io::Result<Client> {
    let e = enumerator()?;
    // SAFETY: COM calls on live objects; fmt and the event outlive Initialize/SetEventHandle.
    unsafe {
        let dev = match id {
            Some(id) => e.GetDevice(&HSTRING::from(id)).map_err(win("audio device"))?,
            None => e.GetDefaultAudioEndpoint(flow, eConsole).map_err(win("default audio device"))?,
        };
        let client: IAudioClient = dev.Activate(CLSCTX_ALL, None).map_err(win("audio client"))?;
        let fmt = WAVEFORMATEX {
            wFormatTag: WAVE_FORMAT_PCM as u16,
            nChannels: channels,
            nSamplesPerSec: RATE,
            nAvgBytesPerSec: RATE * 2 * u32::from(channels),
            nBlockAlign: 2 * channels,
            wBitsPerSample: 16,
            cbSize: 0,
        };
        let flags = AUDCLNT_STREAMFLAGS_EVENTCALLBACK
            | AUDCLNT_STREAMFLAGS_AUTOCONVERTPCM
            | AUDCLNT_STREAMFLAGS_SRC_DEFAULT_QUALITY;
        client.Initialize(AUDCLNT_SHAREMODE_SHARED, flags, BUFFER_HNS, 0, &fmt, None).map_err(win("audio format"))?;
        let ev = Event(CreateEventW(None, false, false, None).map_err(win("audio event"))?);
        client.SetEventHandle(ev.0).map_err(win("audio event"))?;
        let size = client.GetBufferSize().map_err(win("audio buffer"))?;
        let mut period = 0i64;
        client.GetDevicePeriod(Some(&mut period), None).map_err(win("audio period"))?;
        let latency = samples(client.GetStreamLatency().map_err(win("audio latency"))?);
        Ok(Client { client, ev, size, period: samples(period).clamp(1, size), latency, channels })
    }
}

/// Windows' "Pro Audio" scheduling for this thread, so a busy PC doesn't hold up the audio
/// (best effort: without it the stream still runs).
fn pro_audio() {
    let mut task = 0u32;
    // SAFETY: the task name is a static wide string and task receives the index.
    let _ = unsafe { AvSetMmThreadCharacteristicsW(w!("Pro Audio"), &mut task) };
}

fn run_capture(sh: &Shared, c: &Client) -> windows::core::Result<()> {
    // SAFETY: the capture client belongs to the client; each buffer is released before the next.
    unsafe {
        let cap: IAudioCaptureClient = c.client.GetService()?;
        c.client.Start()?;
        while !sh.closed.load(Ordering::SeqCst) {
            if WaitForSingleObject(c.ev.0, POLL_MS) != WAIT_OBJECT_0 {
                continue;
            }
            while cap.GetNextPacketSize()? > 0 {
                let (mut data, mut frames, mut flags) = (std::ptr::null_mut(), 0u32, 0u32);
                cap.GetBuffer(&mut data, &mut frames, &mut flags, None, None)?;
                let n = frames as usize;
                let gap = flags & AUDCLNT_BUFFERFLAGS_DATA_DISCONTINUITY.0 as u32 != 0;
                if flags & AUDCLNT_BUFFERFLAGS_SILENT.0 as u32 != 0 || data.is_null() {
                    sh.captured(std::iter::repeat_n(0, n), gap);
                } else {
                    sh.captured(std::slice::from_raw_parts(data.cast::<i16>(), n).iter().copied(), gap);
                }
                cap.ReleaseBuffer(frames)?;
            }
        }
        let _ = c.client.Stop();
    }
    Ok(())
}

/// Playback keeps this much queued in the device: enough to ride out a late wakeup and no
/// more (two device periods).
fn render_target(c: &Client) -> u32 {
    (2 * c.period).clamp(BLOCK as u32, c.size)
}

fn run_render(sh: &Shared, c: &Client) -> windows::core::Result<()> {
    let target = render_target(c);
    // SAFETY: the render client belongs to the client; GetBuffer's space is filled and released at once.
    unsafe {
        let ren: IAudioRenderClient = c.client.GetService()?;
        // Prime the device with silence so it starts with something to play.
        ren.GetBuffer(target)?;
        ren.ReleaseBuffer(target, AUDCLNT_BUFFERFLAGS_SILENT.0 as u32)?;
        c.client.Start()?;
        while !sh.closed.load(Ordering::SeqCst) {
            if WaitForSingleObject(c.ev.0, POLL_MS) != WAIT_OBJECT_0 {
                continue;
            }
            let padding = c.client.GetCurrentPadding()?;
            let free = target.saturating_sub(padding);
            if free == 0 {
                continue;
            }
            let ch = usize::from(c.channels);
            let out = std::slice::from_raw_parts_mut(ren.GetBuffer(free)?.cast::<i16>(), free as usize * ch);
            sh.refill(out, padding as usize, ch);
            ren.ReleaseBuffer(free, 0)?;
        }
        let _ = c.client.Stop();
    }
    Ok(())
}

/// One running WASAPI stream: its own thread with its own COM objects.
struct Stream {
    thread: Option<JoinHandle<()>>,
    /// The delay this stream adds, in samples.
    latency: usize,
}

impl Stream {
    fn start(sh: &Arc<Shared>, dev: Option<&DeviceInfo>, input: bool, channels: u16) -> io::Result<Self> {
        let what =
            format!("{} {:?}", if input { "capture" } else { "playback" }, dev.map_or("default", |d| d.name.as_str()));
        let (id, extra) =
            (dev.map(|d| d.id.clone()), if dev.is_some_and(DeviceInfo::is_virtual) { VIRTUAL_CABLE } else { 0 });
        let (ready_tx, ready_rx) = mpsc::channel();
        let sh = sh.clone();
        let name = if input { "wasapi-capture" } else { "wasapi-render" };
        let w = what.clone();
        let thread = thread::Builder::new().name(name.into()).spawn(move || {
            pro_audio();
            let c = match open_client(id.as_deref(), if input { eCapture } else { eRender }, channels) {
                Ok(c) => c,
                Err(e) => {
                    let _ = ready_tx.send(Err(e));
                    return;
                }
            };
            // Capture hands over a period at a time; playback holds its target.
            let queued = if input { c.period } else { render_target(&c) };
            info!("wasapi {w}: period {} frames, buffer {}, stream latency {}", c.period, c.size, c.latency);
            let _ = ready_tx.send(Ok((c.latency + queued) as usize));
            let r = if input { run_capture(&sh, &c) } else { run_render(&sh, &c) };
            if let Err(e) = r {
                sh.fail(format!("{w}: {e}"));
            }
        })?;
        match ready_rx.recv() {
            Ok(Ok(latency)) => Ok(Self { thread: Some(thread), latency: latency + extra }),
            Ok(Err(e)) => {
                let _ = thread.join();
                Err(io::Error::other(format!("{what}: {e}")))
            }
            Err(_) => Err(io::Error::other(format!("{what}: audio thread ended"))),
        }
    }
}

pub struct WasapiIo {
    shared: Arc<Shared>,
    rec: Stream,
    capture: String,
    overruns: Report,
    gaps: Report,
    clipped: Report,
    play: Option<Play>,
    tone: Option<Tone>,
}

/// PTT by a tone on the right channel (`--ptt tone`, for the Digirig Lite): playback is
/// stereo, the modem on the left and, while keyed, the tone on the right. The tone is queued
/// with the audio sample for sample, so it covers the transmission from the PTT lead to the
/// last of the audio however long the queue and the device take to play it.
struct Tone {
    keyed: Arc<AtomicBool>,
    hz: u32,
    phase: f64,
}

/// Tone level: 0.8 of full scale keys a Digirig Lite.
const TONE_LEVEL: f64 = 0.8 * i16::MAX as f64;

impl Tone {
    fn new(hz: u32) -> Self {
        Self { keyed: Arc::new(AtomicBool::new(false)), hz, phase: 0.0 }
    }

    /// The right channel for `n` samples queued now: the tone while keyed, else silence.
    fn next(&mut self, n: usize) -> Vec<i16> {
        let keyed = self.keyed.load(Ordering::SeqCst);
        let step = std::f64::consts::TAU * f64::from(self.hz) / f64::from(RATE);
        (0..n)
            .map(|_| {
                let v = if keyed { (TONE_LEVEL * self.phase.sin()).round() as i16 } else { 0 };
                self.phase = (self.phase + step) % std::f64::consts::TAU;
                v
            })
            .collect()
    }
}

struct TonePtt {
    keyed: Arc<AtomicBool>,
    hz: u32,
}

impl crate::ptt::Ptt for TonePtt {
    fn set(&mut self, on: bool) -> io::Result<()> {
        self.keyed.store(on, Ordering::SeqCst);
        Ok(())
    }

    fn describe(&self) -> String {
        format!("tone {} Hz on the right channel", self.hz)
    }
}

struct Play {
    stream: Stream,
    name: String,
    buf: TxBuffer,
    underruns: Report,
}

impl WasapiIo {
    /// `tone`: PTT by a tone of that many Hz on the right channel, playing in stereo.
    pub fn open(capture: &str, playback: &str, radio: bool, tx: TxBuffer, tone: Option<u32>) -> io::Result<Self> {
        Self::connect(capture, Some((playback, radio, tx)), tone)
    }

    pub fn open_capture(capture: &str) -> io::Result<Self> {
        Self::connect(capture, None, None)
    }

    fn connect(capture: &str, playback: Option<(&str, bool, TxBuffer)>, tone: Option<u32>) -> io::Result<Self> {
        let rec_dev = if is_default(capture) { None } else { Some(find(&devices(eCapture)?, capture, true)?) };
        let play_dev = playback
            .map(|(name, radio, buf)| check_playback(&devices(eRender)?, name, radio).map(|d| (d, buf)))
            .transpose()?;
        let shared = Arc::new(Shared::new());
        let rec = Stream::start(&shared, rec_dev.as_ref(), true, 1)?;
        let mut io = Self {
            shared: shared.clone(),
            rec,
            capture: rec_dev.map_or("default".into(), |d| d.name),
            overruns: Report::default(),
            gaps: Report::default(),
            clipped: Report::default(),
            play: None,
            tone: tone.map(Tone::new),
        };
        if let Some((d, buf)) = play_dev {
            let stream = Stream::start(&shared, Some(&d), false, if io.tone.is_some() { 2 } else { 1 })?;
            io.play = Some(Play { stream, name: d.name, buf, underruns: Report::default() });
        }
        let until = Instant::now() + SETUP;
        let mut st = lock(&shared.state);
        while !(st.heard && (io.play.is_none() || st.played)) {
            if let Some(e) = &st.failed {
                return Err(io::Error::other(e.clone()));
            }
            let what = match &io.play {
                Some(p) if st.heard => format!("starting playback {:?}", p.name),
                _ => format!(
                    "starting capture {:?} (if Windows blocks microphone access, allow it under \
                     Settings > Privacy & security > Microphone)",
                    io.capture
                ),
            };
            st = shared.wait(st, until, &what)?;
        }
        drop(st);
        Ok(io)
    }
}

impl Drop for WasapiIo {
    fn drop(&mut self) {
        self.shared.closed.store(true, Ordering::SeqCst);
        let play = self.play.as_mut().map(|p| &mut p.stream);
        for s in std::iter::once(&mut self.rec).chain(play) {
            if let Some(t) = s.thread.take() {
                let _ = t.join();
            }
        }
    }
}

fn failed(st: &State) -> io::Result<()> {
    match &st.failed {
        Some(e) => Err(io::Error::other(format!("wasapi {e}"))),
        None => Ok(()),
    }
}

impl Audio for WasapiIo {
    fn read(&mut self, x: &mut [i16]) -> io::Result<()> {
        let (n, until) = (x.len(), Instant::now() + IO_TIMEOUT);
        let mut st = lock(&self.shared.state);
        st.reading = true;
        while st.rx.len() < n {
            failed(&st)?;
            st = self.shared.wait(st, until, "capture (no audio)")?;
        }
        for (v, s) in x.iter_mut().zip(st.rx.drain(..n)) {
            *v = s;
        }
        let (overruns, gaps, clipped) = (st.overruns, st.gaps, st.clipped);
        drop(st);
        if self.overruns.due(overruns) {
            say!("wasapi capture {:?}: overrun, dropped audio ({overruns} so far)", self.capture);
        }
        if self.gaps.due(gaps) {
            say!("wasapi capture {:?}: Windows lost some audio before skipwave got it ({gaps} so far)", self.capture);
        }
        if self.clipped.due(clipped) {
            say!(
                "wasapi capture {:?}: receive audio is clipping, turn it down ({clipped} samples so far)",
                self.capture
            );
        }
        Ok(())
    }

    fn write(&mut self, x: &[i16]) -> io::Result<()> {
        let Some(play) = &self.play else { return Err(capture_only()) };
        let until = Instant::now() + IO_TIMEOUT;
        let mut st = lock(&self.shared.state);
        while st.tx.len() + x.len() > play.buf.capacity().max(x.len()) {
            failed(&st)?;
            st = self.shared.wait(st, until, "playback (device not draining)")?;
        }
        failed(&st)?;
        st.tx.extend(x);
        if let Some(t) = &mut self.tone {
            st.tone.extend(t.next(x.len()));
        }
        st.writing = true;
        Ok(())
    }

    fn queued(&mut self) -> io::Result<Option<Queue>> {
        let Some(play) = &mut self.play else { return Err(capture_only()) };
        let st = lock(&self.shared.state);
        failed(&st)?;
        let q = Queue { frames: st.tx.len() + st.padding, floor: st.padding, underruns: st.underruns };
        drop(st);
        if play.underruns.due(q.underruns) {
            say!("wasapi playback {:?}: underrun ({} so far)", play.name, q.underruns);
        }
        Ok(Some(q))
    }

    fn backlog(&mut self) -> io::Result<Option<usize>> {
        Ok(Some(lock(&self.shared.state).rx.len()))
    }

    fn path(&mut self) -> io::Result<Path> {
        let out = self.play.as_ref().map_or(0, |p| p.stream.latency);
        Ok(Path { capture: Some(self.rec.latency + BLOCK), out, queue: true, ..Path::default() })
    }

    fn ptt(&self) -> Option<Box<dyn crate::ptt::Ptt>> {
        let t = self.tone.as_ref()?;
        Some(Box::new(TonePtt { keyed: t.keyed.clone(), hz: t.hz }))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn dev(id: &str, name: &str) -> DeviceInfo {
        DeviceInfo { id: id.into(), name: name.into() }
    }

    #[test]
    fn playback_device_checks() {
        let devs = [
            dev("{0.0.0.00000000}.{a}", "CABLE Input (VB-Audio Virtual Cable)"),
            dev("{0.0.0.00000000}.{b}", "Speakers (USB Audio CODEC )"),
            dev("{0.0.0.00000000}.{c}", "Speakers (Realtek(R) Audio)"),
        ];
        let err = |name: &str, radio: bool| check_playback(&devs, name, radio).err().map(|e| e.to_string());
        for name in ["default", ""] {
            assert!(err(name, true).is_some_and(|e| e.contains("named explicitly")), "{name}");
            assert!(err(name, false).is_some_and(|e| e.contains("default output")), "{name}");
        }
        assert!(err("nothing", true).is_some_and(|e| e.contains("no playback device")));
        assert!(err("Speakers", true).is_some_and(|e| e.contains("ambiguous")));
        assert!(err("USB Audio CODEC", false).is_some_and(|e| e.contains("not a virtual audio device")));
        assert_eq!(
            (err("USB Audio CODEC", true), err("CABLE Input", false), err("{0.0.0.00000000}.{a}", false)),
            (None, None, None)
        );
    }

    /// Stereo playback for tone PTT: the modem on the left, the tone on the right, frame by
    /// frame; both silent once the queue runs dry.
    #[test]
    fn stereo_playback_interleaves_the_tone() {
        let sh = Shared::new();
        {
            let mut st = lock(&sh.state);
            st.tx.extend([1, 2, 3]);
            st.tone.extend([10, 20, 30]);
        }
        let mut out = [9; 10];
        sh.refill(&mut out, 0, 2);
        assert_eq!(out, [1, 10, 2, 20, 3, 30, 0, 0, 0, 0]);
        let st = lock(&sh.state);
        assert_eq!((st.tx.len(), st.tone.len(), st.padding), (0, 0, 5));
    }

    /// The tone is queued with the audio, sample for sample: it starts with the first sample
    /// written after PTT is keyed (the PTT lead's silence) and lasts to the last sample
    /// written before it is released, so a transmission is keyed for all of its audio
    /// however much the queue and the device hold.
    #[test]
    fn the_tone_covers_the_whole_transmission() {
        use crate::ptt::Ptt;
        let mut tone = Tone::new(1000);
        let mut key = TonePtt { keyed: tone.keyed.clone(), hz: 1000 };
        assert_eq!(key.describe(), "tone 1000 Hz on the right channel");
        let (mut left, mut right) = (Vec::new(), Vec::new());
        let mut write = |x: &[i16], tone: &mut Tone| {
            left.extend_from_slice(x);
            right.extend(tone.next(x.len()));
        };
        write(&[0; BLOCK], &mut tone);
        key.set(true).unwrap();
        write(&[0; 3 * BLOCK], &mut tone);
        write(&[1000; 50 * BLOCK], &mut tone);
        key.set(false).unwrap();
        write(&[0; 2 * BLOCK], &mut tone);
        let keyed = |r: std::ops::Range<usize>| right[r].chunks(BLOCK).all(|b| b.iter().any(|&v| v != 0));
        assert!(right[..BLOCK].iter().all(|&v| v == 0), "silent before PTT");
        assert!(keyed(BLOCK..54 * BLOCK), "the tone through the lead and all of the audio");
        assert!(right[54 * BLOCK..].iter().all(|&v| v == 0), "silent after PTT");
        // About 0.8 of full scale, at 1 kHz: 2 zero crossings a millisecond.
        let peak = right.iter().map(|v| v.unsigned_abs()).max().unwrap();
        assert!((26_000..=26_300).contains(&peak), "{peak}");
        let ms = &right[10 * BLOCK..20 * BLOCK];
        let crossings = ms.windows(2).filter(|w| (w[0] < 0) != (w[1] < 0)).count();
        assert!((195..=205).contains(&crossings), "{crossings} crossings in 100 ms");
        assert_eq!(left.len(), right.len());
    }

    #[test]
    fn playback_pads_after_the_first_write_count_as_underruns() {
        let sh = Shared::new();
        let mut out = [1; BLOCK];
        sh.refill(&mut out, 0, 1);
        assert!(out.iter().all(|&v| v == 0));
        assert_eq!(lock(&sh.state).underruns, 0);
        {
            let mut st = lock(&sh.state);
            st.writing = true;
            st.tx.extend([7; BLOCK + 100]);
        }
        sh.refill(&mut out, 960, 1);
        let at = |sh: &Shared| {
            let st = lock(&sh.state);
            (st.tx.len(), st.padding, st.underruns)
        };
        assert_eq!((at(&sh), out[0]), ((100, 1440, 0), 7));
        sh.refill(&mut out, 0, 1);
        assert_eq!((out[99], out[100], at(&sh).2), (7, 0, 1));
    }

    #[test]
    fn capture_keeps_the_newest_two_seconds() {
        let sh = Shared::new();
        let block: Vec<i16> = (0..BLOCK as i16).collect();
        for _ in 0..RX_LIMIT / BLOCK + 2 {
            sh.captured(block.iter().copied(), false);
        }
        let st = lock(&sh.state);
        assert_eq!((st.rx.len(), st.overruns), (RX_LIMIT, 0));
        drop(st);
        lock(&sh.state).reading = true;
        sh.captured(block[..100].iter().copied(), false);
        let st = lock(&sh.state);
        assert_eq!((st.rx.len(), st.overruns, st.rx[0]), (RX_LIMIT, 1, 100));
        assert_eq!((st.gaps, st.clipped), (0, 0));
        drop(st);
        sh.captured([0, i16::MAX, 5, i16::MIN, -7].into_iter(), true);
        let st = lock(&sh.state);
        assert_eq!((st.gaps, st.clipped), (1, 2));
    }
}
