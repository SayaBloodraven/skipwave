---
title: SKIPWAVE
section: 1
header: User Commands
date: 2026-10-31
---

# NAME

skipwave - VARA-compatible HF/FM modem

# SYNOPSIS

**skipwave** [**--audio** *BACKEND*] **--call** *CALL* **--capture** *SOURCE* **--playback** *SINK*
[*options*]\
**skipwave** [**--audio** *BACKEND*] **--radio --ptt** *PTT* **--call** *CALL* **--capture** *SOURCE*
**--playback** *SINK* [*options*]\
**skipwave** [**--audio** *BACKEND*] **--list-devices**

# DESCRIPTION

**skipwave** is a modem compatible with VARA HF and VARA FM. It supports audio via
ALSA and PipeWire/Pulse on Linux and FreeBSD, and CoreAudio on macOS. It also exposes TCP ports for VARA's command and data
along with KISS for applications such as Pat. See the README for full details.

# OPTIONS

**--config** *FILE*

:   Read options from *FILE*. Any options given on the command line override
    these. Each line in the file is one option without its leading dashes:
    *key* **=** *value*. For example, **capture = plughw:CARD=Device,DEV=0**.
    Repeated keys are treated the same way as repeated options.

    Without **--config**, skipwave reads *$XDG_CONFIG_HOME/skipwave/skipwave.conf* (by
    default *~/.config/skipwave/skipwave.conf*) if it exists.

**--audio** pulse|alsa|coreaudio

:   Audio backend. On macOS, CoreAudio is the default and only backend.
    Elsewhere the default is Pulse if compiled in, otherwise ALSA.

**--list-devices**

:   List capture and playback devices for **--audio**.

**--capture** *SOURCE*

:   Pulse source, ALSA PCM, or CoreAudio device to receive from (required).
    CoreAudio devices are named by UID or exact name.

**--playback** *SINK*

:   Pulse sink, ALSA PCM, or CoreAudio device to transmit into (required).
    Without **--radio**, it must be a Pulse null sink, the ALSA **null** PCM,
    or a virtual CoreAudio device such as BlackHole.

**--tx-buffer-ms** *N*

:   Transmit audio queued ahead of the sound card, in ms. 30-500 (default 40).
    Raise it if skipwave logs playback underruns: try 80, then 160. skipwave times its
    transmissions around the extra delay, but keep it as low as runs without
    underruns.

**--call** *CALL*

:   Initial MYCALL (required; N0CALL is refused).

**--hf** 500|2300|2750

:   Run as VARA HF with this bandwidth (default 2300); not with **--fm**.

**--fm** narrow|wide

:   Run as VARA FM instead of HF.

**--digi** *CALL*

:   FM only: also digipeat for *CALL*.

**--record** *PATH*

:   Record RX, TX, and PTT to FLAC (or WAV if filename ends in .wav).

**--port** *N*

:   Command port (default 8300); data is on *N*+1.

**--kiss-port** *N*|off

:   KISS TCP port (default 8100).

**--persistence** *P*

:   KISS p-persistence, 0 to 1 (default 0.3).

**--addr** *A*

:   Listen address (default 127.0.0.1).

**--drive-db** *D*

:   TX drive in dB, at most 0 (default -5).

**--log** *FILE*
:   Append UTC-timestamped output to *FILE*.

**--quiet**

:   No trace output. Lines are still logged when using **--log**.

**--ui-port** *N*

:   Serve the web UI on port *N*: with bonus data at **/stream**. Off by default.

**--ui-addr** *A*

:   Web UI listen address (default 127.0.0.1).

**--ui-host** *NAME*

:   Also accept *NAME* in the HTTP Host header (repeatable).

**--ui-control**

:   **DANGER** allows a remote web user with the UI token to key the radio,
    make config changes, and generally ruin your day. Be careful when allowing.

**--ui-no-page**

:   No web page: **--ui-port** serves only the desktop app's own window, and
    **--ui-control** is ignored.

**--state-dir** *DIR*

:   Where to keep settings saved from the web UI. Defaults to
    **$STATE_DIRECTORY** when launched with systemd. If not included, settings
    are not saved. Web settings override command line parameters, which
    override config file entries.

**--ui-token** *T*

:   UI secret key required to remotely control the rig. If not supplied, skipwave
    generates a random token and keeps it in *DIR*/ui-token.

**--radio**

:   Transmit over a real radio. Requires **--ptt**.

**--ptt** *PTT*

:   PTT method; requires **--radio**. One of **vox**, **rts:***DEV* or
    **dtr:***DEV*, **cm108:***DEV[:GPIO]*, **cm108:***VID***:***PID[:GPIO]*, or
    **rigctld**[**:***HOST***:***PORT*]. For full details see README.

    **cm108:***VID***:***PID* identifies the device by the 4-digit hex
    USB IDs, which survives a hidraw renumbering. device itself, so it
    survives hidraw renumbering.

**--ptt-tail-ms** *N*

:   Hold PTT for N ms after transmit. 0-1000 (default 100).

**--ptt-max-s** *N*

:   Release PTT after *N* seconds max, 1-120 (default 30).

**--registered**
:   Enable registered speeds. Off unless given.

**--no-registered**
:   Registered speeds off, even when skipwave.conf has a `registered` line
    (the command line is read after the file). The app passes this when
    "High Speed" is unticked.

**--hf-keying-dir** *DIR*

:   Directory holding the HF tables for the 2027 waveform (Binary1.dat,
    Binary2.dat, Binary3.dat, Mod1.dat, Mod2.dat), taken from your own VARA HF
    4.9.1 installation; they are not shipped with skipwave. May instead hold a
    named keying made by **skipwave-keygen**(1). Used in HF mode only.

**--fm-keying-dir** *DIR*

:   Directory holding the FM tables for the 2027 waveform (Binary1.dat,
    Binary2.dat), taken from your own VARA FM 4.4.1 installation; they are not
    shipped with skipwave. May instead hold an FM named keying made by
    **skipwave-keygen**(1). Used in FM mode only. Both directories can be set at
    once, for example in the config file.

**--waveform** *auto*|*legacy*|*2027*

:   Waveform keying. *auto* (default) uses the old waveform until 2027 and
    the new one from 2027 if the keying directory for the mode in use is set,
    as VARA HF 4.9.1 and VARA FM 4.4.1 do. *2027* needs that directory. A
    named keying is used whatever the date, unless *legacy* is given.

**-h**, **--help**, **-V**, **--version**

:   Print the usage or the version and exit.

# EXIT STATUS

**0**

:   Normal exit.

**1**

:   PTT error (including failed release), or audio, device or port error.

**2**

:   Bad command line.

**75**

:   A restart asked for from the web UI could not re-execute skipwave; a service manager
    should start it again.

**101**

:   Stopped after a panic. PTT will have been released.

**130**

:   Stopped by SIGINT, SIGTERM, SIGHUP or SIGQUIT. PTT will have been released

# PLATFORMS

**FreeBSD**

:   ALSA goes through alsa-plugins' OSS PCM. With **--radio**, playback must
    pin a numbered */dev/dspN*. cm108 PTT needs hidraw(4). Serial devices are
    */dev/cuaU\**.

**macOS**

:   CoreAudio only. Grant microphone access when requested. Serial
    devices are */dev/cu.\**. A launchd agent is in *dist/launchd*. It
    requests microphone access on first launch and on each reinstall.

# SAFETY

If you kill with SIGKILL, PTT may not be released!

# FILES

*/etc/skipwave/STATION.conf*

:   The config file of the **skipwave@STATION** system service. Must be readable by the
    **skipwave** user (mode 0640 recommended if it contains **ui-token**).

*~/.config/skipwave/skipwave.conf*

:   The config file of the **skipwave** user service and used when skipwave is run
    without **--config**.

*/var/lib/skipwave/STATION/settings*

:   Settings saved from the web UI for **skipwave@STATION**
    (*~/.local/state/skipwave/settings* for the user service). One *key* **=**
    *value* per line, and the keys are the options without their leading
    dashes.

*/var/lib/skipwave/STATION/ui-token*

:   The web UI token if **--ui-token** is not provided on the command line.
    *~/.local/state/skipwave/ui-token* for the user service.

# ENVIRONMENT

**XARA_UI_TOKEN**

:   The web UI token skipwave passes to itself when it restarts if **--ui-token**
    is not provided on the command line.

**STATE_DIRECTORY**

:   Used as **--state-dir** if that is not included on command line. systemd
    sets it from **StateDirectory=**.

# SEE ALSO

**skipwave-monitor**(1), **rigctld**(1), **pactl**(1), **aplay**(1)

README.md and docs/keying.md in the Skipwave source
