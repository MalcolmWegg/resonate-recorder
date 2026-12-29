# Windows Hardware & On-Set Field-Test Verification Checklist

Per **Q60 (`docs/DECISIONS_Q31_Q60.md`)**, public open-source **`v1.0.0`** is held until Milestones 1–7 are complete **and** every applicable hardware check below is signed off on real Windows cart hardware.

Record Date, Tester, Windows Build, Laptop/Cart CPU, and Interface Firmware for each run.

---

## 1. Windows Installer, Portable USB & Privacy Verification

- [ ] **Clean Install:** Install `Resonate.Recorder_<ver>_x64-setup.exe` on clean Windows 10/11 x64; verify Start Menu shortcut, desktop launch, and clean Add/Remove Programs uninstall.
- [ ] **NSIS Setup:** Verify per-user and per-machine install modes on `-setup.exe`.
- [ ] **Portable USB Zero-AppData Audit:** Extract `-win64-portable.zip` (with `portable.flag`) to a USB drive, launch, change Settings, save a `resonate-profile.json`, and download `tiny.en` Whisper model. Confirm **0 files created** in `%LOCALAPPDATA%\ResonateRecorder` or `%APPDATA%`.
- [ ] **Strict Studio NDA Mode (Q54):** Record to a removable SSD, turn STRICT NDA MODE on, restart once, name tracks, mark up sides, roll. Eject the SSD: the names are in no file under `%LOCALAPPDATA%` or `%TEMP%`. Start without it: the app says so and shows default names. With it: all is back.
- [ ] **Silent Update Check (Q27/Q28):** Verify non-blocking `Update Available` badge appears when pointed at a newer release JSON, degrades silently when Wi-Fi/Ethernet is unplugged, downloads nothing before `YES, INSTALL`, and sends zero telemetry headers (confirmed via Wireshark/Fiddler).
- [ ] **Install Update:** With a copy from `-setup.exe`: `CHECK FOR UPDATE`, `INSTALL UPDATE`, `YES, INSTALL`; the app closes and comes back as the newer build, with settings and takes. Locked while recording; saying no to Windows leaves the old build.
- [ ] **SHA-256 Checksums:** Verify `SHA256SUMS.txt` matches every `.exe` and `.zip` artifact.

---

## 2. Real Windows Audio Hardware (ASIO, Dante & WASAPI)

- [ ] **Dante Virtual Soundcard (DVS) — 64ch @ 48 kHz:** Record 64 ISO channels simultaneously for 30+ minutes; verify zero XRUNs, clean BWF track names, and bit-exact Primary/Backup SHA-256 match.
- [ ] **Dante Virtual Soundcard (DVS) — External 96 kHz Clock Mismatch (Q10):** Switch DVS to 96 kHz while project is 48 kHz; verify the red `WRONG SAMPLE RATE` banner or a restart of the driver at the right rate.
- [ ] **RME ASIO (Babyface / Digiface / Fireface):** Verify 128 & 256 sample buffer stability, the DPC pill in the top bar below `1.0 ms`, and real-time 60fps Canvas metering without UI stutter.
- [ ] **Sound Devices USB / Scorpio / 8-Series / MixPre:** Verify multi-channel capture, pre-roll accuracy, and LTC alignment.
- [ ] **Driver Out of Step (Focusrite, RME, DVS):** While a take rolls on the `ASIO:` line, (1) set another sample rate in Windows or in the maker's panel, (2) set the smallest buffer and load the computer (video, browser, Wi-Fi) for 10 minutes, (3) press `Ctrl+Shift+D` twice. Note each `AUDIO INPUT RESTARTED` with its reason and the length of the silence. In 30 minutes without load there must be none.
- [ ] **3-Mode DVS Headphone Monitoring:** Verify independent WASAPI headphone out (laptop jack / USB DAC) while capturing ASIO, AND bidirectional DVS Ch 1–2 monitor return.
- [ ] **Comms Isolation (Q62):** Confirm `PRIVATE LINE (PL)` reaches Boom Op IFB ONLY and prints **digital silence (`-∞ dBFS`)** on all recorded ISOs, Mix L/R, and Video Village. Set the mic at `I/O Patch → Outputs → TALKBACK MIC`; try tap (latch), hold (push-to-talk), `F7`/`F8`, and touch.
- [ ] **Talkback Mic Refusals:** Confirm PL is refused with a reason when no mic is chosen, when IFB 2 is unpatched, and when IFB 2 shares an output with another bus.

---

## 3. Timecode, Sync & Auto-Roll Hardware

- [ ] **Hardware LTC Lock (Tentacle Sync / Ambient Lockit):** Verify continuous lock and exact `BEXT TimeReference` sample offset across `23.976`, `24`, `25`, `29.97 DF`, `29.97 NDF`, and `30` fps.
- [ ] **Auto-Roll + 5s Pre-Roll (Q9):** Trigger recording from camera/TC generator run-start; confirm WAV starts at `TC_start - 5 s` with a valid WAV `cue ` marker at `TC_start`.
- [ ] **Mid-Take LTC Cable Unplug (Q7):** Pull LTC cable while rolling; verify recording NEVER stops, TC badge turns amber `LTC LOST — FREE-RUN`, clock continues smoothly, and Sound Report logs the event.
- [ ] **LTC OUT After a Restart:** With LTC OUT on, quit and reopen, then force-kill and reopen; confirm timecode returns by itself on the same output at the right time, and that headphones, mix and IFB stay silent until HW OUT is pressed.
- [ ] **2-Hour Drift:** Record LTC on a track for 2 hours and compare it at the end with the timecode of the file. If they are half a frame apart, the app must have said so (`TC DRIFT`).
- [ ] **Timecode Over MIDI:** A real MIDI port and a device or DAW that sends it: locked at the rate of the project. Compare the file with LTC on a track of the same take. Pull the MIDI cable in a take: `MIDI TIMECODE LOST`, and the take goes on.
- [ ] **Song Timecode:** `TIMECODE OF THE SONG (LTC)` on an output of the interface to a smart slate or camera: right from the start of the song, from a cue point and at another speed.

---

## 4. Windows DPC Latency, ETW & Chaos Fault-Injection

- [ ] **Set Mode Verification:** Confirm `timeBeginPeriod(1)` and no sleep while the app is open, and MMCSS `"Pro Audio"` for the sound thread while an interface is open.
- [ ] **FIND WHAT STUTTERS (REPORTS & DPC):** Press it, say yes to Windows, and switch Wi-Fi on and off meanwhile. The countdown runs, and after a minute there is either "The drivers are fine" or a list with real driver names. Compare the longest block with LatencyMon (run one after the other).
- [ ] **FIND WHAT STUTTERS, the exceptions:** "No" to Windows gives a message. STOP gives a result after a few seconds. A take started during the measurement, by key and by remote control, starts at once and ends it. Close the app during the measurement: `logman query -ets` no longer lists "Resonate Recorder driver check". Repeat with a user who is not an administrator.
- [ ] **24-Hour Soak Test:** 64ch @ 48 kHz / 24-bit continuous rolling on real Windows cart hardware with zero memory growth, zero ring-buffer overflows, and zero dropped samples.
- [ ] **Mid-Take Backup USB Pull & Catch-Up Sync:** Physically unplug Backup SSD while rolling; confirm Primary recording continues uninterrupted with zero dropped samples, and re-plugging triggers Catch-Up Sync + SHA-256 verification.
- [ ] **Remote Control:** With a real MIDI controller, footswitch and OSC app: REC, STOP and CIRCLE each act once a press. Plug the footswitch in before and after the start: no take begins by itself. Pull each out in a take: the take goes on, SLATE closes, and it works again when it is back.
- [ ] **Radio Mics:** Real Shure or EW-DX receiver: battery and signal at the meter agree with the receiver's display. EW-DX with firmware 4 or newer: first with `3rd party access` off (the app says what to switch), then on `Legacy`. Switch a transmitter off: an alarm within a few seconds. Pull the network cable: an alarm, and the take goes on.
- [ ] **Console Names:** Mixing Station (desktop) connected to the real dLive or Avantis, `CONSOLE (MIXING STATION)` on: names and colours are at the right tracks. Rename a channel on the console, stopped and in a take (there it waits for STOP). Recall a scene. Close Mixing Station in a take: the take goes on.
- [ ] **SD Card Full Mid-Day & Safe Eject (Q32/Q35/Q38):** Fill SD card during rolling; verify Primary continues, `SD CARD FULL` alert fires, roll manifest finalizes, and true read-back SHA-256 completes before Safe Eject.
- [ ] **Third Drive:** A real USB drive and, if there is one, a network folder. Three takes, pull it in the middle of a copy and in a take: a banner, the take has no hole, and after it is back it goes on by itself. `SAFE EJECT THIRD DRIVE`, then compare the folders.
- [ ] **Place by Timecode:** Files of real body packs, jammed from the cart's timecode. Listen to pack and boom together in the new file: no echo.
- [ ] **SLATE ON ALL TRACKS and SYNC BEEP:** Both on every armed track, the voice of the actor still under it, `PL` on none.
- [ ] **SD Cards:** A real reader and a real card. `USE AS CARD 1`, two takes: the pill counts, the takes are on the card. Pull the card in the middle of a copy: an alarm, the rolling take has no hole, and after the card is back it goes on by itself. `FORMAT AS CARD 1` without administrator rights. `COPY WHILE IT ROLLS` in a take of 20 minutes. Both sets at once, in two readers.
- [ ] **Take Check:** Switch a transmitter off and on in a take: a dropout at that timecode, on that track. Turn the polarity of one lav round on the console: `REVERSED` after a minute of talking. An ordinary dialogue scene: note every find that is none.
- [ ] **Snapshots:** Save, change names and patch, recall, undo. With the talkback mic on an input of the snapshot: that track keeps its input and says so.
- [ ] **UI Crash Survival & Q56 Close Guard:** Confirm `X` / `Alt+F4` is blocked while rolling; with RECORDER AND WINDOW APART on, end the window's process (the one started with `--window`) in Task Manager while rolling: the take goes on and a new window opens.
- [ ] **Sudden Power Loss / Crash Recovery:** Hard power-cycle test machine mid-take; confirm BWF/RF64 header flushed within `<= 5 s` recovers cleanly in `rr-bwf` and opens in Pro Tools / Resolve.

---

## 5. NLE & Post-Production Metadata Round-Trip

Verify generated Poly + Mono WAVs, RF64 (>4 GB takes), PDF, CSV, Avid ALE, and `.RPP` in all four post ecosystems (`docs/MIXER_JUDGMENT.md`):
- [ ] **DaVinci Resolve:** Scene, Take, Roll, Track Names (`iXML` + `sTRK`), Circled/Wild/False flags, exact spot-to-TC.
- [ ] **Avid Media Composer:** `.ALE` import + BWF auto-sync, `Trk1..TrkN` mapping, DF/NDF timecode accuracy.
- [ ] **Adobe Premiere Pro:** Multi-channel BWF track names, `TimeReference` alignment, False Take exclusion workflow.
- [ ] **Avid Pro Tools:** Spot to `BEXT TimeReference`, iXML track names, WAV `cue ` pre-roll marker visible on timeline, bit-identical in-place re-tag check.
