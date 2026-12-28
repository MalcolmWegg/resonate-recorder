# Resonate Recorder — Reliability & DPC Engineering Reference

**Document:** `docs/RELIABILITY_AND_DPC.md`
**Product:** Resonate Recorder (Rust + Tauri v2, Windows production sound cart recorder)
**License:** MIT
**Status:** Locked-in mission-critical reliability mechanisms

---

## 1. Process Isolation Architecture

### 1.1 Overview

> **Status, 2026-12-25.** `rr-daemon` as described below (1.1 to 1.4) is a library with tests that has
> never opened a real interface; the app does not use it. What the app has instead:
>
> - The page (WebView2, WebKit) has a process of its own. When it dies, the recording goes on and the
>   page comes back by itself. ASIO drivers have one each (`ASIO_BUILD_GUIDE.md` 2a).
> - **RECORDER AND WINDOW APART** (Settings, SYSTEM & MODELS; on by default, on macOS off; a change counts from the next start on;
>   `RR_TWO_PROGRAMS=1` or `0` in the environment wins). The program that is started is the recorder:
>   sound, files, timecode, companion, settings, high priority. It starts itself once more with
>   `--window` for the windows, at normal priority, and talks to it through that program's standard
>   input and output (`src-tauri/src/two_programs/`). No network, no name another program could open.
>   - Window crashed or ended: a new one opens, at once for the first three times in a minute.
>   - Window hangs: ended and replaced when it has not read for 20 s. It gets 90 s to open.
>   - No window can be opened at all (five in a row do not open or are gone within 10 s, or two hang
>     while opening): the recorder opens the window itself and the app is one program until it is
>     closed. A message says so. The setting stays, the next start tries it apart again. While a take
>     rolls or is still being written this waits, and new windows are tried, at most 15 s apart.
>   - Recorder crashed or ended: the window starts it again, at most five times in a row. The take is
>     repaired. If one was rolling, a new take of the same scene starts by itself as soon as the
>     interface is open, with a note that says how much is missing (Q-20261225-01). A take begun by
>     AUTO-ROLL only goes on if the camera's timecode still runs. STOP before that ends it, and after
>     more than 3 crashes in a row, or 2 minutes without an interface, nothing rolls by itself.
>   - The recorder never waits for the window: messages queue, and of the meters only the newest is kept.
>   - Not covered: a fault in the live-follow library or in a WASAPI driver still ends the recorder.
> - When the whole app is killed, the take is repaired at the next start.

Resonate Recorder is split into two OS processes:

| Process | Role | Failure Domain |
|---|---|---|
| `rr-daemon` | Out-of-process Rust Audio Engine Daemon | Audio capture, disk writing, timecode, checksums |
| `apps/desktop` | Tauri v2 UI shell (WebView2) | Rendering, user interaction, meters, transport |

The daemon is the **single source of truth** for all recording state. The UI is a **dumb terminal** that renders daemon state and sends commands. If the UI crashes, freezes, or is killed, the daemon continues rolling uninterrupted.

### 1.2 IPC Transport

| Platform | Transport | Path |
|---|---|---|
| Windows | Named Pipe (duplex, message-mode) | `\\.\pipe\rr-daemon-{session_id}` |
| Linux | Unix Domain Socket (SOCK_SEQPACKET) | `/run/user/{uid}/rr-daemon-{session_id}.sock` |

**Protocol:** Length-prefixed JSON frames (4-byte LE length header + UTF-8 JSON payload). All messages are idempotent where possible; every request carries a monotonically increasing `seq_id` for correlation.

**Message classes:**
- `HELLO` / `WELCOME` — handshake with protocol version negotiation
- `STATE_FULL` — complete daemon state snapshot (transport, armed, rolling, file paths, TC, meters, alerts, drive status)
- `STATE_DELTA` — incremental state patch (JSON Merge Patch, RFC 7396)
- `CMD_*` — UI → daemon commands (arm, record, stop, split, mark, etc.)
- `ACK` / `NACK` — command acknowledgment with error detail
- `ALERT` — high-priority asynchronous alert (dropout, disk full, TC drift, DPC spike)
- `PING` / `PONG` — 500 ms heartbeat both directions

### 1.3 UI Crash / Freeze Survival

- The daemon **never** depends on the UI for any recording-critical operation.
- If the UI process dies, the daemon detects pipe closure and continues rolling.
- On UI restart, the UI reconnects and sends `HELLO`. The daemon responds with `STATE_FULL`, and the UI rebuilds its entire view from that snapshot — meters, transport state, file paths, alert history, drive status, timecode, and take metadata.
- If the UI freezes (no `PONG` for 3 s), the daemon marks the UI as `degraded` and continues. When the UI recovers, it receives a `STATE_FULL` on next successful heartbeat.
- The daemon maintains a **ring buffer of the last 10,000 state deltas** (bounded, ~8 MB) so a briefly disconnected UI can fast-forward without a full resync if the pipe was only interrupted, not the process.

### 1.4 Daemon Watchdog

- The daemon spawns an internal **watchdog thread** pinned to a dedicated core (default Core 1, configurable).
- Watchdog checks every 250 ms:
  - Audio callback last-fire timestamp (must be < 2× buffer period + 5 ms)
  - Disk write queue depth (must be < high-water mark)
  - IPC heartbeat from UI (informational only — never triggers daemon action)
  - Memory usage (RSS must be < configured ceiling, default 4 GB)
- If the audio callback stalls > 500 ms, the watchdog:
  1. Logs a `CRITICAL_AUDIO_STALL` event with stack trace of the RT thread
  2. Attempts a **graceful engine restart** (finalize current file, re-open device, resume into `_PART2`)
  3. If restart fails, the daemon exits with code `0xRR01` and the UI shows a recovery prompt
- The watchdog itself is watched by the OS-level service manager (Windows Service / systemd) which restarts the daemon on unexpected exit.

---

## 2. Windows DPC / ISR Latency Watchdog & Mitigation

### 2.1 Always-On Zero-Admin RT Callback Jitter Monitor

Implemented in `rr-diagnostics` as a lock-free ring buffer inside the audio callback.

**Mechanism:**

- On every audio callback invocation, read `QueryPerformanceCounter()` (QPC).
- Compute delta from previous callback timestamp.
- Expected delta = `buffer_size_frames / sample_rate` (e.g., 512 / 48000 = 10.6667 ms).
- Jitter = `|actual_delta - expected_delta|`.
- Push jitter sample into a **lock-free SPSC ring buffer** (capacity 65,536 samples).
- A non-RT telemetry thread drains the ring every 100 ms and computes:
  - Live peak jitter (rolling 10 s window)
  - p99 jitter (rolling 60 s window)
  - p99.9 jitter (rolling 60 s window)
  - Count of jitter samples > 1 ms, > 5 ms, > 10 ms
- Telemetry is exposed via IPC as `STATE_DELTA` patches at 10 Hz.

**UI Alert Badge:**

- Green: p99 < 1 ms
- Yellow (`DPC/JITTER` badge): p99 ≥ 1 ms or any single sample > 5 ms
- Red (`DPC CRITICAL` badge): any single sample > 10 ms or p99 > 5 ms

All thresholds are user-configurable. Zero admin rights required — this is pure userspace timing.

### 2.2 Active DPC Reduction

Applied automatically at daemon startup and re-verified every 30 s:

| Mechanism | API | Detail |
|---|---|---|
| RT thread core pinning | `SetThreadAffinityMask` | Pin audio callback thread to a core **other than Core 0** (default: highest-numbered physical core). Core 0 is avoided because legacy ACPI, NIC, and timer DPCs are typically affinitized there. |
| MMCSS Pro Audio | `AvSetMmThreadCharacteristicsW(L"Pro Audio", &taskIndex)` | Elevates RT thread to MMCSS Pro Audio class with priority 1 (highest within class). Also sets `AvSetMmThreadPriority` to `AVRT_PRIORITY_CRITICAL`. |
| Prevent sleep / display off | `SetThreadExecutionState(ES_CONTINUOUS \| ES_SYSTEM_REQUIRED \| ES_DISPLAY_REQUIRED)` | Called on daemon start; cleared on clean shutdown. Prevents S3/S4 sleep and monitor-off during recording. |
| Timer resolution | `timeBeginPeriod(1)` | Requests 1 ms timer resolution for the process. Called at daemon start, `timeEndPeriod(1)` at shutdown. |
| WebView2 GPU throttle (optional) | Tauri config + runtime flag | Disables WebView2 hardware acceleration and caps UI at 30 fps during recording. Reduces GPU DPC pressure from `nvlddmkm.sys` / `igdkmd64.sys`. Toggleable in Settings → Performance. |

**Linux and Mac:** Sound callbacks run in real time (`SCHED_RR`, level 15) and the threads that
write to the drives at nice -11. The app takes the right directly if the user has it (group
`audio` on some systems), and asks RealtimeKit (`rtkit`) otherwise; without both it records at
normal priority and says so on its standard error. A sound thread that works 100 ms without a pause,
or whose device reports an error, goes back to normal priority at once: Linux ends a program whose
real-time thread runs on. On the Mac the system gives sound its priority, and the drive threads ask
for the class "user interactive". The Mac part has only been compiled, not tested.

### 2.3 Pre-Flight Cart Health Check

Runs automatically when the user clicks **Arm** (and manually via Diagnostics → Pre-Flight Check). Each check is non-blocking and produces PASS / WARN / FAIL.

| Check | Method | Threshold |
|---|---|---|
| Power Plan | Read `powercfg /getactivescheme` | WARN if not High Performance or Ultimate Performance |
| USB Selective Suspend | Read registry `HKLM\SYSTEM\CurrentControlSet\Control\Power\PowerSettings\2a737441-1930-4402-8d77-b2bebba308a3\48e6b7a6-50f5-4782-a5d4-53bb8f07e226` | WARN if enabled on any USB audio device |
| PCIe ASPM | Read `HKLM\SYSTEM\CurrentControlSet\Control\Power\PowerSettings\501a4d13-42af-4429-9fd1-a8218c268e20\ee12f906-d277-404b-b6da-e5fa1a576df5` | WARN if ASPM enabled on audio/Dante NIC |
| Defender Exclusions | `Get-MpPreference` via PowerShell | FAIL if Primary or Backup record paths are not excluded from real-time scanning |
| Wi-Fi / BT Active | `Get-NetAdapter` + Bluetooth LE enumeration | WARN if any Wi-Fi or BT adapter is connected/active during record |
| FAT32 4 GB Limit | `GetVolumeInformationW` on record paths | FAIL if any record path is FAT32 (4 GB file limit) |
| Sequential Write Benchmark | 1 GB sequential write test (direct I/O, no cache) to each record drive | WARN if sustained write < 30 MB/s per active channel count (e.g., 64ch × 24-bit × 48 kHz = 9.2 MB/s; warn if < 3× headroom) |
| ASIO Buffer Advisor | Query ASIO driver for current buffer size | Recommend buffer ≥ 512 samples at 48 kHz if jitter p99 > 1 ms; recommend ≥ 1024 if p99 > 3 ms |

### 2.4 FIND WHAT STUTTERS: Which Driver Blocks the Computer

**Where:** REPORTS & DPC, Windows only (`apps/desktop/src-tauri/src/driver_watch/`, arithmetic in `rr-diagnostics`: `etw_dpc.rs`, `driver_advice.rs`).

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

---

## 3. Audio Interface Dropout Recovery & Clock Drift

### 3.1 Auto-Reconnect Loop

**Trigger:** ASIO/Dante/USB device disconnect, driver error, or callback stall > 500 ms.

**Sequence:**

1. **Detect** — RT callback receives error code or stops firing (watchdog timeout).
2. **Finalize cleanly** — The current WAV/RF64 file is finalized immediately:
   - Flush all buffered samples from the write-behind queue
   - Write final RF64 header with correct `ds64` sample count
   - Write XXH64/SHA-256 checksums
   - Log `DEVICE_DROPOUT` event with exact sample position and wall-clock timestamp
3. **Alert** — Send `ALERT` to UI: "AUDIO DEVICE DROPOUT — take finalized at 01:23:45:12, attempting reconnect…" (red banner, audible alarm if enabled).
4. **Reconnect loop** — Every 2 s, attempt to re-open the device with the same parameters (sample rate, buffer size, channel count). Exponential backoff capped at 10 s. Maximum retry duration: user-configurable (default: infinite — cart keeps trying until user cancels).
5. **On reconnect** — Immediately start a new file: `{take_name}_PART2.wav` (incrementing `_PART3`, `_PART4`, … for repeated dropouts).
   - The new file's **TimeReference** field (BWF `bext` chunk) is set to the exact sample count of the original take at dropout, so the concatenated files form a continuous timeline.
   - The new file's start timecode is the LTC timecode at the moment of reconnect.
6. **Sound Report entry** — Logs:
   - Dropout timestamp (wall clock + timecode + sample position)
   - Dropout duration in samples and milliseconds
   - Exact sample count lost (gap between finalize and reconnect)
   - Device error code / driver message
7. **Never crash** — All device errors are caught. The daemon remains alive and responsive throughout.

### 3.2 Bit-Pure Sample Clock — No Resampling, Ever

- Resonate Recorder **never** resamples, varispeeds, or sample-rate-converts audio.
- The audio device's hardware clock is the **only** clock source for samples.
- If the device reconnects at a different sample rate, the daemon **refuses** to record and alerts the user (no silent SRC).
- All files are written at the device's native rate with the exact sample count received from the driver.

### 3.3 LTC vs Sample-Clock Drift Monitor

**Mechanism:**

- A dedicated LTC reader thread decodes SMPTE 12M LTC from the selected input channel (or dedicated LTC input).
- Every 1 second, the daemon compares:
  - **Expected LTC position** = LTC at take start + (samples recorded / sample rate)
  - **Actual LTC position** = decoded LTC frames
- Drift = `actual - expected`, measured in frames.

**Alert thresholds:**

| Drift | Action |
|---|---|
| < ±0.25 frames | Normal |
| ≥ ±0.25 frames | Yellow `TC DRIFT` badge |
| ≥ ±0.5 frames | Red `TC DRIFT CRITICAL` alert + Sound Report entry |
| ≥ ±2.0 frames | Automatic take split with new TimeReference (configurable) |

**Sound Report entry:**

```
TC DRIFT WARNING at 00:14:32:08 (take TC 01:00:00:00):
  Expected LTC: 01:14:32:08
  Actual LTC:   01:14:32:09
  Drift: +1 frame over 872.0 seconds (0.00115 fps)
  Sample clock: 48000.0 Hz nominal, measured 48000.055 Hz
```

This catches the classic "Dante clock vs. recorder clock" mismatch before it becomes a sync disaster in post.

---

## 4. Crash Safety, Auto-Split, Slow-Drive Stall Absorption & DIT Checksums

### 4.1 Single Continuous RF64 with Header Flush

- **Format:** RF64 (RIFF64) — supports > 4 GB files natively.
- **Header flush:** The RF64 header (including `ds64` chunk with running sample count) is flushed to disk every **5 seconds** (default, configurable 1–60 s).
- On power loss, the file is recoverable up to the last header flush + whatever data blocks were physically written.
- The `ds64` chunk contains a `table` entry that is updated on each flush, so even a mid-write power loss leaves a parseable file.

### 4.2 Sample-Accurate Auto-Split

- **Modes:** Off (single file) / 2 GB / 4 GB / 30 min / 60 min / custom size.
- **Mechanism:** The split decision is made **inside the audio callback** at the exact sample boundary. The callback:
  1. Writes the final sample of the current file
  2. Flushes the write-behind queue for that file
  3. Finalizes the RF64 header
  4. Opens the next file (`_PART2`, `_PART3`, …) with TimeReference set to the cumulative sample count
  5. Continues writing the next sample — **zero samples lost**
- Split is seamless; no audio gap, no click, no missing samples.

### 4.3 Startup Crash-Recovery Scanner

- On daemon startup, scans all configured record paths for files with the Resonate Recorder extension (`.wav`, `.rf64`) that have an **unfinalized marker** (a magic value in the `ds64` chunk or a sidecar `.rr-partial` file).
- For each unfinalized file:
  1. Parses the last flushed header to determine the valid sample count
  2. Truncates the file to the valid data length
  3. Rewrites the RF64 header with correct sizes
  4. Computes and writes checksums
  5. Renames file to `{name}_RECOVERED.wav`
- The UI shows a **1-click recovery dialog**: "Found 3 unfinalized takes from previous session. [Recover All] [Ignore]"
- Recovery is non-destructive — original partial data is preserved as `{name}.rr-partial` until the user confirms.

### 4.4 Per-Drive RAM Write-Behind Queue

- Each record drive has its own **write-behind queue** in RAM:
  - Default size: **128 MB** per drive (configurable 64–256 MB)
  - At 64ch × 24-bit × 48 kHz = 9.2 MB/s, 128 MB = **~14 seconds** of buffering
- **Purpose:** Absorb SD card / exFAT wear-leveling stalls, USB mass storage hiccups, and slow-drive latency spikes (3–5 s stalls are fully absorbed).
- **Queue-depth alarm:** If the queue exceeds 75% capacity, a yellow `DRIVE QUEUE HIGH` alert fires. At 95%, a red `DRIVE STALL IMMINENT` alert fires and the UI shows the drive as critical.
- If the queue overflows (drive stalled longer than buffer capacity), the daemon:
  1. Finalizes the current file immediately
  2. Logs `DRIVE_OVERFLOW` with exact sample count lost
  3. Continues recording to the **backup drive only** (if available)
  4. Alerts the user with a red banner

### 4.5 On-the-Fly Checksumming & DIT Manifests

- **During recording:** XXH64 (fast, non-cryptographic) is computed incrementally on every audio block written to each drive. SHA-256 is computed in parallel on a low-priority thread (catches up during idle I/O).
- **After take stop:** The daemon verifies **Primary == Backup byte-for-byte** by comparing XXH64 and SHA-256 digests. Result shown in UI: `✓ Primary == Backup (SHA-256 verified)` or `✗ MISMATCH — see Sound Report`.
- **Per-Roll manifests:**
  - `{roll_name}.mhl` — Media Hash List (XML format, compatible with Silverstack / ShotPut Pro)
  - `{roll_name}.sha256` — Plain SHA-256 manifest (one line per file: `<hash>  <filename>`)
  - Both written to the root of each record drive after every take stop.
- **Catch-Up Sync:** If the backup drive disconnects mid-take and reconnects later, the UI offers **1-click Catch-Up Sync**:
  1. Compares file lists on Primary and Backup
  2. Copies missing files from Primary to Backup
  3. Verifies checksums after copy
  4. Reports "Backup synchronized — N files copied, all checksums verified"

### 4.6 What the Desktop App Does Today

Sections 4.1 to 4.5 are the design. The desktop app (`apps/desktop/src-tauri`) works like this:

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
- **Delivery** (`roll_delivery/`): NEW ROLL writes reports, `{roll}.mhl` and `{roll}.sha256` into the roll's
  folder on every drive. A take that is not what was recorded gets no list. A drive that was away gets the
  takes it missed, read back, by itself; whatever was in their place goes to `_Replaced`. All of it runs on one
  thread between takes and stops within 50 ms when a take begins.
- **Not in the app yet:** auto-split (4.2) and checksums while recording (4.5).

---

## 5. Mandatory Automated Chaos & Fault-Injection CI Suite (CT 111)

All tests run in CI on every PR and nightly on `main`. Hardware-in-the-loop tests run on a dedicated test rig with a virtual audio device (VB-Audio Matrix or custom loopback driver) and a USB relay for power-cycling test drives.

### 5.1 CT-111-A: 64-Channel Stress & Flat-RSS Memory-Leak Test

- **Duration:** 60 seconds accelerated headless stress in CT 111 CI on every commit (plus 24-hour soak mode for nightly/pre-release runs)
- **Channels:** 64 ch × 24-bit × 48 kHz (9.2 MB/s per drive)
- **Drives:** Primary NVMe + Backup SATA SSD
- **Assertions:**
  - Zero dropped samples (verified by sample-count continuity across all files)
  - Zero unfinalized files
  - RSS memory growth < 5 MB over 24 h (flat-RSS requirement)
  - All checksums verified
  - No DPC jitter p99 > 1 ms sustained
- **Failure:** Any assertion failure blocks merge.

### 5.2 CT-111-B: Mid-Take Backup Disconnect & ENOSPC Fault Injection

- **Scenario 1 — Backup disconnect:**
  1. Start 64-ch recording to Primary + Backup
  2. At T+60 s, physically disconnect Backup drive (USB relay)
  3. Verify: recording continues on Primary, yellow alert fires, no sample loss
  4. At T+120 s, reconnect Backup drive
  5. Verify: Catch-Up Sync offered, files copied, checksums match
- **Scenario 2 — Disk full (ENOSPC):**
  1. Fill Backup drive to 99% capacity
  2. Start recording
  3. Verify: Backup drive fills, red alert fires, recording continues on Primary only
  4. Verify: no crash, no corrupted files, Sound Report logs exact sample position of Backup failure
- **Assertions:** Zero sample loss on Primary, zero crashes, all manifests correct.

### 5.3 CT-111-C: Hard Power-Loss Truncation & Recovery

- **Procedure:**
  1. Start 64-ch recording
  2. At T+30 s, **hard power-off** the entire test machine (no clean shutdown)
  3. Power on, launch Resonate Recorder
  4. Verify: Crash-Recovery Scanner finds the unfinalized take
  5. Click "Recover All"
  6. Verify recovered file with `mediainfo` and `ffprobe`:
     - File is valid RF64/WAV
     - Sample count matches expected (≥ last header flush position)
     - Audio decodes cleanly with zero PCM corruption.

### 5.4 CT-111-D: RT Callback Jitter / DPC Spike Injection Test

- **Procedure:**
  1. Run 64-ch Virtual Test Signal recording with simulated callback jitter spikes (`2 ms`, `5 ms`, `10 ms` artificial delays injected on the virtual backend callback).
  2. Verify:
     - Lock-free `rtrb` ring buffer absorbs spikes without sample loss or writer crash.
     - `rr-diagnostics` jitter monitor records accurate peak & p99 latency in `µs`/`ms`.
     - `DPC / JITTER` alert fires immediately when spike exceeds `> 40%` of buffer period or `> 1.5 ms`.
     - Alert is logged to the Sound Report and pushed to UI over IPC.

---

## 6. Safe Wedged-Driver Detection & Sub-Second Auto-Reset
> **Status, 2026-12-25.** What the app does (`src-tauri/src/audio_io/`), which differs from the plan below:
>
> - **Lost blocks** (`asio_count.rs`). The driver's own sample count says at once how many are missing. Silence goes
>   in exactly there. No restart. A driver that does not count is measured by the clock, which takes 2 s.
> - **Out of step** (`asio_tear.rs`). The driver goes on, but hands over the half of its buffers that is being filled.
>   Every block then has a break at its edge. A pause, a lost block, or `kAsioResyncRequest` / `kAsioOverload` only
>   makes the app listen more closely: it restarts the driver when the break is in every block for half a second after
>   such a sign, or for two seconds without one. Hiss, silence and a steady tone do not show it; any other channel does.
> - **Another sample rate** (`asio_pace.rs`). Blocks come at another pace than the driver says, for 2 s: restart once,
>   then the warning WRONG SAMPLE RATE. If the driver itself says that its rate has changed, it is restarted at once and
>   set back.
> - **Crash, or no block for 0.6 s**: restart (`ASIO_BUILD_GUIDE.md` 2a).
> - The take stays one file. The hole is filled with silence, timecode goes on, and the reason is in its notes.
> - **RESTART DRIVER**: Settings, AUDIO ENGINE, or `Ctrl+Shift+D`, twice while recording.
> - Not noticed by itself: channels that have changed places.

To recover from Windows DPC hangovers (wedged/garbled/channel-shifted ASIO drivers) **without ever causing false resets on clean takes**:

- **Strict Hard-Wedge Triggers ONLY (Zero False Positives):**
  1. Official ASIO `kAsioResetRequest` or `kAsioResyncRequest` callback from the driver.
  2. Hard RT callback stall (`> 250 ms` with zero callbacks arriving from the driver).
  3. Stuck **non-zero** DMA buffer (`>= 4` consecutive callbacks with bit-identical non-zero payload — strictly ignores all-zero/silent buffers!).
  - *Single or occasional XRUNs/DPC spikes MUST NEVER trigger a driver reset* — only log the dropout TC, flash the DPC badge, and offer a between-takes ASIO buffer-size recommendation.
- **1-Tap Manual `RESET DRIVER` Override:** Always available via UI/hotkey if the mixer's ears detect garbled audio.
- **Atomic Reset & `_PART2` Resume (~300–600 ms):**
  1. Flush and cleanly finalize the current BWF file (`fsync`) so zero prior clean audio is lost.
  2. Tear down and re-init the ASIO/WASAPI driver cleanly (`Stop -> DisposeBuffers -> Re-Init -> Start`).
  3. Resume seamlessly into `_PART2.WAV` stamped with exact new `TimeReference`, log the gap in the Sound Report, and show an amber `DRIVER AUTO-RESET — RESUMED` banner.
- **Anti-Loop Circuit Breaker:** Maximum **2 auto-resets within 30 seconds**. If the interface remains dead/unplugged, halt reset retries, preserve finalized files, and fall back to a low-overhead 2-second reconnect probe with a crimson `AUDIO INTERFACE LOST` alert.

---

## 7. Set Wi-Fi Security (LAN Companion & Control APIs)
- Bind HTTP/WebSocket/OSC servers strictly to `127.0.0.1` by default (explicit opt-in toggle to bind LAN interface).
- Require a rotating **6-digit PIN / QR session token** for Mixer Mode (transport/metadata edits); Read-Only Monitor & Boom Op Sides view can be enabled separately.
- Zero filesystem-traversal or arbitrary file-deletion endpoints over HTTP/WS/OSC.
