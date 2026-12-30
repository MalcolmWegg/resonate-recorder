# Resonate Recorder — Reliability & DPC Engineering Reference

**Document:** `docs/RELIABILITY_AND_DPC.md`
**Product:** Resonate Recorder (Rust + Tauri v2, Windows production sound cart recorder)
**Scope:** What the desktop app (`apps/desktop/src-tauri`) does today. What it does not do yet stands in section 8.

---

## 1. What Can Crash Without Ending the Take

- The page (WebView2, WebKit) has a process of its own. When it dies, the recording goes on and the
  page comes back by itself. ASIO drivers have one each (`ASIO_BUILD_GUIDE.md` 2a).
- **RECORDER AND WINDOW APART** (Settings, SYSTEM & MODELS; off by default, from the next start on;
  `RR_TWO_PROGRAMS=1` or `0` in the environment wins). The program that is started is the recorder:
  sound, files, timecode, companion, settings, high priority. It starts itself once more with
  `--window` for the windows, at normal priority, and talks to it through that program's standard
  input and output (`src-tauri/src/system/two_programs/`). No network, no name another program could open.
  - Window crashed or ended: a new one opens, at once for the first three times in a minute.
  - Window hangs: ended and replaced when it has not read for 20 s. It gets 90 s to open.
  - No window can be opened at all (five in a row do not open or are gone within 10 s, or two hang
    while opening): the recorder opens the window itself and the app is one program until it is
    closed. A message says so. The setting stays, the next start tries it apart again. While a take
    rolls or is still being written this waits, and new windows are tried, at most 15 s apart.
  - Recorder crashed or ended: the window starts it again, at most five times in a row. The take is
    repaired. If one was rolling, a new take of the same scene starts by itself as soon as the
    interface is open, with a note that says how much is missing (Q-20261225-01). A take begun by
    AUTO-ROLL only goes on if the camera's timecode still runs. STOP before that ends it, and after
    more than 3 crashes in a row, or 2 minutes without an interface, nothing rolls by itself.
  - The recorder never waits for the window: messages queue, and of the meters only the newest is kept.
  - Not covered: a fault in the live-follow library or in a WASAPI driver still ends the recorder.
- When the whole app is killed, the take is repaired at the next start.

---

## 2. Windows DPC / ISR Latency Watchdog & Mitigation

### 2.1 How Late the Sound Comes

`CallbackTiming` in `src-tauri/src/audio/audio_io/health.rs`. Every time the sound callback runs, it measures how far it is off the time it was due (block length divided by sample rate). It uses atomics only, so it cannot hold the callback up. The app keeps the last 128 values and the highest one, and needs no extra rights.

The pill in the top bar shows the 99th percentile. The input has to be open.

| Colour | 99th percentile | Highest |
|---|---|---|
| Green | below 0.5 ms | below 1 ms |
| Amber | from 0.5 ms | from 1 ms |
| Red | from 1 ms | from 2 ms |

### 2.2 Active DPC Reduction (Windows)

`rr-diagnostics/src/set_mode.rs` holds the Windows calls. The app uses them in two places:

| What | Call | Where |
|---|---|---|
| Priority for sound | `AvSetMmThreadCharacteristicsW("Pro Audio")` | In every WASAPI callback, from its first block on (`audio_io/pro_audio.rs`). ASIO drivers look after their own thread. |
| No sleep, screen stays on | `SetThreadExecutionState` | From start to end of the app (`keep_awake.rs`). It cannot stop someone who closes the lid. |
| Finer timer | `timeBeginPeriod(1)` | The same. |

The app does not pin threads to a processor core and does not throttle the page.

**Linux and Mac:** Sound callbacks run in real time (`SCHED_RR`, level 15) and the threads that
write to the drives at nice -11. The app takes the right directly if the user has it (group
`audio` on some systems), and asks RealtimeKit (`rtkit`) otherwise; without both it records at
normal priority and says so on its standard error. A sound thread that works 100 ms without a pause,
or whose device reports an error, goes back to normal priority at once: Linux ends a program whose
real-time thread runs on. On the Mac the system gives sound its priority, and the drive threads ask
for the class "user interactive". The Mac part has only been compiled, not tested.

### 2.3 Pre-Flight Cart Health Check

Runs when you press its key under REPORTS & DPC. Each check gives PASS, WARN, FAIL, or UNKNOWN when it could not be measured on this computer.

| Check | How | Result |
|---|---|---|
| Power plan | `powercfg`; CPU governor on Linux | WARN if not High or Ultimate Performance |
| USB selective suspend | `powercfg`; `usbcore.autosuspend` on Linux | WARN if on |
| PCIe ASPM | `powercfg`; `pcie_aspm` policy on Linux | WARN if on |
| Defender exclusions | Windows shows this list to administrators only | Always UNKNOWN; check it by hand |
| Wi-Fi / Bluetooth | The system's adapters | WARN if one is active |
| FAT32 | File system of the recording folders | FAIL if FAT32 (4 GB limit) |
| Write speed | 16 MB test file on each drive, deleted afterwards | WARN below three times what the armed tracks need, and never less than 30 MB/s |
| Buffer | Buffer size of the open interface, and 2.1 | Advises 512 samples from 1 ms on, 1024 from 3 ms on |

**RUN ONE-MINUTE TEST**, on the same page (`takes/test_minute/`), is the stronger check: for 60 s the
recorder writes generated sound with as many tracks, at the rate and depth of the next take, to the
main and the backup drive at the same time, by the same writers. The open input keeps running and is
watched as well. The end is READY, READY BUT LOOK AT, or NOT READY with the names of what failed:

| Measured | WARN | FAIL |
|---|---|---|
| Sound input | | Anything lost, a restart, an error, or less than 98 % of the sound came |
| Pauses of the computer | From 100 ms; the buffer covers it | From 700 ms |
| Each drive | Sound waited, or closing took, 3 s | 15 s, an error, no answer, or a frame missing |
| Backup | There is none | |
| Free memory | Below 1 GB | Below 300 MB |
| Recorder's memory (2.5) | It may go to the swap file | |

The files are in a folder `.resonate-test` on each drive and are deleted at the end; what a crash
left behind goes at the next test. Copies leave that folder out. REC ends the test at once. Third
drive and SD cards are not part of it: they are copies of the finished file.

### 2.4 FIND WHAT STUTTERS: Which Driver Blocks the Computer

**Where:** REPORTS & DPC, Windows only (`apps/desktop/src-tauri/src/audio/driver_watch/`, arithmetic in `rr-diagnostics`: `etw_dpc.rs`, `driver_advice.rs`).

Windows shows these numbers only to an administrator. The app stays without extra rights: it starts a second copy of itself with `--measure-drivers`, and Windows asks the operator first (UAC). "No" ends it with a message.

1. The helper starts a kernel trace session of its own (`EVENT_TRACE_SYSTEM_LOGGER_MODE`, DPC and interrupt events, performance counter as the clock) and reads it while it runs. Needs Windows 8 or newer.
2. It takes the `PerfInfo` events 67 and 50 (interrupts), 68 (DPC) and 69 (timer DPC). Threaded DPCs (66) are left out: any thread can cut into them, so their length says nothing. Length = time stamp of the event minus the start time inside it. The time of an interrupt that cuts into a DPC counts for the interrupt only.
3. The address of the routine gives the driver, through the list of loaded drivers. From Windows 11 24H2 on this list needs `SeDebugPrivilege`, which the helper switches on.
4. Everything is added up as it comes in; no events are kept.
5. After 60 s, or on STOP, the session is stopped and the five drivers with the longest blocks go back through `result.json` in a new temporary folder with a random name. The app checks and deletes it.

The screen lists drivers that blocked for 0.5 ms or longer, with one line on what to do. If there are none, the drivers are fine.

**Never while recording:** refused while a take rolls, while the last one is still being written and while ALWAYS-RECORD is on. A take that starts meanwhile, also by remote control, does not wait: the app sees it within 0.1 s and tells the helper to stop. The helper also ends when the app is gone, and in any case 12 s after its time is up.

By hand, in a PowerShell opened as administrator (the folder name has to be `rr-dpc-` and 32 hex digits):

```
$d = "$env:TEMP\rr-dpc-" + [guid]::NewGuid().ToString("N"); mkdir $d
Start-Process -Wait .\resonate-desktop.exe "--measure-drivers 0 60 `"$d`""
Get-Content $d\result.json
```

### 2.5 When the Computer Stands Still

- **Sound:** The system keeps 2 s of sound for the recorder (`STALL` in `audio_io/keep_alive.rs`), in
  WASAPI and ALSA alike; the default would be 20 or 100 ms. Sound still comes every 10 or 25 ms, so
  nothing is heard later. An interface with less room gives what it has. ASIO drivers have their own
  way (section 6).
- **Longer than that:** what fits into those 2 s is kept, the rest is lost. Linux would throw all of
  it away and stop the input; the changed copy of `cpal` in `apps/desktop/src-tauri/vendor/cpal` does
  not let it (`CHANGES.md` there). What is missing becomes silence of the same length, at the place
  where it is missing (both systems say where), and is written in the notes of the take.
- **The recorder itself is held up:** 4 to 20 s of sound (less with many tracks at high rates) wait
  between the driver and the thread that works on it; with ASIO also up to 10 s between the driver's
  process and the app. If sound is missing all the same, the error log names the step the thread
  waited for (`audio_io/capture/slowest.rs`).
- **Memory** (`system/hold_memory.rs`): if the computer moves a part of the recorder to the swap file,
  the sound may wait for a disk. Windows does not keep to the minimum a program asks for, so the
  pages the recorder uses are locked, and new ones again every few seconds (`system/used_pages.rs`);
  the process of an ASIO driver does the same. Linux locks all of it if the user may (`memlock`
  unlimited), or takes the recorder's own group of processes out of the swap file. If neither works,
  the one-minute test says so. macOS offers nothing for this.

---

## 3. Audio Interface Dropouts & Clocks

### 3.1 The Interface Stops or Is Unplugged

`audio_io/keep_alive.rs`, `comeback.rs`, `device_gap.rs`.

- No sound for 0.8 s, or 0.2 s after the system reported an error: the input is opened again, and again about every second until it works.
- The take stays **one file**. The hole is filled with silence of the same length, up to ten minutes, so everything after it stays in sync. The alert and the notes of the take say how much is missing.
- An interface that comes back on another USB socket gets a new name from Windows ("Line (UR22)" becomes "Line (2- UR22)"). It is taken for the same one only if nothing else could be meant.
- ASIO drivers: section 6.

### 3.2 The Sound on the Tracks Is Never Resampled

- Recorded tracks are written at the rate of the interface, as the driver delivers them.
- Only what you **hear** is adjusted: input and output can be two devices with clocks of their own, and the headphone path follows the difference by at most 0.15 % (`live_bridge.rs`).

### 3.3 Timecode Against the Sound Card

One clock feeds the display, the files and LTC OUT, and counts recorded samples (`TIMECODE_AND_ROLL.md` §7). `block_clock.rs` works out when each block really happened: late or bunched blocks do not move the timecode, and a lasting shift of more than 10 ms does. The app does not warn yet when incoming LTC and the sound card slowly run apart.

---

## 4. Drives, Crash Safety & Checksums

- **Drives** (`drive_writer.rs`, `recorder_bridge.rs`): every drive has its own thread and its own queue in
  memory: 60 s of sound, at most 512 MB. Sound, timecode and headphones never wait for a drive. After 3 s of
  waiting sound the operator is told which drive is slow.
- **Drive hangs for more than 60 s, fails or fills up:** the other drive carries the take. If that is the
  backup, the take list points to the backup copy and the notes say why. If there is no other drive, whatever
  does not fit in memory becomes silence of the same length and is counted as a dropout.
- **REC** rolls if at least one drive can open a file. Both copies get one name that is free on both drives.
- **STOP** waits at most 4 s. A drive that needs longer finishes on its own and is checked afterwards.
- **Lost audio** (interface unplugged, computer stalled) is replaced by silence of the same length, so
  everything after it stays in sync. The alert and the take's notes give the amount.
- **Power cut or crash** (`take_journal.rs`): files are forced onto the drive every second, so about a second
  is the most that can be lost. At the next start the cut-off take is repaired in place, on both drives, added to the take list
  and marked. Nothing is renamed and there is no dialog.
- **After a restart** folders, format, patching, arming, timecode, talkback input and headphone settings are
  as before. Headphones, mix and IFB start silent until HW OUT is pressed.
- **LTC OUT comes back by itself** after a restart if it was on (`output_resume.rs`), alone, on the same
  device and output. It waits up to 10 s for the audio input, and for incoming LTC if that was the timecode
  source, so it does not send wrong timecode in between. If the device is missing it tries again every 3 s
  and says so.
- **SLATE and PRIVATE LINE** always start closed.
- **The file while it grows** (`rr-bwf`): a file that passes 4 GB becomes RF64 while it is written. The header is
  brought up to date every second.
- **After STOP** (`take_verify.rs`) both copies are read back and compared (SHA-256), and the take list shows the
  result.
- **Delivery** (`roll_delivery/`): NEW ROLL writes reports, `{roll}.mhl` and `{roll}.sha256` into the roll's
  folder on every drive. A take that is not what was recorded gets no list. A drive that was away gets the
  takes it missed, read back, by itself; whatever was in their place goes to `_Replaced`. All of it runs on one
  thread between takes and stops within 50 ms when a take begins.

---

## 5. Tests With Faults in Them

These run with `cargo test`, in the workspace and in `apps/desktop/src-tauri`:

- **Files** (`crates/rr-bwf/tests`): a file cut off in the middle of a frame is repaired; files cut at every length and with damaged chunks never crash the reader; what is written is checked with `mediainfo` and `ffprobe`.
- **Drives** (`drive_writer_tests.rs`, `recorder_bridge_tests.rs`, `take_journal_tests.rs`): slow, hung and missing drives, and takes that were cut off.
- **Sound** (`audio_io/*_tests.rs`, `bus_matrix_tests.rs`, `ltc_out_tests.rs`): lost blocks, drivers out of step, and devices with clocks that differ.
- **Timecode** (`crates/rr-timecode/tests`): noise, dropouts, wrong speed and wrong polarity in real LTC sound.

Killing the app, pulling drives and long takes are tested by hand on the real app in virtual machines. The results are in `REPORT.md`.

---

## 6. ASIO Drivers That Go Wrong

Code: `src-tauri/src/audio/audio_io/`.

- **Lost blocks** (`asio_count.rs`). The driver's own sample count says at once how many are missing. Silence goes
  in exactly there. No restart. A driver that does not count is measured by the clock, which takes 2 s.
- **Out of step** (`asio_tear.rs`). The driver goes on, but hands over the half of its buffers that is being filled.
  Every block then has a break at its edge. A pause, a lost block, or `kAsioResyncRequest` / `kAsioOverload` only
  makes the app listen more closely: it restarts the driver when the break is in every block for half a second after
  such a sign, or for two seconds without one. Hiss, silence and a steady tone do not show it; any other channel does.
- **Another sample rate** (`asio_pace.rs`). Blocks come at another pace than the driver says, for 2 s: restart once,
  then the warning WRONG SAMPLE RATE. If the driver itself says that its rate has changed, it is restarted at once and
  set back.
- **Crash, or no block for 0.6 s**: restart (`ASIO_BUILD_GUIDE.md` 2a).
- The take stays one file. The hole is filled with silence, timecode goes on, and the reason is in its notes.
- **RESTART DRIVER**: Settings, AUDIO ENGINE, or `Ctrl+Shift+D`, twice while recording.
- Not noticed by itself: channels that have changed places.

---

## 7. Set Wi-Fi Security (LAN Companion & Control APIs)
- The companion page is off until you switch it on (Settings). It is then open to the cart's network, behind a **6-digit PIN / QR code**. OSC answers this computer only, until you open it to the network.
- On the page, REC, STOP and slate changes always need the PIN. Viewing the sides and pinning cues can be allowed without it, as a separate setting.
- The page and the control interfaces have no call that reads other files or deletes one.

---

## 8. Not in the App

Planned earlier and tried as separate code, but never connected to the app. The code was removed in December 2026; it is in the git history before that.

- A recorder service of its own (`rr-daemon`) with named pipes. Section 1 does that job.
- Splitting long takes into `_PART2` files. Takes stay one file.
- Checksums while recording. They are made after STOP.
- Two ASIO devices at once.
- Upload to the cloud. (The third copy is made after each take, not while it rolls.)
