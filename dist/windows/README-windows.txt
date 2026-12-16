Skipwave for Windows
====================

Skipwave is a VARA-compatible HF/FM modem. Programs such as VarAC, Winlink
Express and Pat talk to it exactly as they talk to VARA, on the same ports
(8300 and 8301, KISS 8100). Skipwave's own code is free software under the MIT
licence (LICENSE.txt). This build also includes ASIO, made with Steinberg's
ASIO SDK, which is used under the GNU GPL version 3, so the programs as handed
out are under the GPLv3 (COPYING-GPL3.txt); their complete source, the ASIO
SDK included, is in skipwave-VERSION-src.zip, handed out beside them. The
libraries built in, and where their source is, are listed in
THIRD-PARTY-NOTICES.txt. ASIO is a trademark of Steinberg Media Technologies
GmbH.

Setup-Guide.pdf walks through it all for VarAC users, step by step: a radio
with its own USB sound card and CAT, or an SDR (such as a Hermes Lite 2) through
virtual audio, the timing settings, and troubleshooting. WHATS-NEW.txt
says what changed in this version.


Credits
-------

Skipwave is by N1AMD, written with the help of Claude, an AI model made by
Anthropic. It is based on XaraNext by CowboyPilot, itself built on xara by x0rro
(copyright in LICENSE.txt), and brings in work from the NR5P fork of xara: the Windows port, the desktop app, the
built-in monitor and more. It is compatible with VARA by EA5HVK, and is not made
or endorsed by him: VARA is his.


Install
-------

Either:

- run skipwave-VERSION-setup.exe and click through it, or
- unzip skipwave-VERSION-windows-x64.zip anywhere and double-click install.cmd

Both copy the programs to C:\Skipwave (as VARA goes to C:\VARA), add them to your
PATH, put "Skipwave" in the Start menu, and create your settings file
%APPDATA%\skipwave\skipwave.conf. Installing again updates the programs and
never touches your settings.

If Windows says "Windows protected your PC", click "More info", then "Run
anyway": the programs are not code-signed.

There are two ways to run the modem; pick one:

- the app, skipwave-app.exe: a window with the settings, the link's status,
  Tune and what is received:

      C:\Skipwave\skipwave-app.exe

- the console program, skipwave.exe, which reads skipwave.conf and shows the
  same things on a web page. Open a NEW Command Prompt after installing so it
  finds skipwave.


Coming from xara
----------------

Skipwave was called xara. Installing Skipwave removes an installed xara and
its Start menu entry. Your settings are copied from %APPDATA%\xara and
%LOCALAPPDATA%\xara the first time Skipwave runs, so there is nothing to set
up again; the old folders are left as they were.

In VarAC, change "VARA file path" to the new app (see below): the old path no
longer exists.


The app
-------

1. Close VARA if it is running (only one modem can use port 8300).
2. Open Skipwave from the Start menu. On the Settings tab set your call sign,
   the mode, the audio in and out, and under "Radio mode" the PTT (see the PTT
   list below). Tick "Start the modem when Skipwave opens" under App.
3. Let VarAC start it as it starts VARA: in VarAC's settings set "VARA file
   path" to the app:

       C:\Skipwave\skipwave-app.exe

   VarAC's file dialog only lists VARA's own programs: type *.exe in its
   "File name" box and press Enter, then pick skipwave-app.exe (not
   skipwave.exe), or paste the path above there. Tick "Start modem upon
   startup": VarAC then opens the app, the app starts the modem, and the app
   closes when VarAC quits or disconnects from the modem, as VARA does. Or
   leave that box unticked and open the app yourself before VarAC.


VarAC's VARA monitor (optional)
-------------------------------

VarAC can run a second VARA as a "monitor" (port 8350), to tell it when VARA
traffic is on the frequency. Skipwave can answer that port itself, with what
its built-in monitor hears, so no second VARA is needed:

1. In the app, Settings > Clients: tick "Answer VarAC's VARA monitor on port"
   (8350), with "Show other stations' traffic" ticked under Receive.
2. In VarAC, set the VARA monitor path to:

       C:\Skipwave\skipwave-monitor.exe

   VarAC starts it with no arguments; it then only waits until VarAC quits
   or the main Skipwave closes.
3. Close the old VARA monitor if it is still running: only one program can
   answer port 8350.


ASIO (optional, lower delay)
----------------------------

If your SDR program talks ASIO (ZeusSDR, for one) and you use VB-Audio Matrix,
Skipwave can use ASIO too, skipping the Windows virtual cable's buffering (about
50 ms with VB-Matrix at 3 x 768 samples). VARA cannot do this; it is extra.

1. Most ASIO drivers serve one program at a time, so Skipwave needs its own
   ASIO device: with VB-Matrix, a second VASIO device (say VASIO-64B) while
   the SDR program uses VASIO-64A. Route them to each other in VB-Matrix's
   grid: the SDR's receive audio to the second device's input channel 1, and
   its output channel 1 to the SDR's transmit input.
2. In the app, Settings > Audio and radio: tick "Use ASIO". The device list
   then shows only ASIO devices, one for both directions; pick the second
   VASIO device. Skipwave uses its channel 1, at 48 kHz.
3. Lower "Audio delay" by what the virtual cable added (try 50 ms less).

Untick it to go back to the usual Windows audio devices, which are kept. PTT
by tone (Digirig Lite) needs the usual audio: the app's "PTT by tone" tick
box is greyed out while "Use ASIO" is ticked. From the console:
skipwave --audio asio --capture "VB-Matrix VASIO-64B" --playback "VB-Matrix
VASIO-64B", and skipwave --list-devices --audio asio lists the ASIO devices.


The console program
-------------------

1. Find your radio's sound devices:

       skipwave --list-devices

2. Edit your settings:

       notepad %APPDATA%\skipwave\skipwave.conf

   Set at least:

       call = YOURCALL
       hf = 2300
       capture = <your radio's capture device, as --list-devices shows it>
       playback = <your radio's playback device>
       radio
       ptt = ...                      (see below)

   A piece of a device name is enough if only one device has it.

3. PTT, pick one (the app's PTT list offers the same; the tone is the app's
   "PTT by tone" tick box):

       ptt = vox              your logging/chat program keys the radio over its
                              own CAT (VarAC "PTT: CAT", Winlink Express...):
                              Skipwave sends it "PTT ON" / "PTT OFF" like VARA
       ptt = rts:COM3         RTS on a serial port (Digirig, SignaLink style)
       ptt = dtr:COM3         DTR on a serial port
       ptt = cm108:1209:7388  CM108/CM119 GPIO by USB id (AIOC and similar)
       ptt = rigctld          hamlib rigctld on 127.0.0.1:4532
       ptt = tone             Digirig Lite: a 1000 Hz tone on the right channel
                              keys the radio; the modem plays on the left

   A COM port can only be open in one program: do not give Skipwave the port
   your CAT program uses.


Run the console program
-----------------------

1. Close VARA if it is running (only one modem can use port 8300), and tell
   your program not to start VARA itself (VarAC: Settings > Vara, untick
   "Start modem upon startup").
2. In a Command Prompt, run:

       skipwave

   It prints the sound devices it opened and "cmd 127.0.0.1:8300" when ready.
   Ctrl-C stops it.
3. Start VarAC (or your program) as usual.


Watch and tune it
-----------------

Add these to skipwave.conf for a web page with waterfall, S/N, speed, PTT,
drive and Tune, like VARA's window:

       ui-port = 8080
       ui-control
       state-dir = C:\Users\YOU\AppData\Local\skipwave

Open the http://127.0.0.1:8080/?token=... link Skipwave prints at start. Set
TX drive with Tune and the Drive slider: radio's ALC just moving, or with an
SDR, its TX level out of the red.

Add "monitor" on a line of its own to also see other stations' links, CQs and
beacons on that page, like VARA's monitor. It listens at the bandwidth VarAC
sets for its monitor (500 Hz), or else Skipwave's own. It is the part of
Skipwave that needs the most CPU; leave it off on a small PC.


Good to know
------------

- Windows has to let Skipwave use the microphone: Settings > Privacy &
  security > Microphone > "Let desktop apps access your microphone".
- With SDR software or an audio mixer between Skipwave and the radio, set the
  audio delay ("audio-latency-ms" in skipwave.conf).
- Skipwave keys and starts its audio together, as VARA does, so there is no
  PTT lead. If your radio or SDR needs time to switch to transmit, set that
  in the radio or the SDR software.
- "registered" in skipwave.conf turns on VARA's higher speeds: use it only if
  you hold a VARA licence.
- More options: skipwave --help


Uninstall
---------

Settings > Apps > Skipwave > Uninstall if you used the setup program, or
double-click uninstall.cmd from the zip. Either removes the programs, the
Start menu entry and the PATH entry, and keeps your settings in
%APPDATA%\skipwave.
