# Skipwave

Skipwave is a VARA-compatible modem for linux, freebsd, macOS and windows, based
on XaraNext 1.3.0 by CowboyPilot, itself built on xara 0.1.3 by x0rro. tested
against VARA HF 4.9.0 and FM 4.4.0. it adds support for the waveforms VARA HF
4.9.1 and VARA FM 4.4.1 use from 2027 (tested on air), and named keyings of your
own (see below).

**this is a test version.** it works day to day at N1AMD with VarAC and Winlink
Express, but has been tried at few other stations. reports are what it needs most,
good or bad.

## windows and VarAC: start here

1. get `skipwave-VERSION-setup.exe` from the
   [releases](https://github.com/SayaBloodraven/skipwave/releases) and run it. the
   programs are not code-signed, so Windows may say "Windows protected your PC":
   click "More info", then "Run anyway". it installs to `C:\Skipwave`.
2. close VARA, open Skipwave from the Start menu, and set your call sign, audio in
   and out, and PTT on the Settings tab.
3. in VarAC, set "VARA file path" to `C:\Skipwave\skipwave-app.exe`. VarAC then
   starts and stops it as it does VARA.
4. adjust the audio until the RX needle is in the green, and the TX drive until the
   radio's ALC barely moves.

the installed README and the
[setup guide](dist/windows/Setup-Guide.pdf) have the details: PTT, SDR software,
virtual audio, VarAC's monitor port and troubleshooting. VARA itself is not needed,
and can stay installed beside it.

**what has been tested:** HF at 500 and 2300 Hz on Windows 11. in a night on 40 m,
2026-12-16, VARA HF 4.9.3 and Skipwave 1.4.11 on the same audio: VARA delivered 658
broadcasts and Skipwave read 656 of them. links have been made with VARA stations on
VarAC and with a Winlink gateway. the Linux, macOS and FreeBSD code comes from the
projects below, and Skipwave's own changes have **not** been run on those systems.

**reporting:** open an [issue](https://github.com/SayaBloodraven/skipwave/issues), or
send a VMail to N1AMD on VarAC. say which version, who you connected to and when
(UTC), and attach the log from `%LOCALAPPDATA%\skipwave\app\logs`. the log holds
call signs and the text of your links, so look through it first.

up to 1.3.1 this fork kept XaraNext's name, and its programs were `xara`,
`xara-monitor` and `xara-keygen`. from 1.4 they are `skipwave`, `skipwave-monitor`,
`skipwave-keygen` and the app `skipwave-app`, and the settings file is
`skipwave.conf` in a `skipwave` folder (`~/.config/skipwave`,
`%APPDATA%\skipwave`); settings in the old `xara` folders are copied over the
first time Skipwave runs. the options and the config file's contents are
unchanged. the code's crates keep xara's names.

## credits

 - Skipwave by N1AMD, written with the help of Claude, an AI model made by
   Anthropic
 - XaraNext by CowboyPilot (https://github.com/CowboyPilot/xara): the version of
   xara Skipwave started from, with the 2027 waveforms, named keyings and the FM
   keyings (MIT licence)
 - xara by x0rro (https://github.com/x0rro/xara): the modem all of these are built
   on (MIT licence, see LICENSE)
 - the NR5P fork of xara (https://github.com/NR5P/xara): the Windows
   port, the desktop app, the built-in monitor, received text and more, credited
   entry by entry in CHANGELOG.md
 - VARA by EA5HVK, which Skipwave is compatible with. Skipwave is not made or
   endorsed by him

## minimum config

set your call sign, HF bandwidth or FM mode, audio, and (if using a radio)
radio and ptt. do this with command line flags or a config file.

    skipwave --call YOURCALL --hf 2300 --audio alsa \
         --capture plughw:CARD=Device,DEV=0 \
         --playback plughw:CARD=Device,DEV=0

to transmit, add `--radio` and `--ptt` flags.

## other features

 - web UI for configuration and management
 - all the usual TCP ports (works with your favorite software)
 - digipeating (enable by call with `--digi N1CALL`)
 - `skipwave-monitor`: passive VARA HF monitor (with web UI)
 - received data as text in the web UI's Received box: your links' text, and
   with `--monitor`, other stations' links and CQs
 - `skipwave-app`: the modem with a window, for Windows, Linux and macOS (see
   [app/README.md](app/README.md)); `crates/xara-ffi` embeds the modem in an
   app

## building

install deps (debian/ubuntu):

    apt install libpulse-dev libasound2-dev

then install from here (`skipwave`, `skipwave-monitor` and `skipwave-keygen`;
the crate is still called `xara`):

    cargo install --locked --git https://github.com/SayaBloodraven/skipwave xara

alternatively for a local setup you can do:

    cargo build --release
    cargo test

other platforms are covered in [BUILDING.md](BUILDING.md).

the systemd, udev and sysusers files and `dist/install.sh` are linux-only.

### reproducing a release

release tarballs are reproducible. rebuild one in an `ubuntu:22.04`
container on x86_64:

    # uncomment one of these:
    TARGET=x86_64-unknown-linux-gnu
    # TARGET=aarch64-unknown-linux-gnu
    # TARGET=armv7-unknown-linux-gnueabihf

    apt-get update && apt-get install -y --no-install-recommends ca-certificates git
    git clone -b vVERSION https://github.com/SayaBloodraven/skipwave skipwave && cd skipwave
    scripts/release_deps.sh $TARGET
    . ~/.cargo/env
    scripts/release_bins.sh $TARGET
    scripts/release_tarball.sh HEAD
    sha256sum target/dist/*.tar.gz target/dist/*.tar.xz

### release files

up to 1.3 the release files were named `xara`, for the EmComm Tools
installer; from 1.4 they are named `skipwave`:

 - `skipwave-VERSION.tar.gz`: the source. it unpacks into a single directory
   called `skipwave`.
 - `skipwave-VERSION-vendor.tar.xz`: the source's dependencies, for building
   offline. unpack it over the source; it adds `skipwave/vendor` and
   `skipwave/.cargo`.
 - `skipwave-VERSION-TARGET.tar.xz`: ready-built `skipwave-app` (on macOS
   `Skipwave.app`), `skipwave`, `skipwave-monitor` and `skipwave-keygen`. linux targets: `x86_64-unknown-linux-gnu` (64-bit PC),
   `aarch64-unknown-linux-gnu` (64-bit ARM, e.g. Raspberry Pi OS 64-bit) and
   `armv7-unknown-linux-gnueabihf` (32-bit armhf, Raspberry Pi 2 and later).
   macOS targets: `aarch64-apple-darwin` (Apple silicon) and
   `x86_64-apple-darwin` (Intel). the macOS binaries are not signed; allow
   them in System Settings > Privacy & Security on first run.
 - `SHA256SUMS`: checksums of all of the above.

## options

    --config FILE           read key = value options from FILE

    --call CALL             your callsign (required)

    --audio BACKEND         pulse, alsa, coreaudio or wasapi; default pulse on linux/bsd, coreaudio on macOS, wasapi on windows
    --list-devices          list capture and playback devices for --audio
    --capture SOURCE        audio source
    --playback SINK         audio sink
    --tx-buffer-ms N        TX audio queue, raise on underruns (30-500, default 40)

    --hf 500|2300|2750      HF mode, bandwidth setting
    --fm narrow|wide        FM mode, narrow vs wide

    --radio                 enable radio mode
    --drive-db D            TX drive (<= 0 dB, default -5)
    --ptt [see section]     PTT has a lot of options

    --ui-port N             serve web UI on port N (default off)
    --ui-addr A             webui listen address (default 127.0.0.1)
    --ui-host NAME          accept as HTTP Host for UI (repeatable)
    --ui-token T            UI token (default: random)
    --ui-control            DANGER: remote token-holders can key radio
    --ui-no-page            no web page: the port serves the app's window only
    --state-dir DIR         web UI settings storage (default: set by systemd)

    --addr A                KISS/command address (default: 127.0.0.1)
    --port N                command port (< 65535, default: 8300)
    --kiss-port N|off       KISS TCP port (default: 8100)
    --vara-monitor-port N|off  answer VarAC's VARA monitor on port N (VarAC: 8350):
                            BUSY and a BITRATE line for every VARA frame heard
    --persistence P         KISS p-persistence

    --registered            enable registered speeds

    --hf-keying-dir DIR     HF tables for the 2027 waveform, or a named keying
    --fm-keying-dir DIR     FM tables for the 2027 waveform, or a named keying
    --waveform W            auto, legacy or 2027 (default: auto)

    --digi CALL             FM digipeat for CALL (default: off)
    --monitor               HF: also show other stations' links, CQs and beacons,
                            at the bandwidth VarAC sets for its monitor (500),
                            else the modem's own, like VARA's monitor
    --monitor-call CALL     name a call the monitor may hear (repeatable)
    --record PATH           record rx, tx and PTT to FLAC (or WAV if .wav)
    --log FILE              append UTC-timestamped output to FILE
    --quiet                 only output warnings and errors
    --version and --help    guess

## PTT settings

we support the following PTT methods:

 - rts and dtr on a serial port
 - cm108/cm119 HID GPIO
 - hamlib rigctld CAT
 - a tone on the right audio channel (Digirig Lite; Windows only for now)
 - vox (not recommended)

you can adjust the following PTT settings as well:

 - PTT tail time
 - max PTT

summary of settings:

    --ptt vox                   use VOX (just don't bother)
    --ptt rts:DEV               key serial port on rts, hold dtr low
    --ptt dtr:DEV               key serial port on dtr, hold rts low
    --ptt cm108:DEV[:GPIO]      cm108/cm119 HID GPIO (default GPIO: 3)
    --ptt cm108:VID:PID[:GPIO]  cm108/cm119 by hex USB id (stable across boots)
    --ptt rigctld[:HOST:PORT]   hamlib rigctld CAT on HOST:PORT
    --ptt tone[:HZ]             a tone on the right channel while keyed, the modem on the
                                left (Digirig Lite; default 1000 Hz; Windows/WASAPI)

    --audio-latency-ms N        allow for N ms of audio delay outside skipwave, both ways
                                together (SDR software, mixers; default: 0, max 1000)
    --ptt-tail-ms N             PTT held for N ms after xmit (default: 100)
    --ptt-max-s N               release PTT after N sec max (1-120, default: 30)

## the 2027 waveform and keying directories

VARA HF 4.9.1 and VARA FM 4.4.1 change their waveform when the PC clock
reaches 2027: new interleaver tables (on HF also new phase tables) and a
different seed for the control codes. stations on the old and new waveform
cannot hear each other.

the old tables can be generated, so skipwave builds them itself. the new ones
cannot, and skipwave does not ship them: they come from your own VARA
installation. tell skipwave once where they are, one directory for HF and one
for FM:

    --hf-keying-dir DIR     Binary1.dat, Binary2.dat, Binary3.dat, Mod1.dat
                            and Mod2.dat from VARA HF 4.9.1
    --fm-keying-dir DIR     Binary1.dat and Binary2.dat from VARA FM 4.4.1

a directory can be the VARA install directory itself or a copy of those
files. the file names are the same for HF and FM but the contents are not,
so keep them in two directories. both options can sit in the config file at
the same time; skipwave uses the one that matches the mode it is started in:

    hf-keying-dir = /etc/skipwave/keying-hf
    fm-keying-dir = /etc/skipwave/keying-fm

skipwave checks the files and refuses to start if one is missing, damaged or of
the wrong kind. the waveform is chosen once at startup:

 - `--waveform auto`: old waveform until 2027, new from 2027 (same as VARA)
 - `--waveform legacy`: always the old waveform
 - `--waveform 2027`: always the new waveform (needs the keying directory
   for the mode in use)

without a keying directory skipwave stays on the old waveform and warns from
2027.

either option can also point at a named keying made by `skipwave-keygen`
(below).

`skipwave-monitor` is HF only and takes `--hf-keying-dir` and `--waveform`. use
`--waveform legacy` to read an old recording after 2027, and `--waveform
2027` to read a new one before.

`--vara-dir` from XaraNext 1.0 and 1.1 is gone; use the two options above.

known limit on FM: in VARA's 2027 FM tables the connect frame differs between
narrow and wide (in the old tables it is the same). a narrow station and a
wide station therefore cannot connect to each other on the 2027 waveform;
set both ends to the same width. skipwave follows VARA's tables here, and VARA FM
4.4.1 itself is expected to behave the same way.

status, HF: tested on air. skipwave connects to VARA HF 4.8.9 and to VARA HF
4.9.1 on the old waveform (PC clock before 2027), and to VARA HF 4.9.1 on the
new waveform (PC clock in 2027). skipwave also connects to skipwave on air.

status, FM: tested on air. named keyings and the monitor on the new waveform
have only been tested in simulation. file formats and details are in
[docs/keying.md](docs/keying.md).

## skipwave-keygen

`skipwave-keygen` makes table files for a keying of your own, so a group of
stations can share a channel and only react to each other. stations hear each
other only if they loaded the same keying: frames, connect requests and all
other control codes of any other keying (VARA's included) are ignored.

    skipwave-keygen --name NAME --out DIR

    --name NAME             name of the keying (A-Z, a-z, 0-9, - _ .)
    --out DIR               directory to write; gets hf_keying and fm_keying

each name gives one HF keying and one FM keying, written to
`DIR/hf_keying` and `DIR/fm_keying` (neither may exist with files in it).
run every station of the group with the one for its mode:

    hf-keying-dir = DIR/hf_keying
    fm-keying-dir = DIR/fm_keying

a named keying is used whatever the date; `--waveform legacy` turns it off.
on FM, narrow and wide stations on the same named keying can connect to each
other, as on the legacy waveform (VARA's 2027 FM tables do not allow it).

the name is the whole definition: the same name gives the same tables on every
machine, so publishing the name publishes the waveform. this is NOT
encryption and gives no privacy. on amateur bands, publish the name you use.
a named keying cannot talk to VARA or to stations on any other keying. the
exact generator is specified in [docs/keying.md](docs/keying.md).

## the built-in monitor

`skipwave --monitor` runs the same passive decoder as `skipwave-monitor` on the
modem's own audio, so one program and one sound card both work your links
and show everyone else's, as VARA's monitor does. it decodes at 500 and
2300 Hz (and 2750 when the modem runs 2750), since a decoder only reads links
at its own bandwidth. what it hears goes to the console and log as
`monitor 500: ...` lines, to the web UI's Heard panel and log, and never to
the host programs.

VARA sends an answering station's call only as a hash, shown as `#XXXXXX`.
the monitor names it as soon as that call has been heard in the clear (a CQ,
a caller's header, a beacon). VarAC beacons are read as call and grid square.

the text other stations' links carry shows in the web UI's Received box, with
`— heard A → B (500 Hz) —` when a link starts and a line when it ends, as long
as this station has no link of its own.

it runs on its own threads and drops audio rather than
delay the modem if the PC cannot keep up; it needs noticeably more CPU than
the modem alone.

## skipwave-monitor

`skipwave-monitor` listens to VARA HF traffic between other stations and never
transmits. it is considerably more demanding than `xara` and probably won't run
on a pi.

    skipwave-monitor --audio alsa --capture plughw:CARD=Device,DEV=0

options:

    --wav FILE              load from a wav file
    --stdin RATE            s16le mono at RATE Hz

    --audio BACKEND         pulse, alsa, coreaudio or wasapi; default coreaudio on macOS, wasapi on windows, else pulse
    --capture SOURCE        audio source

    --hf 500|2300|2750      HF bandwidth (default 2300)

    --call CALL             known call (repeatable)
    --calls FILE            list of known calls, one per line
    --no-blind              only attempt to resolve known calls

    --hf-keying-dir DIR     HF tables for the 2027 waveform, or a named keying
    --waveform W            auto, legacy or 2027 (default: auto)

    --ui-port N             read-only web UI on port N (default: off)
    --ui-addr ADDR          web UI listen addr (default: 127.0.0.1)
    --ui-host NAME          accept as HTTP Host for UI (repeatable)

    --key-idle MIN          max target idle time (default: 30, 0 disables)
    --dump                  dump entire payloads
    --verbose               report unconfirmed blind detections
    --json                  print newline-delimited JSON records
    --log FILE              append UTC-timestamped output to FILE
    --version and --help    guess

## registered mode

run with `skipwave --registered ...` for higher speeds if you have a registered
copy of VARA. it is off unless you give the flag.

the `registered` feature is part of the default build. to leave it out,
build with `--no-default-features` and name the features you want, e.g.
`--features pulse,alsa`.

## copyright

copyright (c) 2026 x0rro
copyright (c) 2026 N1AMD

released under MIT license, see LICENSE
