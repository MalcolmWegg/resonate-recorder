# 64 tracks from Dante Virtual Soundcard

What to set, in this order. Tested with a test driver of 64 inputs on Windows (see `REPORT.md`), not yet with Dante Virtual Soundcard itself or on a Mac.

## The drives

64 tracks at 48 kHz, 24 bit write 9.2 MB each second: **33 GB an hour on every drive**. Always-Record writes the same again. Use an SSD for each; one drive for everything is the most likely thing to fail. Format them as exFAT, NTFS (Windows) or APFS (Mac), not FAT32.

## The computer

1. Network by cable, straight into the Dante switch. Wi-Fi off.
2. On the charger. No sleep, no screen saver, no updates, no backup or cloud sync while you roll.

## Dante Virtual Soundcard

1. **Windows:** stop it, choose **ASIO** as the audio interface (in WDM mode it shows up as many small devices, and the recorder records from one), 48 kHz, 64 x 64 channels, buffer size 512, Dante latency 10 ms, start it.
2. **Mac:** stop it, 48 kHz, 64 x 64 channels, latency 10 ms, start it. Take 48 kHz in Audio MIDI Setup too.
3. In Dante Controller route the 64 sources to it. Every tick must be green, and one device on the network must be the clock leader. The soundcard cannot be that.

Start it before the recorder.

## Resonate Recorder

1. **Mac, first start:** if macOS will not open it: System Settings, Privacy & Security, Open Anyway. Say yes when it asks for the microphone: without that every input is silent.
2. `SETTINGS`, `AUDIO ENGINE`: input `ASIO: Dante Virtual Soundcard` (Windows) or `Dante Virtual Soundcard` (Mac). The green line must say `64ch @ 48000 Hz`.
3. `TRACKS`: `64 tracks`. Take the tick off at `Track 16 listens to LTC` to record input 16 as well. Timecode then comes from the clock of the computer or over MIDI.
4. `I/O MATRIX`: `1:1 STRAIGHT PATCH`. An input chosen for talkback goes to no track.
5. `CART`: `ARM ALL`. It must say `64/64 ARMED`. `H / V` shows all 64 meters on one screen.
6. `SETTINGS`, `DRIVE MIRRORING`: the main and the backup folder, on two drives.
7. `REPORTS & DPC`: `RUN ONE-MINUTE TEST` with everything armed. Wait for READY.

## The test itself

1. Roll one minute, stop, wait for `2 OK`, play it back.
2. Then 10 minutes, then an hour. Let a second recorder run beside it.
3. If it says that sound is missing, note the time and keep `error-log.txt` (`docs/CART_QUICK_START.md` says where it is).
