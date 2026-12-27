# Changelog

## Unreleased

- the app's settings can turn the web UI off (`--ui-no-page`): no browser can
  open it then, on this computer or another. The app's own window still reads
  the modem through that port, on this computer only
- the app with its window also for macOS (CoreAudio, as `Skipwave.app`) and in the
  Linux downloads. Neither has been tried on the air yet

## Skipwave 1.5.0

- the waterfall's band lines bend to the station being received, as VARA's do,
  and are back in place the moment it is done; the bend scrolls away beside the
  station, with its offset written there. The web UI's lines do the same
- the AFC reading goes as soon as a station is done, as VARA's does, in place
  of 15 s later
- the app no longer puts the first audio device in the list in place of a saved
  one that is missing: a transmission could have gone to the speakers. It says
  which device isn't connected and does not start until it is there or another
  is chosen
- a second Skipwave with its own web UI port no longer shows the first one's
  waterfall and readings in its window
- telemetry: the status message has "following", whether a station is being
  received at the "afc" offset now
- the app window and the web page are asked "still there?" by the clock, not by
  counting updates: on a badly slowed computer the question could come too late
  and a live window be dropped, to connect again a second later

## Skipwave 1.4.21

- the app's title bar shows the version, "Skipwave 1.4.21"

## Skipwave 1.4.20

- the app closed while minimized, as VarAC's "Disconnect modem" can leave it,
  opens again at the size and place it had before. Windows gives a minimized
  window no size, and that was saved: it came back 64 points square in a corner
  of the screen. One already saved so opens at the usual size

## Skipwave 1.4.19

- a slow frame (levels 1 to 3) that fails to decode is tried again closer to
  where it was found, 2 and 4 samples either side as well as 6 and 12.
  KC0TAF's beacon on 2026-12-25, which VARA read, decoded only 1 to 3 samples
  before that place, a window of about a millisecond, and every try missed it
- an announced slow frame is also searched for half a bin up (12 Hz at level 1,
  23 Hz at 2 and 3), where one that lies between two bins has its pilots
  whole. In a test at the limit of hearing, 22 of 60 such frames are read,
  where it was 2; on a bin it is 27
- replayed over 97 hours of recordings on 40 and 20 m, this reads 16
  broadcasts more than 1.4.18 and loses none
- the traffic monitor remembers each side's frequency offset where a link's two
  stations are more than 5 Hz apart, and listens for a data frame where its
  sender was last heard. It followed whichever station it heard last, and
  missed slow frames of the other

## Skipwave 1.4.18

- an announced slow frame (levels 1 to 3: beacons and broadcasts) is read with
  12 of its 24 pilots on their tone, where it took 14. A frame that lies
  between two frequency bins loses pilots in both: KB3PCY's beacon on
  2026-12-23, which VARA read, had 13 and decoded with room to spare. The
  weaker places are searched for apart from the others, only outside a link
  and only where a frame was announced, and count only if they decode
- replayed over 80 hours of recordings on 40 and 20 m, this reads 13
  broadcasts more than 1.4.17 and loses none

## Skipwave 1.4.17

- announcements of beacons and broadcasts are heard whatever station was heard
  before. The receiver listening for them kept the last station's frequency
  offset, and a shift of 2 Hz lost KG9B's on 2026-12-24, which VARA read. They
  now have a receiver of their own, which stays on the nominal frequency, and
  each announced frame is read by another, tuned to its station
- announcements are searched for every 3 Hz rather than every 12. At the limit
  of hearing, one that fell between two steps was heard 15 times in 40, now 32
- a slow frame (levels 1 to 3) that fails to decode is tried again at 24 places
  around the one found, up to 12 samples and a quarter of a tone away. Near the
  limit, being off by a few hertz was enough to lose it
- replayed over 80 hours of recordings on 40 and 20 m, all this reads 34
  broadcasts more than 1.4.16 and loses one
- between links, the receiver waiting for a caller no longer keeps the last
  partner's frequency offset

## Skipwave 1.4.16

- a slow frame (levels 1 to 3: beacons, broadcasts, slow link frames) that
  another station lies on top of is read more often. One that fails to decode
  is tried once more with every symbol given the same say. Before, an overlap
  too weak or too long for the burst weighting to set aside outvoted the clean
  symbols. Five beacons VARA read were lost that way on 40 m between
  2026-12-20 and 22 (VP9NM, K8SRR, N9PMI, N9XG, K0RVW); replayed, all five are
  read. Over 18.6 hours of other recordings, 40 and 20 m, it reads 12
  broadcasts more than 1.4.15 and loses none. A frame that decodes the first
  time is untouched

## Skipwave 1.4.15

- a beacon heard without its announcement is no longer searched for on the
  last station's frequency. The receiver that reads them added each frame's
  leftover frequency error to its tuning, so one station's offset was carried
  into the next station's weak beacon: WA2FHX on 2026-12-17, right after
  W0KDE, which VARA read. Replayed over 18.6 hours of 40 m recordings it
  reads three beacons more (WA2FHX, K9AHO, KD6HWZ) and loses none
- a link frame read only on the burst second look of 1.4.13 says so in the
  log ("burst: 1 read on a second look"), so the rescues can be counted on
  the air

## Skipwave 1.4.14

- broadcasts are read while a caller is awaited. A connect request is
  answered, then the station waits 30 s for the caller's first frame, and
  read nothing else meanwhile. Requests at the edge of hearing are sometimes
  noise: on 2026-12-16 one at -15 dB cost the beacons of KJ7RDY and W6DAS,
  which VARA read. Replayed from the recording, both are now read. A caller
  still comes first: the link comes up at the same moment as before
- the speed gauge shows the level of the last frame together with its
  bitrate. Between links it stayed at level 1 whatever came in. It goes back
  to rest 15 s after the last broadcast
- the AFC reading between links is how far off frequency the last broadcast
  was. It followed the link's receiver alone, which reads no broadcasts

## Skipwave 1.4.13

- a burst of another station's signal on top of a faster link frame (PSK and
  OFDM, level 4 and up at 500 Hz) loses fewer of them. A frame that fails to
  decode, and has a stretch of 0.3 s or more standing 4 dB above the rest, is
  decoded once more with its strong parts all but left out. A frame that
  decodes the first time is untouched, so fading costs nothing. Over 20 hours
  recorded off the air on 40 and 20 m it read 7 link frames more than 1.4.12
  (388 against 381), lost none, and read the same broadcasts. The second look
  takes under 4 ms

## Skipwave 1.4.12

- announcements of broadcasts right at the edge of hearing are found more
  often. The search steps twice as finely in time, so one that is just strong
  enough is found wherever it falls against the steps (in simulation 47%
  against 36% at -15.5 dB; none found in an hour of noise by either). KD0REX's
  beacon of 2026-12-15 was missed by the monitor for this alone
- in a link, another station's frame that starts just before the partner's and
  fails to decode no longer hides the partner's
- AFC and speed gauges beside the needle meter, in the app and the web UI; a
  tick box puts the plain figures back. The needle meter's reading says RX or
  TX
- the log has each broadcast handed to the KISS host (VarAC) in full, as
  "< KISS cmd 02 20 B ...", to compare with another modem's copy
- credits: XaraNext by CowboyPilot, which Skipwave started from, was not named

## Skipwave 1.4.11

- a short burst of another station's signal on top of a 500 Hz frame no
  longer sinks it. Symbols that come in far louder than the rest of the
  frame (9 dB above its typical symbol) are taken for the other station and
  count for next to nothing, as if missing, instead of feeding the decoder
  confident wrong bits. On 2026-12-15 KC4AP's beacon had 3/4 s of a signal
  15 dB above it near its end and was lost; VARA read it. Replayed from the
  recording, it now decodes. Weak frames in noise and in HF (Rayleigh)
  fading decode as before. FSK levels (1 to 3), links and broadcasts alike
- the receive level reads "-20 dB · good", without "on VARA's scale"
- a needle meter: one arc shows the receive level on VARA's scale and, while
  transmitting or tuning, the transmit level. It takes the place of the two
  bars in the app and the web UI; a tick box under it brings the bars back

## Skipwave 1.4.10

- up to three announced broadcasts are read at once, each by its own receiver.
  An announcement that came while the broadcast before it was still awaited was
  passed over ("unproto ignored"): during a Path Finder request on 2026-12-15,
  where several stations answer together, five of four minutes' replies were,
  one of them a reply VARA read. A frame two receivers both find is handed over
  once. The monitor reads them the same way. Links are unchanged

## Skipwave 1.4.9

- after a frame that fails to decode, a broadcast is searched for again from
  just after it, not a frame's length later. Another station's frame starting
  a fraction of a second before a beacon took the search, failed, and hid the
  beacon (in simulation: 0 of 12 read with the other frame as strong as the
  beacon, starting 0.05 or 0.15 s earlier; now 12 of 12). On 2026-12-14 VARA
  read broadcasts Skipwave lost under another link's frames. Broadcasts and
  the monitor's broadcast receivers only: a link's receiver is unchanged. A
  frame much stronger than the beacon over most of it still hides it

## Skipwave 1.4.8

- a broadcast is delivered when its frame decodes even though the control
  frame announcing it was lost. In the night of 2026-12-13 33 beacons and
  short messages arrived that way, whole and with a good CRC; the
  monitor showed them as a link's data and VarAC never got them (VARA
  4.9.3, fed the same audio, delivered 6 of the 33). Covers broadcasts that
  fit one level 2 frame, which is VarAC's beacons and short messages. A link's
  frames and the pieces of longer broadcasts are told apart and left alone.
  Each is logged: "rx unproto without its header"

- after an announcement the frame is looked for from where it ends, not from
  over a second earlier. A false sync in that second held the search off past
  the real frame: 11 of 2800 strong simulated beacons were lost, now none

## Skipwave 1.4.7

- each broadcast the host hands over on the KISS port is logged with a short
  preview: "host KISS cmd 02, 20 B: VarAC beacon N1AMD EN83FB", or an AX.25
  message as sender, addressee and text. On 2026-12-10 VarAC sent a second,
  two-frame broadcast right after an Advanced beacon, and nothing showed what
  it was. Skipwave never starts a broadcast itself; now the log says what it
  was asked to send. (Checked against VARA HF 4.9.3: it reports PENDING and
  CANCELPENDING around its own KISS broadcasts too, so VarAC's "incoming
  connection request" during one is not a Skipwave fault)

- the waterfall's colours start from the noise inside the radio's filter. With a
  receive filter narrower than the waterfall (1216-1775 Hz of 3000) most of a
  row is the filter's stopband, which was taken for the noise, and the band
  noise inside was drawn white. Rows from a receiver muted during transmit no
  longer move the level either. Display only: decoding is unchanged

## Skipwave 1.4.6

- the built-in monitor no longer pins a new caller's session header on the
  link it was already following: when it had missed a caller's connect
  frames, the header showed as "IV3VLN → KI5IXX" (seen on air 2026-12-10),
  the answerer of the link before, which reads as if Skipwave answered
  someone else. A header from another caller now ends that link ("ended
  (new connect)") and starts a new one. The modem was never affected

## Skipwave 1.4.5

- the log says why Skipwave closed, which it never did: "skipwave-app:
  closing: VarAC disconnected from the modem", "... the window was closed",
  "... the program that started it quit", or "the modem stopped by itself"
  with its exit code. A crash is written to the log file too ("PANIC in
  thread ..."): a windowed program's error output goes nowhere, and Windows
  keeps no record of a program ending itself
- each connection to the command, data, monitor and KISS ports is logged, and
  how it ended: closed by the client, by the modem, or with an error. So a log
  shows which side let go first

## Skipwave 1.4.4

- the last of the PTT lead is gone: the audio log's TX path line no longer
  lists "lead 0", and the code that could delay the audio is removed

## Skipwave 1.4.3

- the built-in monitor decodes one bandwidth, not two: the one VarAC sets on
  its monitor port (BW500), else the modem's own, and it switches when that
  changes ("monitor: now listening at N Hz"). Each decoder costs a core's
  worth of searching on a busy band; on 20 minutes of busy 20 m audio the
  2300 Hz one took 33% of a core, and its 135 key searches found nothing

## Skipwave 1.4.2

- the built-in monitor uses far less CPU: before searching all 16.7 million
  scrambler states for an unknown link's key, it checks that the signal
  hops across the control comb's blocks as a frame does. A steady carrier,
  or 500 Hz traffic under the 2300 Hz comb, stays in one block; on the air
  those were nearly all the searches, and found nothing. On 4 minutes of
  band audio: 500 Hz 47 searches to 12 and 84 to 35 CPU seconds, 2300 Hz
  41 to 24 and 83 to 59, the same lines decoded. Real frames of every code,
  role and bandwidth pass the check, with frequency errors to ±5 tones
- `crates/xara-phy/tests/rx_cost.rs` (ignored): the HF receiver's CPU per
  second of audio, idle and decoding

## Skipwave 1.4.1

- PTT lead is gone (`--ptt-lead-ms`, the app's and the web UI's "PTT
  lead"): Skipwave keys and starts its audio together, as VARA does, and a
  lead had stopped Winlink gateways taking the header. An old
  `ptt-lead-ms` in skipwave.conf, on the command line or in the web UI's
  saved settings is ignored, with a warning in the log; a radio or SDR
  that needs time to switch to transmit sets that delay itself. PTT tail
  and the audio delay stay
- the app's Monitor tab: the UTC times no longer flicker between two
  seconds. The modem-to-UTC offset was worked out afresh at every repaint
  from a modem clock that only moves with each status; it is now set when
  a status arrives and held

## Skipwave 1.4.0

- the app draws what the web UI did: the Modem tab has the waterfall (with
  the passband and a frequency scale), the S/N history and the
  constellation, and the new Monitor tab, in place of the Web UI tab, lists
  the stations the built-in monitor hears and their frames. "Open the web
  UI" beside the ports still opens the page in a browser
- the app's window opens as big and where it was left; the first time, at
  740 x 800. The status grid's captions no longer wrap

- the app: PTT by a tone on the right channel (Digirig Lite) is a tick box
  under radio mode, "PTT by tone", instead of an entry in the PTT list;
  a saved tone choice comes over ticked. Greyed out while "Use ASIO" is
  ticked, since the tone needs the usual Windows audio
- docs: keep PTT lead at 0 ms when the client keys over CAT
- the app's "High Speed" unticked now means unregistered even when
  skipwave.conf has a `registered` line: the app passes the new
  `--no-registered`, which the command line can give after the file
- HF 2300/2750 links to VARA Winlink gateways connect: the session header
  asks for replies in F0, as VARA's does, and the wait for the gateway's
  answer is sized for that F0 reply, so Skipwave no longer sends a REQ over
  the gateway's BREAK. First link with W6IDS (RMS Trimode) at 2300 Hz on
  2026-12-02. With PTT keyed by the client over CAT (VarAC, Winlink
  Express), keep PTT lead at 0 ms, as VARA keys: with a lead of 0.3 to 1 s
  the gateway never took the header
- XaraNext is now Skipwave, so it is not mistaken for xara or for VARA. The
  programs are `skipwave`, `skipwave-monitor`, `skipwave-keygen` and the app
  `skipwave-app`; the settings file is `skipwave.conf` in a `skipwave` folder
  (`%APPDATA%\skipwave`, `~/.config/skipwave`), and the app's and the web UI's
  state in `%LOCALAPPDATA%\skipwave` (`~/.local/state/skipwave`). The first
  time Skipwave runs it copies the settings from the `xara` folders, and
  points a `state-dir` in them at the new folder; the old folders are left as
  they were. Options, config contents, ports and what VARA clients see are
  unchanged, as are keyings (`xara-keying.txt`), recordings and the `XARA_`
  environment variables. The code's crates keep xara's names
- Windows: `skipwave-1.4.0-setup.exe` and the zip install to
  `C:\Skipwave`, as VARA goes to `C:\VARA`, and remove an installed xara (its
  folder, Start menu entry and PATH entry); the setup program replaces xara's
  entry in Settings > Apps. Point VarAC at `skipwave-app.exe`
- a received data frame that says it is the last of its transmission is handed
  on as soon as it decodes. Until now the receiver watched the air after each
  frame for a second one, and signals there (other stations on a busy
  frequency, noise on a weak link) held a frame decoded right back a whole
  frame's length, 5.3 s at 500 Hz level 1, past the sender's request for an
  answer, so it was answered as missed and sent again (seen on a weak link with
  ZS4WW on 14.105, and likely the AK6ST link's NACKed frames that decoded)
- Windows: ASIO beside the usual audio (`--audio asio`, the `asio` build
  feature; the app's "Use ASIO", which then lists only ASIO devices, one for
  both directions). One driver for capture and playback, channel 1, 48 kHz,
  the driver's own buffer size, sample formats 16/24/32-bit and float.
  Listing the devices reads their names only; no driver is loaded. Built
  through asio-sys with Steinberg's ASIO SDK 2.3.4 under GPLv3 (building needs
  LLVM): the Windows zip and setup made with it are GPLv3, carry
  COPYING-GPL3.txt and the ASIO notices, and the source zip carries the SDK.
  Skipwave's own code stays MIT. Not yet tried with a live ASIO stream
- the monitor keeps every station heard naming itself (CQs, callers' session
  headers, VarAC beacons with their grid squares) in `heard-calls.txt` in the
  state folder, across restarts, and names answering stations' `#hash`es from
  it from the start; the list grows with every session. Only calls stations
  send of themselves are kept
- BUSY stays on while the built-in monitor follows another station's link,
  through the link's quiet turns, until the link ends or 15 s after its last
  frame, so VarAC does not beacon or call into it (it beaconed into CT2GXK's
  link on 14.105, 2 ms after one of its frames); only while idle
- VarAC's VARA monitor without a second VARA: `--vara-monitor-port 8350` (the
  app's "Answer VarAC's VARA monitor") has the modem answer VarAC's monitor
  port as VARA's monitor does (recorded between VarAC and VARA 4.9.3's
  monitor): OK to its BW500, BUSY, a `BITRATE … RX` line for every VARA frame
  heard from any station (the built-in monitor's), IAMALIVE, nothing on the
  data port. VarAC's monitor path points at `skipwave-monitor.exe`, which,
  started with no arguments by a program (VarAC), only waits for it to quit,
  or for the main Skipwave to close (VarAC's "Disconnect modem" closes the
  main modem and leaves its monitor running)
- the app's TX drive slider sends only a new value while it is dragged, and
  saves it once let go; the modem logs a drive change only when the drive
  changes (dragging once logged the same "ui drive" line over and over, and
  saved the settings on every repaint)
- the monitor times a link from its earliest frame to its latest: a link once
  "ended after -10.0 s" when its frames arrived out of order
- the constellation box labels a beacon, CQ or KISS frame 500 Hz, its real
  bandwidth, when the monitor's 2300 Hz decoder drew it (it read "2300")
- the receiver's noise floor leaves out silence from the radio: an SDR that
  mutes its receiver while this station transmits (ZeusSDR, with its resume
  delay) put it near zero, and then plain noise after every weak frame looked
  like a second frame, holding each one back a whole frame's length and
  answering it as missed (K7QB's text at 500 Hz level 1, 5.3 s a frame)
- the RX meter in the app, the web UI and the monitor page reads on VARA's
  scale, with VARA's zones (yellow below -34.5, green to -4.5, red above): VARA's
  VU meter reads the same audio about 17.3 dB above its RMS level in dBFS,
  measured side by side with VARA HF 4.9.3. The app's meter says whether the
  level is good, low or too hot. Until now the meter showed dBFS with no zones,
  so a level VARA called too hot looked fine
- credits: the README, the Windows README, the setup program's first page,
  `--help` and the app's Settings tab name xara by x0rro, the NR5P fork, and
  VARA by EA5HVK (and that Skipwave is not made or endorsed by him)
- Linux and macOS: the systemd units, sysusers, udev rule, launchd agent, man
  pages and release files are renamed to match (not tested on those systems
  after the rename)

## XaraNext 1.3.1

- Windows: a setup program, `xara-1.3.1-setup.exe`, beside the zip. It
  installs for the current user without an administrator prompt, into the
  same folder as the zip's installer, with a Start menu entry, PATH (a
  checkbox) and an optional desktop icon, and shows in Settings > Apps with
  an uninstaller. It waits while the installed xara runs, and never touches
  an existing xara.conf
- `xara-app` has its own icon, an antenna, in Explorer, the Start menu and
  the taskbar; on the taskbar its wave lines show while the modem runs and
  go when it stops
- received data as text: the web UI's new Received box shows what links send
  this station (chat as text, binary and Winlink's compressed blocks as a
  one-line summary, connected and disconnected markers), and with `--monitor`
  other stations' links, their text and CQs. The host programs still get the
  bytes unchanged. VarAC beacons show as call and grid square, VarAC's
  broadcast messages as sender â†’ addressee: text, a beacon or marker after a
  link's text starts its own line, and a connect call heard with nothing after
  it leaves no "ended" line. After the NR5P fork's `rxtext`
- `xara-app` (app/): the modem with a window for Linux and Windows: settings,
  live link status, Tune with live TX drive, received text and log, the web
  UI a click away. After the NR5P fork's Linux app; on Windows it also offers
  the tone PTT and lists COM ports. Its Settings tab holds the settings, the
  Modem tab the status, whose line names the bandwidth the modem is at now
  (VarAC's BW500 included). The Windows zip and installer include it, with a
  Start menu entry. Started by VarAC (or another program), it closes as VARA
  does: when that program quits, and when it disconnects from the modem
  ("Disconnect modem", which sends no command), closing the KISS connection
  at once as VARA does; a copy started while the last one still holds the
  port waits for it, for up to 15 s
- the log file (`--log`, the app's "Keep a debug log") records the bytes on the
  data port both ways (`< data` to the host, `> data` from it), escaped onto one
  line, so garbled data a host reports can be traced to one side or the other
- `crates/xara-ffi`: the modem embedded in an app, from Rust or C
  (include/xara.h): start, stop, Tune, TX drive, log lines and received text.
  The modem itself moved from the `xara` command into the library
  (`xara::daemon`) so an app can run it; the command behaves as before
- xara says when its capture keeps repeating the same audio, which is what a
  virtual cable hands over once its source has stopped (an SDR program's
  virtual audio no longer running), and says so again when it is live; until
  now that showed only as a frozen waterfall or a burst of clipping warnings
- `--ptt tone[:HZ]` (`ptt = tone` in the config): PTT by a tone on the right
  audio channel while keyed, the modem on the left, for the Digirig Lite
  (default 1000 Hz). Windows (WASAPI) plays it in stereo, the tone queued
  with the audio sample for sample so it covers each transmission from the
  PTT lead to its last sample. after the NR5P fork's Core Audio and AAudio
  version
- `--monitor`: the passive VARA HF decoder built into the modem, on its own
  audio, at 500 and 2300 Hz (and 2750), like VARA's monitor. heard links, CQs
  and beacons go to the console and log, the web UI's new Heard panel and
  its log; `--monitor-call CALL` names calls it may hear. it never delays
  the modem: it drops audio instead and says so. after the NR5P fork's
  passive decoder
- monitor: one line per transmission when several decoders hear it; VarAC
  beacons shown as call and grid square, and their stations listed in Heard;
  answerer hashes (`#XXXXXX`) named once their call is heard in the clear.
  the web UI shows the monitor in its own box beside the log
- monitor: beacons and CQs are shown about a second after they end instead
  of ten; the link receiver's copy of a broadcast frame is no longer shown as
  a link's data or pinned on an answerer (the phantom "#197FB5" that counted
  every beacon); nor does the 500 Hz decoder turn a 2300 Hz beacon into a
  CONNECT to a made-up answerer ("#CD809D") with data and a link end; the
  same frame from two decoders is still shown once when one runs behind
- web UI: the waterfall no longer draws a line across its whole width when
  the page falls behind and audio for it is dropped; it starts afresh after
  the gap, and has 3 s of slack instead of 0.6 s
- Windows: the console says when the receive audio is clipping or Windows
  lost capture audio before xara got it
- web UI: a Constellation box beside the S/N history shows the symbols of
  each data frame received, drawn after the frame as VARA does: two
  bands for FSK, two blobs on a diagonal for BPSK, four for QPSK, a grid for
  QAM; coloured by the frame's S/N as VARA's are (green from -10 dB, yellow
  from -16 dB, red below), with the S/N and whether it decoded above the
  box. Out of a link it draws what the built-in monitor hears from other stations, labelled with the decoder's
  bandwidth and the caller when known. FSK's bands stay flat however the
  signal's strength changes across the frame, and fill the box when the frame
  is clean, as VARA's do (allowing for the noise in the losing tone); noise
  still shows as a cloud
- web UI: the capture and playback devices are drop-downs listing the
  computer's devices (a saved one that is missing shows as "not found");
  on Windows, device names with spaces and brackets can be saved
- web UI: a Modulation tile names the waveform of the current speed level
  (FSK, "N carriers Â· QPSK", "OFDM N carriers Â· 16QAM"); from the NR5P fork
- `--audio-latency-ms N` (also `audio-latency-ms = N` in the config, and
  "Audio delay outside xara" on the web UI): allows for audio delay that
  xara cannot measure, such as SDR software or an audio mixer between xara
  and the radio. give your own station's delay, both ways added together.
  transmissions start that much earlier, replies are expected that much
  later, and PTT holds until the audio is out; no silence is added (unlike
  `--ptt-lead-ms`). in simulation a calling station absorbs several hundred
  ms this way, an answering one about 100 ms (it cannot answer before it has
  heard the call), and a value set too high costs a little speed, not the
  link. after the NR5P fork's option of the same name
- BUSY no longer trips on plain noise when the radio's passband slopes: the
  tone detector learns the receiver's noise shape while the channel is clear
  and divides it out. from the NR5P fork, where an FTDX3000 went from false
  BUSYs every few seconds to almost none, with real beacons still caught
- Windows: native build. audio through WASAPI shared mode (`--audio wasapi`,
  the default there), with Windows converting to and from each device's
  format; serial PTT on COM ports (`rts:COM3`), CM108 PTT by USB id (hidapi),
  rigctld and vox. Ctrl-C, Ctrl-Break and closing the console stop xara
  cleanly. config in `%APPDATA%\xara\xara.conf`; `dist\windows\install.ps1`
  builds and installs for the user (`install.cmd` runs it from Command
  Prompt). see BUILDING.md. thanks to the NR5P fork,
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

