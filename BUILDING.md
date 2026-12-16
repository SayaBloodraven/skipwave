# building

the standard build command is this:

    cargo install --locked --git https://github.com/SayaBloodraven/skipwave xara

the rest of the doc covers platform-specific deps and setup quirks.

## linux

on debian/ubuntu:

    sudo apt install libpulse-dev libasound2-dev

on fedora:

    sudo dnf install pulseaudio-lib-devel alsa-lib-devel

then build the usual way. the README covers all the main options for
linux.

## macOS

no additional deps. audio goes through CoreAudio. devices are named by
CoreAudio UID or exact name:

    skipwave --list-devices
    skipwave --call YOURCALL --hf 2300 \
         --capture "USB Audio CODEC" --playback "USB Audio CODEC" \
         --radio --ptt rts:/dev/cu.usbserial-0001

without `--radio`, playback only goes into a virtual device such as
[BlackHole](https://github.com/ExistentialAudio/BlackHole).

you will need to grant `skipwave` microphone access on the first run.

### ptt

serial ports are `/dev/cu.*`. cm108 PTT only works by USB id, e.g.,
`cm108:1209:7388` for an AIOC.

to start skipwave at login, copy the launchd agent, replace YOU in it with your
login name, then load it:

    cp dist/launchd/skipwave.plist ~/Library/LaunchAgents/
    launchctl bootstrap gui/$(id -u) ~/Library/LaunchAgents/skipwave.plist

to stop it (a plain kill gets it restarted):

    launchctl bootout gui/$(id -u)/skipwave

it will ask for microphone access on first launch and on every reinstall.

## windows

needs Rust (rustup, with the MSVC toolchain and Visual Studio Build Tools);
no other libraries. build and install for your user with:

    powershell -ExecutionPolicy Bypass -File dist\windows\install.ps1

or from Command Prompt, in the source folder:

    dist\windows\install

(`install.cmd` runs the same script; add `-NoBuild` to install what
`target\release` and `app\target\release` already hold.)

this puts `skipwave.exe`, `skipwave-monitor.exe`, `skipwave-keygen.exe` and the app
`skipwave-app.exe` in `C:\Skipwave` (added to your PATH), with
a Start menu entry for the app, and creates
`%APPDATA%\skipwave\skipwave.conf` from `dist\windows\skipwave.conf.example` if you
have none. skipwave reads that file on every start.

`scripts\package_windows.ps1` builds the same as a zip to hand out, and, when
Inno Setup 6 is installed (`winget install JRSoftware.InnoSetup`), as a setup
program, `skipwave-VERSION-setup.exe` (from `dist\windows\skipwave.iss`).

ASIO (`--audio asio`) is the `asio` feature: `cargo build --release --features
xara/asio`, and `--features asio` for the app. It needs LLVM for bindgen
(`winget install LLVM.LLVM`; set `LIBCLANG_PATH` to its `bin` if it is not
found), and asio-sys fetches Steinberg's ASIO SDK, or uses the one
`CPAL_ASIO_DIR` names (the source zip has it in `asio_sdk`). The SDK is used
under GPLv3, so a build with ASIO is distributed under GPLv3.
`package_windows.ps1` builds with ASIO whenever LLVM is installed.

audio goes through WASAPI (`--audio wasapi`, the default). Windows converts
skipwave's 48 kHz mono to whatever format each device runs at. devices are named
as `skipwave --list-devices` shows them, or by a piece of the name only one device
has:

    skipwave --list-devices
    skipwave --call YOURCALL --hf 2300 --capture "Microphone (USB Audio CODEC)" --playback "Speakers (USB Audio CODEC)" --radio --ptt rts:COM3

without `--radio`, playback only goes into a virtual cable such as VB-Audio
CABLE or VoiceMeeter. skipwave allows 25 ms more delay for each end that is a
virtual cable. if capture never starts, allow desktop apps microphone access
under Settings > Privacy & security > Microphone.

### ptt

 - `rts:COMn` / `dtr:COMn`: a COM port can be open in only one program at a
   time, so not one that another program also uses for CAT
 - `cm108:VID:PID[:GPIO]`: by USB id only (Windows has no hidraw), e.g.
   `cm108:1209:7388` for an AIOC. the ids are in Device Manager > the device >
   Details > Hardware Ids
 - `rigctld[:HOST:PORT]`: hamlib's `rigctld.exe`
 - `vox`: skipwave keys nothing itself. use this when the program driving skipwave
   keys the radio over its own CAT

### with VarAC, Winlink Express and others

skipwave listens on the same TCP ports as VARA (command 8300, data 8301) and
sends `PTT ON` / `PTT OFF` on the command port as VARA does. a program set to
key PTT itself over CAT (VarAC's "PTT: CAT", over a COM port or TCP) keeps
doing so; run skipwave with `--radio --ptt vox` so it does not key anything as
well. skipwave starts its audio as it sends `PTT ON`, as VARA does; if the start
of each transmission is cut off, set a TX delay in the radio or the SDR software.

### SDR software and audio mixers

if skipwave's audio goes through SDR software (Lyra, Thetis, SDR Console...)
or a mixer (Wave Link, VoiceMeeter...), they hold audio in buffers skipwave
cannot see. if connected QSOs retry a lot at a good S/N, tell skipwave about
that delay with `audio-latency-ms`: your own station's delay, both ways
added together. 50-100 ms is a reasonable first guess for an SDR program;
setting it too high costs a little speed, setting it too low can cost the
link. it helps most when you call; when answering, skipwave can only absorb
about 100 ms of it, so keep the SDR's audio buffers small too.

an SDR's TX/RX switching delay is set in the SDR software: skipwave keys and
starts its audio together, as VARA does, and has no PTT lead (`ptt-lead-ms`
in an old skipwave.conf is ignored with a warning).

such programs usually start VARA themselves. turn that off, or point them at
nothing, and start skipwave yourself before them.

`--audio trusdx` is not ported to Windows yet.

## freebsd

install the deps:

    pkg install rust pkgconf alsa-lib alsa-plugins pulseaudio

then build the usual way. pulse and alsa are both supported. to use
`--radio` with alsa, pin a PCM in `~/.asoundrc`:

    pcm.digirig {
        type plug
        slave.pcm { type oss device "/dev/dsp5" }
    }

then use `--audio alsa --capture digirig --playback digirig`.

### ptt

cm108 PTT needs `hidraw(4)`, not `uhid(4)`: put `hidraw_load="YES"` and
`hw.usb.usbhid.enable="1"` in `/boot/loader.conf`. normally root-only,
to grant the `operator` group access: put the following in
`/etc/devfs.rules` and set `devfs_system_ruleset="skipwave"` in
`/etc/rc.conf`.

    [skipwave=10]
    add path 'hidraw*' mode 0660 group operator

serial PTT uses the `/dev/cuaU*` devices.
