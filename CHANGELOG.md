# Changelog

## unreleased

- Windows: native build. audio through WASAPI shared mode (`--audio wasapi`,
  the default there), with Windows converting to and from each device's
  format; serial PTT on COM ports (`rts:COM3`), CM108 PTT by USB id (hidapi),
  rigctld and vox. Ctrl-C, Ctrl-Break and closing the console stop xara
  cleanly. config in `%APPDATA%\xara\xara.conf`; `dist\windows\install.ps1`
  builds and installs for the user. see BUILDING.md. thanks to the NR5P fork,
  whose Windows port showed the way (virtual cable delay, host port wakeups)
- Windows: restart from the web UI (Save and restart) works. `xara` runs the
  modem as a child process and starts a fresh one when it restarts, since
  Windows cannot replace a running program and the old one's ports stayed
  open ("Only one usage of each socket address")
- `--help` reads the workspace README directly, so a checkout without
  symlinks still builds the full help

## XaraNext 1.3.0

- named keyings for FM: `xara-keygen --name NAME --out DIR` now writes the HF
  keying to `DIR/hf_keying` and an FM keying to `DIR/fm_keying`; load them
  with `--hf-keying-dir` and `--fm-keying-dir`. on a named FM keying, narrow
  and wide stations can connect to each other
- `xara-keygen --out DIR` no longer writes the HF files directly into `DIR`.
  HF keyings made before keep working: the same name gives the same HF tables
- named keying files now say whether they are HF or FM, and xara refuses one
  given to the wrong option

## XaraNext 1.2.2

(1.2.1 was tagged but never released: its linux builds failed on an Ubuntu
mirror mismatch, fixed in the build script.)

- release files are named `xara` again: the source is `xara-1.2.2.tar.gz`
  and unpacks into a single `xara` directory, the layout the EmComm Tools
  installer expects. binaries are `xara-1.2.2-TARGET.tar.xz`
- release builds for linux x86_64, arm64 and armhf (armv7), and macOS
  (Apple silicon and Intel)

## XaraNext 1.2.0

- `--vara-dir` is replaced by `--hf-keying-dir` and `--fm-keying-dir`, so one
  config file can hold both and xara picks the one for the mode in use.
  `xara-monitor` takes `--hf-keying-dir`. `--vara-dir` is now an error that
  names the new options
- FM 2027 waveform tested on air
- release builds for macOS

## XaraNext 1.1.0

- experimental: in FM mode `--vara-dir` and `--waveform` select the waveform
  VARA FM 4.4.1 uses from 2027, with tables read from the user's own VARA FM
  install
- known limit: on the FM 2027 waveform a narrow and a wide station cannot
  connect to each other (VARA's 2027 tables differ for the connect frame)
- HF tested on air: connects to VARA HF 4.8.9 and 4.9.1 on the old waveform
  and to VARA HF 4.9.1 on the 2027 waveform; xara to xara also tested on air

## XaraNext 1.0.0

based on xara 0.1.3. the programs keep their names (`xara`, `xara-monitor`,
`xara-keygen`).

- experimental: `--vara-dir` and `--waveform` for the waveform VARA HF 4.9.1
  uses from 2027, with tables read from the user's own VARA install
  (`xara` and `xara-monitor`)
- experimental: `xara-keygen` makes named keyings, loaded with `--vara-dir`

# xara history

## 0.1.3

- macOS / CoreAudio support thanks to NR5P's work in x0rro/xara#19
- FreeBSD support thanks to dcasati's work in x0rro/xara#29
- experimental (tr)uSDX support, thanks to VA3SHC's work in x0rro/xara#12
- revamped TX latency model

## 0.1.2

- `--log` produces timestamped log files
- new audio resampling and buffering path
- bugfix: call signs with SSID are encoded properly

## 0.1.1

recording feature and bugfixes

- `--record` flag captures rx, tx, and PTT in FLAC
- bugfix: long squelch tails no longer trigger false receive
- bugfix: phantom frames no longer send inappropriate compression

## 0.1.0

first release

- modem is fully compatible with VARA HF 4.9.0 and VARA FM 4.4.0
- web UI for configuration and management
- all the usual TCP ports (works with your favorite software)
- pipewire, pulse, and alsa support

