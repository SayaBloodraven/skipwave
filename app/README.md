# Skipwave app (Windows, Linux and macOS)

An app for the skipwave modem: the same Rust modem as the `skipwave` command, linked in through
`crates/xara-ffi`, with a window. After the NR5P fork's Linux app.

- **Modem**: the link's live status at the top while it runs (state, the station you're
  linked with, speed level, bitrate, S/N, AFC, bandwidth, modulation, attempts, buffer,
  PTT / BUSY / CLIP and the RX/TX levels) and **TUNE**: a steady carrier for at most 20 s with
  the TX drive adjustable live, to set the radio's ALC (use a clear frequency or a dummy
  load). Below that, as the web UI draws them: the waterfall with the passband marked (hover
  for the frequency), the S/N of every frame over the last 5 minutes, and the last data
  frame's constellation. "Open the web UI" opens the same page in your browser.
- **Monitor**: with *Show other stations' traffic* on, the stations heard (as what, when last,
  how many frames) and their frames, as links, CQs and beacons or every frame; times in UTC.
- **Received**: what the modem receives, as text. Your own links always show; with *Show
  other stations' traffic* on, so do VARA HF links, their text and CQs between other stations,
  as VARA's monitor shows them. Winlink's compressed blocks are named, not shown as noise.
- **Log**: everything skipwave logs.

Closing the window stops the modem (releasing PTT first) and quits. The usual VARA ports are
open while it runs: command 8300, data 8301, KISS 8100, web UI 8080. VarAC, Winlink Express,
Pat and other VARA clients use it as they would VARA. Don't run VARA, or the `skipwave` command, on
the same ports at the same time: the app says so if a port is taken.

The app keeps its own settings in `app.json`, separate from the command's `skipwave.conf`:

| | Linux, macOS | Windows |
|---|---|---|
| settings | `~/.config/skipwave/app.json` | `%APPDATA%\skipwave\app.json` |
| web UI settings, debug log, recordings | `~/.local/state/skipwave` | `%LOCALAPPDATA%\skipwave\app` |

*Command line* under App copies the equivalent `skipwave` command, to run it from a terminal
instead.

## Other programs

Other programs can start the app with the modem running:

    skipwave-app --start

## Building

Needs Rust. From the repository:

    cargo build --release --manifest-path app/Cargo.toml

The app is `app/target/release/skipwave-app` (`skipwave-app.exe` on Windows); copy it anywhere.

On Linux it also needs the PulseAudio development files (Debian / Ubuntu:
`sudo apt install libpulse-dev`) and the usual libraries a desktop program draws its window
with. On Linux the first start puts *skipwave* in your applications menu, with its icon, and
offers *Open skipwave when I log in*.

## Audio

Pick your radio's USB audio interface for audio in and out, and turn on radio mode. Without
radio mode skipwave only plays into a virtual device, as the command does without `--radio`, so
nothing reaches a transmitter:

- **Linux**: a PipeWire / PulseAudio null sink, e.g.
  `pactl load-module module-null-sink sink_name=skipwave_out`; skipwave listens to its `.monitor`.
- **macOS**: BlackHole. The first start asks to use the microphone: that is how macOS names
  any audio input, the radio's too, and without it Skipwave hears only silence.
- **Windows**: a virtual cable (VB-Audio Cable, VB-Matrix). With SDR software (Lyra, Thetis,
  SDR Console) between skipwave and the radio, turn on radio mode, pick the virtual cable the SDR
  program listens to, and set the audio delay (see the setup guide).

## PTT

- **VOX / CAT by the client**: the radio keys itself on the audio, or your client (VarAC with
  PTT by CAT, Winlink Express) keys it over its own CAT connection.
- **Serial RTS / DTR**: a serial port's RTS or DTR line. A COM port can only be open in one
  program: not the one your client uses for CAT.
- **CM108 / CM119 GPIO**: USB sound cards with a PTT line (AIOC and many interfaces): on
  Linux by their `/dev/hidraw*` device (readable and writable by you: a udev rule, see
  `dist/udev`), on Windows and macOS by their USB ids, VID:PID[:GPIO] in hex.
- **rigctld**: hamlib's rigctld keys the radio over CAT (default 127.0.0.1:4532).
- **PTT by tone (Windows)**: a tick box under radio mode, for the Digirig Lite: a tone on the
  right channel keys the radio while the modem plays on the left. It replaces the PTT list's
  choice while ticked, and needs the usual Windows audio (not ASIO).

Skipwave keys and starts its audio at the same moment, as VARA does, so there is no PTT lead
setting. If a radio or SDR needs time to switch to transmit, set that delay in the radio or the
SDR software.

On Linux your user needs access to serial ports (the `dialout` group on most distributions).
