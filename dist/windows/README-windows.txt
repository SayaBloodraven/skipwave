XaraNext for Windows
====================

xara is a VARA-compatible HF/FM modem. Programs such as VarAC, Winlink Express
and Pat talk to it exactly as they talk to VARA, on the same ports (8300 and
8301, KISS 8100). It is free software under the MIT licence (see LICENSE.txt).
The libraries built into it, and where their source is, are listed in
THIRD-PARTY-NOTICES.txt. xara's own source is in xara-VERSION-src.zip, handed
out beside this one.

This zip holds ready-built programs; nothing else needs installing.

Setup-Guide.pdf walks through it all for VarAC users, step by step: a radio
with its own USB sound card and CAT, or an SDR (such as a Hermes Lite 2) through
virtual audio, the timing settings, and troubleshooting.


Install
-------

1. Unzip this folder anywhere, for example to your Downloads folder.
2. Double-click install.cmd (or run it from a Command Prompt).

That copies the programs to %LOCALAPPDATA%\Programs\xara, adds them to your
PATH, puts "xara" in the Start menu, and creates your settings file
%APPDATA%\xara\xara.conf. Running install.cmd again updates the programs and
never touches your settings.

There are two ways to run the modem; pick one:

- the app, xara-app.exe: a window with the settings, the link's status, Tune
  and what is received:

      %LOCALAPPDATA%\Programs\xara\xara-app.exe

- the console program, xara.exe, which reads xara.conf and shows the same
  things on a web page. Open a NEW Command Prompt after installing so it finds
  xara.

If Windows says "Windows protected your PC", click "More info", then "Run
anyway": the programs are not code-signed.


The app
-------

1. Close VARA if it is running (only one modem can use port 8300).
2. Open xara from the Start menu. On the Settings tab set your call sign, the
   mode, the audio in and out, and under "Radio mode" the PTT (see the PTT
   list below). Tick "Start the modem when xara opens" under App.
3. Let VarAC start it as it starts VARA: in VarAC's settings set "VARA file
   path" to the app's full path, written out:

       C:\Users\YOU\AppData\Local\Programs\xara\xara-app.exe

   VarAC's file dialog only lists VARA's own programs: type *.exe in its
   "File name" box and press Enter, then pick xara-app.exe (not xara.exe), or
   paste the whole path there. Tick "Start modem upon startup": VarAC then
   opens the app, the app starts the modem, and the app closes when VarAC
   quits or disconnects from the modem, as VARA does. Or leave that box
   unticked and open the app yourself before VarAC.


The console program
-------------------

1. Find your radio's sound devices:

       xara --list-devices

2. Edit your settings:

       notepad %APPDATA%\xara\xara.conf

   Set at least:

       call = YOURCALL
       hf = 2300
       capture = <your radio's capture device, as --list-devices shows it>
       playback = <your radio's playback device>
       radio
       ptt = ...                      (see below)

   A piece of a device name is enough if only one device has it.

3. PTT, pick one (the app's PTT list offers the same):

       ptt = vox              your logging/chat program keys the radio over its
                              own CAT (VarAC "PTT: CAT", Winlink Express...):
                              xara sends it "PTT ON" / "PTT OFF" like VARA
       ptt = rts:COM3         RTS on a serial port (Digirig, SignaLink style)
       ptt = dtr:COM3         DTR on a serial port
       ptt = cm108:1209:7388  CM108/CM119 GPIO by USB id (AIOC and similar)
       ptt = rigctld          hamlib rigctld on 127.0.0.1:4532
       ptt = tone             Digirig Lite: a 1000 Hz tone on the right channel
                              keys the radio; the modem plays on the left

   A COM port can only be open in one program: do not give xara the port your
   CAT program uses.


Run the console program
-----------------------

1. Close VARA if it is running (only one modem can use port 8300), and tell
   your program not to start VARA itself (VarAC: Settings > Vara, untick
   "Start modem upon startup").
2. In a Command Prompt, run:

       xara

   It prints the sound devices it opened and "cmd 127.0.0.1:8300" when ready.
   Ctrl-C stops it.
3. Start VarAC (or your program) as usual.


Watch and tune it
-----------------

Add these to xara.conf for a web page with waterfall, S/N, speed, PTT, drive
and Tune, like VARA's window:

       ui-port = 8080
       ui-control
       state-dir = C:\Users\YOU\AppData\Local\xara

Open the http://127.0.0.1:8080/?token=... link xara prints at start. Set TX
drive with Tune and the Drive slider: radio's ALC just moving, or with an SDR,
its TX level out of the red.

Add "monitor" on a line of its own to also see other stations' links, CQs and
beacons (500 and 2300 Hz) on that page, like VARA's monitor.


Good to know
------------

- Windows has to let xara use the microphone: Settings > Privacy & security >
  Microphone > "Let desktop apps access your microphone".
- With SDR software or an audio mixer between xara and the radio, see
  "audio-latency-ms" and "ptt-lead-ms" in xara.conf.
- "registered" in xara.conf turns on VARA's higher speeds: use it only if you
  hold a VARA licence.
- More options: xara --help


Uninstall
---------

Double-click uninstall.cmd. It removes the programs, the Start menu entry and
the PATH entry, and keeps your settings in %APPDATA%\xara.
