# BUILD_PLAN.md — Master Execution Plan (Milestones 1–7)

This is the single ordered execution map unifying `SPEC.md`, `DESIGN_PHILOSOPHY.md`, `DECISIONS_Q1_Q30.md`, `DECISIONS_Q31_Q60.md` (incl. Q61–Q63), and all technical docs in `docs/`.

---

## Execution Order & Dependencies

### Milestone 1 — `rr-bwf` (Foundation: Crash-Safe Audio Files & Metadata)
- **Submodules:** `error.rs`, `riff.rs`, `rf64.rs`, `bext.rs`, `ixml.rs`, `cue.rs`, `writer.rs`, `reader.rs`, `retag.rs`, `crash_recovery.rs`, `sanitize.rs`.
- **Key Contracts:** Poly + Mono BWF/RF64 (16/24/32f), dual `iXML 2.10` + `bext.Description` `sTRK` tags, WAV `cue ` pre-roll marker, 5s/1s header flush, bit-identical SHA-256 in-place re-tag, Windows filename sanitizer + `\\?\` paths, `S001` / `T01` defaults, `mediainfo` + `ffprobe` CI proof.

### Milestone 2 — `rr-timecode` (Sync, LTC & Auto-Roll)
- **Submodules:** `types.rs`, `framerate.rs`, `ltc_synth.rs`, `ltc_decode.rs`, `tod.rs`, `mtc.rs`, `ble.rs`, `auto_roll.rs`, `drift.rs`.
- **Key Contracts:** All 6 framerates (`23.976` default), exact integer `1000/1001` pull-down math, midnight rollover (`23:59:59 -> 00:00:00`), free-run fallback on mid-take LTC loss, `±0.5` frame drift watchdog, Auto-Roll + 5s pre-roll, BLE trait (Tentacle/LockitBT).

### Milestone 3 — `rr-core`, `rr-storage`, `rr-diagnostics` & `rr-daemon` (The Crashproof Engine)
- **`rr-core`:** `bitset.rs` (512ch), `backend.rs`, `virtual_backend.rs`, `wasapi.rs`, `asio.rs` (MIT-clean COM + `rr-asio-worker` shared-memory Dual-ASIO), `ring_buffer.rs` (`rtrb` 3–10s), `metering.rs` (60fps, `-20 dBFS`, expanded broadcast scale), `monitor_matrix.rs` (3-mode DVS HP, exclusive solo, stereo link, separate `SLATE` vs hard-blocked `PL`), `dugan.rs`, `mix_dsp.rs` (`Ø`, 80Hz HPF, 0–20ms delay, `-1.0 dBFS` limiter), `patchbay.rs`, `asrc.rs`, `tone_gen.rs`.
- **`rr-storage`:** `mirror.rs` (Primary + Backup + 3rd full mirror), `writer_thread.rs` (64–256MB queues), `sd_card.rs` (Live/Post-Take, read-back SHA-256, 2MB insert probe, Safe exFAT 128KB formatter, Safe Eject, card spanning), `volume_guid.rs`, `checksum.rs` (XXH64/SHA-256), `mhl.rs`, `catchup.rs`, `cloud_rclone.rs`, `project_db.rs` (portable `project.json` + SQLite WAL + `audit.jsonl`), `snapshots.rs`, `conform.rs`.
- **`rr-diagnostics`:** `jitter.rs` (QPC), `set_mode.rs` (Core-0/MMCSS/`timeBeginPeriod`), `preflight.rs`, `etw_dpc.rs`, `wedge_reset.rs` (hard-wedge auto-reset + 2-in-30s circuit breaker), `power_ups.rs`.
- **`rr-daemon`:** Out-of-process Named Pipe / Unix Socket IPC, `STATE_FULL`/`STATE_DELTA`, Watchdog, UI crash survival.
- **Chaos Proof:** All 4 mandatory CT 111 chaos tests (`docs/RELIABILITY_AND_DPC.md` §5).

### Milestone 4 — `rr-reports` & `rr-control` (Delivery & Cart Ecosystem)
- **`rr-reports`:** Landscape PDF Sound Report (with strikethrough False Takes & logo), CSV, Avid ALE, `.RPP` export, 1-Click DIT Wrap Pack.
- **`rr-control`:** Mixing Station universal OSC/REST/WS bridge, wireless RF receivers (Shure and Sennheiser EW-DX built; Sound Devices A20, Wisycom, Lectrosonics wait for the makers' protocol documents), MIDI MMC + bidirectional Mackie Control, GPIO/Serial, 3-pedal USB default, `127.0.0.1`-default HTTP/WS + PIN/QR LAN Web Companion.

### Milestone 4.5 — `rr-playback` (Show Playback, Thumper, BPM & Toolkit)
- **Submodules:** `take_player.rs` (hard-yields on REC), `show_engine.rs` (simultaneous Play+REC, Multi-Bus PA/Earwig/LTC/Video Village/Thumper), `thumper.rs` (`50 Hz` accented Beat-1 pulse), `bpm.rs` (Auto-BPM + Tap + Grid), `markers.rs`, `varispeed.rs`, `sample_pad.rs`, `playlist.rs`, `spectrum.rs` (FFT + Waterfall Spectrogram), `clip_finder.rs`.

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
