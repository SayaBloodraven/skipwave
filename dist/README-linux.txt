Skipwave for Linux: test version
================================

A modem for ham radio, compatible with VARA HF and FM. This build has not been
tried on the air yet: please tell N1AMD how it does, good or bad, at
https://github.com/SayaBloodraven/skipwave/issues

1. Unpack this folder anywhere and run ./skipwave-app. The first start puts
   Skipwave in your applications menu. It needs a desktop, and PipeWire or
   PulseAudio, which most have.
2. In Settings: your call sign, your radio's USB audio for Audio in and out,
   tick "Radio mode" and choose how to key the radio (PTT).
3. Press Start on the Modem tab. Set your radio's power with TUNE, on a clear
   frequency or into a dummy load.

PTT by a serial port: your user needs access to it, on most systems with
    sudo usermod -aG dialout $USER
and logging in again. PTT by a CM108 sound card needs dist/udev/60-skipwave-ptt.rules
copied to /etc/udev/rules.d.

Programs that use VARA, such as Pat, connect to 127.0.0.1 port 8300.

Without a desktop (a Raspberry Pi in the shack, say) use ./skipwave instead:
./skipwave --help, README.md and dist/ have the rest.
