Skipwave for macOS: test version
================================

A modem for ham radio, compatible with VARA HF and FM. It is new on the Mac and
has not been tried on the air there yet: please tell N1AMD how it does, good or
bad, at https://github.com/SayaBloodraven/skipwave/issues

1. Drag Skipwave to your Applications folder and open it. It is not signed with
   an Apple certificate, so macOS stops it the first time: open System Settings,
   Privacy & Security, scroll down and click "Open Anyway".
2. Allow the microphone when asked. That is macOS's name for any audio input,
   your radio's too. Without it Skipwave hears only silence.
3. In Settings: your call sign, your radio's USB audio for Audio in and out,
   tick "Radio mode" and choose how to key the radio (PTT).
4. Press Start on the Modem tab. Set your radio's power with TUNE, on a clear
   frequency or into a dummy load.

Programs that use VARA, such as Pat, connect to 127.0.0.1 port 8300.
