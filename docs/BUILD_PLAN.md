# BUILD_PLAN.md — Master Execution Plan (Milestones 1–7)

This is the single ordered execution map unifying `SPEC.md`, `DESIGN_PHILOSOPHY.md`, `DECISIONS_Q1_Q30.md`, `DECISIONS_Q31_Q60.md` (incl. Q61–Q63), and all technical docs in `docs/`.

> **This is the plan, not a description of the app.** Some of it was built another way, and some is not in the app: timecode over
> MIDI or Bluetooth, a second ASIO device, a third full copy, cloud upload, formatting SD cards, splitting long takes, a recorder
> service of its own, the Mix Guardian, snapshots with Recall Safe, and placing files by timecode. What the app does today is in the
> `README.md`, `CART_QUICK_START.md` and `RELIABILITY_AND_DPC.md`.

**Where to start when one of these is built.** Early drafts of some parts are no longer in the code, because the app never used
them and they would have to be reworked anyway. They are kept in the history. The last commit that has them all is `207fca4`
(`git show 207fca4:PATH`):

| Part | Draft |
|---|---|
| Timecode over MIDI, over Bluetooth; warning about drift | `crates/rr-timecode/src/` `mtc.rs`, `ble.rs`, `drift.rs` |
| Formatting SD cards, spanning cards | `crates/rr-storage/src/sd_card.rs` |
| Cloud upload | `crates/rr-storage/src/cloud_rclone.rs` |
| A third full copy, splitting long takes | `crates/rr-storage/src/` `mirror.rs`, `writer_thread.rs` |
| Snapshots with Recall Safe, placing files by timecode | `crates/rr-storage/src/` `snapshots.rs`, `conform.rs` |
| Binding a drive by its volume | `crates/rr-storage/src/volume_guid.rs` |
| A second ASIO device on its own clock | `crates/rr-core/src/asrc.rs` |
| Clip finder | `crates/rr-playback/src/clip_finder.rs` |
| Mix Guardian | `crates/rr-intelligence/src/mix_guardian.rs` |

The files each crate has today are listed in `ARCHITECTURE_MODULARITY.md`.

---

## Execution Order & Dependencies

### Milestone 1 — `rr-bwf` (Foundation: Crash-Safe Audio Files & Metadata)
- **Key Contracts:** Poly + Mono BWF/RF64 (16/24/32f), dual `iXML 2.10` + `bext.Description` `sTRK` tags, WAV `cue ` pre-roll marker, 5s/1s header flush, bit-identical SHA-256 in-place re-tag, Windows filename sanitizer + `\\?\` paths, `S001` / `T01` defaults, `mediainfo` + `ffprobe` CI proof.

### Milestone 2 — `rr-timecode` (Sync, LTC & Auto-Roll)
- **Key Contracts:** All 6 framerates (`23.976` default), exact integer `1000/1001` pull-down math, midnight rollover (`23:59:59 -> 00:00:00`), free-run fallback on mid-take LTC loss, `±0.5` frame drift watchdog, Auto-Roll + 5s pre-roll, BLE trait (Tentacle/LockitBT).

### Milestone 3 — `rr-core`, `rr-storage` & `rr-diagnostics` (The Crashproof Engine)
- **`rr-core`:** Dugan automixer, mix filters (`Ø`, 80Hz HPF, 0–20ms delay, `-1.0 dBFS` limiter), calibration tone. Sound devices (WASAPI, ASIO), pre-roll, meters (60fps, `-20 dBFS`), headphones (exclusive solo, separate `SLATE` vs hard-blocked `PL`) and the patchbay are in the desktop app.
- **`rr-storage`:** checksums (XXH64/SHA-256) and `.mhl` lists, copies that are read back, take list (`project.json` + SQLite WAL), mono files, speech models. Writing to two drives and Safe Eject are in the desktop app.
- **`rr-diagnostics`:** sound priority and no sleep, pre-flight check, which driver blocks the computer, power supply, updates. Watching the sound callback and restarting a driver are in the desktop app.
- **Window crash survival:** in the desktop app (`docs/RELIABILITY_AND_DPC.md` §1).
- **Tests with faults in them:** `docs/RELIABILITY_AND_DPC.md` §5.

### Milestone 4 — `rr-reports` & `rr-control` (Delivery & Cart Ecosystem)
- **`rr-reports`:** Landscape PDF Sound Report (with strikethrough False Takes & logo), CSV, Avid ALE, `.RPP` export. The wrap pack is in the desktop app.
- **`rr-control`:** names and colours from Mixing Station, wireless RF receivers (Shure and Sennheiser EW-DX built; Sound Devices A20, Wisycom, Lectrosonics wait for the makers' protocol documents), MIDI MMC + bidirectional Mackie Control, GPIO/Serial, 3-pedal USB default, `127.0.0.1`-default HTTP/WS + PIN/QR LAN Web Companion.

### Milestone 4.5 — Show Playback, Thumper, BPM & Toolkit
- **`rr-playback`:** automatic tempo and the spectrum analyser.
- **Desktop app:** take playback, songs while recording, cue points, A-B loop, varispeed, thumper and click, sample pads.

### Milestone 5 — `apps/desktop` (Tauri v2 + React Precision Instrument UI)
- Follow `docs/DESIGN_PHILOSOPHY.md`, `docs/UI_WIREFRAMES.md`, `docs/ARCHITECTURE_MODULARITY.md`, and `docs/ui-references/screen1..4`.
- Modular `ipc/`, `stores/`, and atomic `components/` (`<= 250` lines/file): Main Cart View (no Circle button, big Scene/Take steppers + `SlateKeypadModal`, compact HP strip, full-width columnar Take Browser without default Roll), Crosspoint I/O Matrix, Show Playback + Sample Pad, Reports + FFT/Spectrogram + DPC Pre-Flight, Sun/Exterior Mode, `UI SCALE`, Offline Prep Mode, `resonate-profile.json`.

### Milestone 6 — Windows Packaging & Hardware Verification
- Windows `.msi` installer + zero-install Portable `.zip` (`portable.flag`), silent non-blocking update check, offline Whisper model 1-click downloader, real Windows ASIO/Dante/DPC field-test checklist.

### Milestone 7 — Signature Differentiators (`docs/SIGNATURE_FEATURES.md` & `docs/SIDES_INTEGRATION.md`)
- Offline `whisper.cpp` Take Intelligence (post-take default, live auto-follow toggleable, auto-pauses if DPC > 1ms, Studio NDA zero-AppData mode).
- PDF Sides (2-up, watermark strip, revision colors, Dual Dialogue, Boom Op LAN sync + pinned script cues, line-to-take playback jump) + Call Sheet importer.
- Real-Time Mix Guardian QC Radar (RF hits, wind/HVAC hum, `Ø PHASE`), Time-Machine 5–15m Rehearsal Buffer.
- Public open-source **`v1.0.0`** release only after M1–M7 are complete and field-tested on Windows.
