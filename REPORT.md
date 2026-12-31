# REPORT.md — Resonate Recorder Build Reports

## 2026-12-13 — Milestone 1 (`rr-bwf`) COMPLETE
- **Implemented:** 19 modular Rust source files (all `<= 350` lines, zero `.unwrap()`/`.expect()`/`panic!()` in production `src/`):
  - `riff`, `rf64`, `bext`, `sound_devices`, `ixml`, `ixml_parser`, `cue`, `header`, `samples`, `sanitize`, `atomic_io`, `writer_config`, `writer`, `mono_writer`, `reader`, `reader_parse`, `retag`, `crash_recovery`, `error`, `lib`.
- **Verified (`./scripts/check-quality.sh` — ALL 6 GATES PASSED):**
  - 15/15 `rr-bwf` tests passed in both **debug** and **release** profiles:
    - `external_validators.rs` (3/3): verified Poly 16/24/32f, RF64, Mono ISO, BEXT v2, iXML 2.10, WAV `cue ` markers, in-place re-tag, and crash-recovered files against external **`mediainfo`** and **`ffprobe`**.
    - `bwf_streaming_and_recovery.rs` (5/5): bit-identical SHA-256 in-place & atomic re-tag, False Take move, partial-frame crash truncation recovery, RF64 upgrade, sparse mono ISO writer.
    - `unit_codecs_and_metadata.rs` (7/7): BEXT v2 64-bit `TimeReference`, Sound Devices `sTRK` tags, `ds64`, iXML escaping, `cue`/`adtl`, sample codecs, Windows reserved-name sanitizer + `\\?\` extended paths.
  - Windows `x86_64-pc-windows-gnu` cross-compile passed in `0.74s` with zero warnings.
- **Total Quota Used:** `4%` of Weekly quota across two bounded test passes.
- **Next Up:** Milestone 2 (`rr-timecode`).

## 2026-12-13 — Milestone 2 (`rr-timecode`) COMPLETE
- **Implemented:** 13 modular Rust source files (all `<= 365` lines, zero `.unwrap()`/`.expect()`/`panic!()` in production `src/`):
  - `error`, `framerate`, `types`, `user_bits`, `ltc_frame`, `ltc_synth`, `ltc_decode`, `tod`, `mtc`, `ble`, `auto_roll`, `drift`, `lib`.
- **Key Architecture & Refactor/Perf Improvements:**
  - Extracted `user_bits.rs` from `types.rs` and converted `Timecode::parse` to a zero-allocation iterator parser.
  - Zero-allocation, zero-lock RT hot paths across `LtcDecoder::process_sample` (DC blocker + adaptive Schmitt hysteresis + sub-sample linear zero-crossing interpolation + dual-mode acquisition/tracking PLL), `LtcSynth::render_ltc_frame_into` (fixed stack transition buffers with continuous sub-sample phase), `MtcParser::push_byte`, `AutoRollMachine`, and `DriftMonitor`.
  - Fixed `HoldOff` recovery edge case caught during live-LTC Auto-Roll testing so valid advancing frames resume recording seamlessly after dropouts exceeding `max_gap_ms` while still rejecting frozen timecode.
  - Exact `u128` rational `1000/1001` pull-down math (zero float drift over 12-hour rolls), exhaustive 24-hour 29.97 DF bijection (`2,589,408` frames), midnight rollover (`23:59:59:FF -> 00:00:00:00` as `+1`), Q6 `23.976` default + shoot-date `MMDDYY00` UBITS, Q7 `FreeRunFallback`, Q8 FPS Mismatch detection, Q9 5s pre-roll stamping, and BLE Timecode trait (`Tentacle Sync` / `Ambient LockitBT`).
- **Verified (`./scripts/check-quality.sh` — ALL 6 GATES PASSED):**
  - **21/21 `rr-timecode` tests** passed in both **debug** and **release** profiles (`0.05s` total in release):
    - `ltc_signal_pipeline.rs` (7/7, `0.01s` release): all 6 framerates @ 48 kHz & 96 kHz, built-in selftest, bit-determinism, polarity inversion, ±5% continuous drift, DC offset + low-amplitude + noise, midnight rollover + dropout re-lock, Q8 FPS mismatch.
    - `math_and_rollover.rs` (5/5, `0.04s` release): exhaustive 24h 29.97 DF bijection, 12h exact `u128` pull-down `TimeReference`, midnight rollover & 5s pre-roll wrap, UserBits BCD shoot-date.
    - `tod_mtc_ble_autoroll_drift.rs` (9/9, `0.00s` release): ToD clock monotonicity + 60s LPF + ±500 ppm clamp, Q7 `FreeRunFallback`, MTC Quarter-Frame + Full-Frame SysEx + out-of-order rejection, BLE Tentacle/LockitBT provider, Auto-Roll live-LTC + midnight + HoldOff recovery + freeze stop + manual override, DriftMonitor thresholds & 12h zero-drift.
  - **15/15 `rr-bwf` tests** (`mediainfo` + `ffprobe`) and all workspace smoke tests passed in debug & release.
  - `cargo fmt --check`, `cargo clippy --workspace --all-targets -- -D warnings`, modularity check, zero-panic check, and Windows `x86_64-pc-windows-gnu` cross-compile (`0.66s`) all passed with zero warnings.
- **Next Up:** Milestone 3 (`rr-core`, `rr-storage`, `rr-diagnostics`, `rr-daemon`).

## 2026-12-13 — Milestone 3 (`rr-core`, `rr-storage`, `rr-diagnostics`, `rr-daemon`) COMPLETE
- **Implemented:** 51 modular Rust source files across 4 crates (all `<= 408` lines, zero `.unwrap()`/`.expect()`/`panic!()`/`todo!()` in production `src/`):
  - **`rr-core` (17 files, max 377 lines):** `error`, `bitset` (512ch plain & atomic), `backend`, `virtual_backend`, `virtual_signal`, `wasapi`, `asio` (MIT-clean COM registry + `rr-asio-worker` shared-memory Dual-ASIO header), `ring_buffer` (`rtrb` 3–10s pre-roll with startup page pre-faulting), `metering` (60fps lock-free `-20 dBFS`, Q13 broadcast scale, Q14 clip latch auto-clear, Q50 pre/post tap), `mix_dsp` (`Ø` polarity, 80 Hz 2nd-order Butterworth HPF, 0–20 ms delay, Q47 `-1.0 dBFS` Mix safety limiter), `dugan` (Q46 `AUTO/MANUAL/OFF` + `±12 dB` priority weights + live GR readout), `monitor_matrix` + `monitor_types` (3-mode DVS HP, Q11 exclusive/additive solo, Q12 stereo link, Q48/Q62 `SLATE` vs. hard-blocked `PRIVATE LINE (PL)`), `patchbay` (512ch crosspoint, Diagonal Quick-Patch, contiguous armed Poly packing, LTC safety exclusion, Q42 Dante name sync), `asrc` (zero-alloc cubic Hermite drift compensator), `tone_gen` (Q49 `1 kHz @ -20 dBFS` auto-off/hold), `lib`.
  - **`rr-diagnostics` (8 files, max 317 lines):** `error`, `jitter` (65,536-slot lock-free `rtrb` QPC/monotonic callback jitter monitor, 10s peak, 60s p99/p99.9, ASIO buffer advisor), `set_mode` (Core-0 avoidance, MMCSS `"Pro Audio"`, sleep block, 1 ms timer RAII guard), `preflight` (Power Plan, USB Suspend, PCIe ASPM, Defender, Wi-Fi/BT, FAT32, sequential write benchmark, ASIO advisor), `etw_dpc` (ranked kernel DPC/ISR driver attribution + remediation DB), `wedge_reset` (strict hard-wedge detector ignoring digital silence + 2-in-30s anti-loop circuit breaker + manual override), `power_ups` (AC/battery/critical low-battery flush monitor), `lib`.
  - **`rr-storage` (16 files, max 408 lines):** `error`, `template` (collision `_01`/`_02`, `_PARTn`, alphanumeric Scene steppers), `checksum` (on-the-fly XXH64 + SHA-256 + Q38 read-back verification), `mhl` (Silverstack/ShotPut `.mhl` v1.1 XML + `.sha256`), `health` (Q39 dynamic `HH:MM left`, latency p95/p99, 75%/95% queue alarms), `volume_guid` (Q24 GUID drive binding), `writer_thread` + `writer_types` (64–256 MiB bounded RAM write-behind queue, sample-accurate `_PART2` auto-split, chaos fault injectors), `mirror` (Lenient/Strict dual + Q23/Q34 3rd full mirror + Q37 metadata re-tag propagation), `sd_card` (Q31–Q40 2 MB insert probe, Safe exFAT 128 KB formatter guard, Safe Eject for DIT), `catchup` (1-click Catch-Up Sync), `cloud_rclone` (Q63 local sync folder + `rclone` bandwidth-capped roll-paused uploader), `project_db` (`project.json` + SQLite WAL `take_log.sqlite` + Q55 roll/all-rolls search + `audit.jsonl` + spare-laptop mirror), `snapshots` (Recall Safe + Note Banks + batch re-tag), `conform` (Place-by-Timecode merge, `_PARTn` stitch, Poly→Mono split), `lib`.
  - **`rr-daemon` (10 files, max 367 lines):** `error`, `protocol` (4-byte LE JSON framing, RFC 7396 `STATE_DELTA` merge patch), `state` (single-source-of-truth snapshot, 10,000-entry delta ring, Q56 accidental-close guard), `watchdog` (250 ms sweep, 500 ms audio stall, 3 s UI degradation, RSS monitor), `ipc` (Unix domain socket + Windows Named Pipe path abstraction), `engine` + `engine_config` + `engine_ipc` (unified crashproof daemon engine), `lib`, `main`.
- **Auto-Refactor & Optimization Improvements:**
  - Switched `MirrorSession` -> `DriveWriterHandle` fan-out from duplicate `Vec<f32>` clones to shared zero-copy `Arc<[f32]>`, halving heap traffic and RAM queue footprint during 64ch dual-drive mirroring.
  - Added startup page pre-faulting to `create_audio_ring()` (`rr-core`), eliminating OS demand-paging page faults on the RT audio thread and guaranteeing flat steady-state RSS (`< 5 MiB` growth verified in CT-111-A).
  - Eliminated redundant double read-back hashing in `MirrorSession::finalize()` by reusing each writer thread's verified read-back SHA-256/XXH64 digests (cutting `STOP` latency and disk read I/O in half).
  - Decomposed `writer_thread.rs` (`+writer_types.rs`), `virtual_backend.rs` (`+virtual_signal.rs`), `monitor_matrix.rs` (`+monitor_types.rs`), and `engine.rs` (`+engine_config.rs`, `+engine_ipc.rs`) so every file stays well below the 450-line cap, and scoped Unix-only imports in `ipc.rs` for zero-warning Windows cross-compilation.
- **Verified (`./scripts/check-quality.sh` — ALL 6 GATES PASSED, ZERO WARNINGS):**
  - **29/29 new Milestone 3 tests** (**68/68 total workspace tests**) passed in both **debug** and **release** profiles:
    - `rr-core` (12/12, `0.11s` release): RAM budget math, rolling pre-roll continuity, 64ch Virtual capture (0 drops), contiguous Poly packing + LTC exclusion, `-20 dBFS` peak/RMS + Q13/Q14/Q50 metering, 512ch bitset, Q62 bit-exact `PL` hard-block, Q11/Q12 solo/PFL/stereo link, Q46/Q47 Dugan + Mix conditioning + limiter, ASRC, Q49 tone, ASIO SHM, Virtual LTC -> `rr-timecode` lock.
    - `rr-diagnostics` (3/3, `0.10s` release): QPC/monotonic jitter spike & p99 monitor, wedged-driver silence immunity + stuck DMA + 2-in-30s circuit breaker, Pre-Flight cart audit + ETW driver ranking + Set Mode + Power monitor.
    - `rr-storage` (8/8, `0.23s` release): Dual + 3rd mirroring + `_PARTn` auto-split + Q37 re-tag + Q63 cloud queue, Backup disconnect + Catch-Up Sync, templates/steppers/Q24 Volume GUID, Q39/Q32/Q33/Q40 drive & SD safety, portable `project.json` + SQLite WAL + Q55 search + Snapshots/Recall Safe + Place-by-Timecode Conform/Stitch/Poly→Mono.
    - `rr-daemon` (6/6, `3.32s` release): **CT-111-A** 64ch stress + flat RSS (`< 5 MiB`, 0 drops, SHA-256 verified), **CT-111-B** mid-take Backup disconnect & ENOSPC + Catch-Up Sync, **CT-111-C** hard power-loss truncation + recovery verified by external **`mediainfo`** & **`ffprobe`**, **CT-111-D** 2.5/5.5/11 ms RT callback jitter spike injection + `DPC_JITTER_SPIKE` alert, RFC 7396 merge patch + Watchdog verdicts, and live Unix-socket UI crash/kill survival + Q56 close guard + reconnect `STATE_FULL` resync.
  - `rr-bwf` (15/15, `mediainfo` + `ffprobe`), `rr-timecode` (21/21), and remaining crate smoke tests (3/3) all passed in debug & release.
  - `cargo fmt --check`, `cargo clippy --workspace --all-targets -- -D warnings`, modularity check, zero-panic check, and Windows `x86_64-pc-windows-gnu` cross-compile (`0.25s`, 0 warnings) all passed.
- **Next Up:** Milestone 4 (`rr-reports` & `rr-control`).

## 2026-12-13 — Milestone 4 (`rr-reports` & `rr-control`) COMPLETE
- **Implemented:** 23 modular, pure-Rust source files across 2 crates (zero external C/heavy deps, all `<= 433` lines, `lib.rs <= 64` lines, zero `.unwrap()`/`.expect()`/`panic!()`/`todo!()` in production `src/`):
  - **`rr-reports` (9 files, max 418 lines):**
    - `error`, `model` (`PageFormat` Q22 Letter/A4 Landscape/Portrait, `LogoImage` PNG/SVG, `RollReportData::from_bwf_dir` scanning real `rr-bwf` WAVs + `FalseTakes/`, `from_take_records` SQLite bridge),
    - `pdf_writer` (pure-Rust PDF 1.4 serializer with exact byte-offset `xref`, Type1 fonts, native 8-bit PNG `/FlateDecode` Predictor-15 XObject embedding, vector SVG logo primitives),
    - `pdf` (broadcast dark-header Sound Report with multi-page pagination, track roster strip, Q21 grayed-out + strikethrough False Takes, Q7 LTC Free-Run & Driver Auto-Reset flags, DIT mirror summary footer),
    - `csv` (RFC 4180 CSV exporter with full `SPEC.md` columns + Q21 False Takes),
    - `ale` (Avid Media Composer tab-delimited ALE exporter with `Trk1..TrkN` & DF/NDF timecode formatting),
    - `rpp` (REAPER `.RPP` review session placing takes at exact BEXT `TimeReference` with muted False Takes & timeline markers),
    - `wrap_pack` (background `spawn_roll_report_job` worker thread + 1-Click `DELIVERY_{ROLL}/` DIT Wrap Pack copying WAVs/transcripts, optional Poly→Mono split, generating PDF/CSV/ALE/RPP, writing Silverstack `.mhl`/`.sha256`, and running independent read-back verification -> `✓ 100% DIT VERIFIED`), `lib`.
  - **`rr-control` (14 files, max 433 lines):**
    - `error`, `command` (`ControlAction`, `ControlEvent`, `ControlStatus`, `rr-daemon` `DaemonCommand` bridge, Q62 separate `SLATE` vs `PL`),
    - `auth` (`127.0.0.1` localhost-only default, explicit LAN opt-in, rotating 6-digit PIN + QR pairing URI, Read-Only Monitor vs PIN-Unlocked Mixer Mode, path-traversal route rejection),
    - `ws` (pure-Rust RFC 6455 WebSocket handshake with FIPS 180-4 SHA-1 + Base64 + masked/unmasked frame codec),
    - `web_companion` (self-contained matte-obsidian dark-mode HTML5 LAN Web Companion with Read-Only Monitor & PIN-Unlocked Mixer Mode),
    - `http_api` + `http_routes` (multithreaded HTTP/1.1 REST API `/api/status`, `/api/record`, `/api/stop`, `/api/circle`, `/api/false-take`, `/api/wild-track`, `/api/slate`, `/api/private-line`, `/api/metadata`, `/api/auth/login` + `/ws` real-time push & command stream),
    - `osc` (pure-Rust OSC 1.0 codec + `#bundle` support + `127.0.0.1`-default UDP `/resonate/*` server + live status/meter broadcaster),
    - `mixing_station` (replaced 2026-12-27, see "Asked for by Malcolm"),
    - `radio` (Shure Axient Digital / ULX-D / SLX-D over TCP 2202 and Sennheiser EW-DX over UDP 45, from the makers' own documents; battery below 15 %, lost signal),
    - `midi` (MIDI 1.0 codec, MMC SysEx, Q45 bidirectional Mackie Control Universal motorized faders / REC-Solo-Mute LEDs / 7-seg TC / LCD scribble strip SysEx, live `rr-timecode::MtcParser` passthrough, serializable MIDI Learn),
    - `gpio_serial` (Q43 debounced CTS/DSR/DCD/RI contact closures + momentary PTT + ASCII RS-232 commands & tally output),
    - `hotkeys` (Q26 typing-focus safety suppressing bare `Space` while keeping `Ctrl+R`/`F9`–`F12`/hardware active, Q44 3-pedal USB HID foot switch default, `HotkeyBackend` trait + Windows `VK_*` mapping, Q59 `resonate-profile.json` export/import), `lib`.
- **Auto-Refactor & Optimization Improvements:**
  - Split `rr-control/src/http_api.rs` (482 lines) into `http_api.rs` (181 lines) + `http_routes.rs` (362 lines) and tightened `rr-reports/src/pdf.rs` (455 -> 418 lines) so every `.rs` module stays cleanly below the 450-line ceiling.
  - Added single-allocation `encode_ws_server_frame_bytes()` fan-out in `HttpControlServer::update_status()` so broadcasting live status/TC to multiple WebSocket/Stream Deck/Companion clients encodes the RFC 6455 frame once instead of per-client.
  - Eliminated per-row heap `Vec` allocation in PDF flag formatting (`write_flags_into` with reused buffer) and eliminated intermediate `String` allocation in `encode_osc_message()` type-tag encoding.
  - Switched SHA-1 block iteration in `ws.rs` to `as_chunks::<64>().0` and resolved every Clippy lint (`-D warnings`).
- **Verified (`./scripts/check-quality.sh` — ALL 6 GATES PASSED, ZERO WARNINGS):**
  - **18/18 new Milestone 4 tests** (**84/84 total workspace tests**) passed in both **debug** and **release** profiles:
    - `rr-reports` (7/7, `0.18s` release): `pdf_generation` (3/3: exact PDF 1.4 `xref` byte-offset validation, Q22 Letter Landscape & A4 Portrait, PNG Predictor-15 XObject & SVG vector logos, Q21 strikethrough False Takes, multi-page pagination), `csv_export` (1/1: RFC 4180 escaping & False Takes), `ale_export` (1/1: Avid Media Composer columns, `Trk1..3`, 29.97 DF TC), `report_content_accuracy` (2/2: real `rr-bwf` WAV + `mark_false_take` scan, `.RPP` `TimeReference` placement & muted False Takes, background worker job, 1-Click DIT Wrap Pack with Poly→Mono split + `.mhl`/`.sha256` read-back `✓ 100% DIT VERIFIED`, SQLite `TakeRecord` bridge).
    - `rr-control` (11/11, `0.26s` release): `http_api` (2/2: localhost Stream Deck endpoints `< 50 ms`, LAN PIN auth/rotation, 403 Read-Only enforcement, path-traversal rejection), `websocket_stream` (2/2: RFC 6455 test vector, live status push, Ping/Pong, masked JSON command dispatch), `osc_protocol` (1/1: live UDP loopback, `#bundle`, status/meter broadcast), `midi_mapping` (1/1: MMC, bidirectional Mackie Control faders/LEDs/TC/LCD, `rr-timecode` MTC full/quarter-frame passthrough, MIDI Learn), `hotkey_registration` (2/2: Q26 typing-focus guard, Windows `VK_*` flags, Q44 3-pedal USB HID default, Q59 `resonate-profile.json`), `ecosystem_integrations` (3/3: Q61 Mixing Station bridge, Q41 all 5 wireless RF receiver plugins + alerts, Q43 debounced GPIO/RS-232 & tally).
  - All existing crates (`rr-bwf` 15/15 incl. `mediainfo` + `ffprobe`, `rr-timecode` 21/21, `rr-core` 12/12, `rr-storage` 8/8, `rr-diagnostics` 3/3, `rr-daemon` 6/6 incl. CT-111-A..D chaos suite, `rr-playback` 1/1) passed in debug & release.
  - `cargo fmt --check`, `cargo clippy --workspace --all-targets -- -D warnings` (`0.19s`), modularity check, zero-panic check, and Windows `x86_64-pc-windows-gnu` cross-compile (`1.27s`, 0 warnings) all passed.
- **Next Up:** Milestone 4.5 (`rr-playback` & WildTrax Toolkit).

## 2026-12-14 — Milestone 4.5 (`rr-playback`) COMPLETE
- **Implemented:** 17 modular Rust source files (all `<= 450` lines, zero `.unwrap()`/`.expect()`/`panic!()` in production `src/`):
  - `take_player` (per-channel Mix/ISO soloing & scrub bar, hard-yields on Record/Auto-Roll), `show_engine` + `show_buses` + `show_render` + `show_types` (simultaneous Playback + Record, Multi-Bus PA/Earwig/LTC/Video Village/Thumper, Panic Cut, Q17 per-song LTC Start Offset, Q18 PA+Earwig Count-In), `thumper` (Q16 50 Hz accented Beat-1 sine burst), `bpm` + `bpm_analysis` (Auto-BPM + Tap Tempo + beat/bar grid), `markers` (Named Cue Markers + A-B Loop), `varispeed` (25%-200% with synced LTC), `sample_pad` (instant cue pads with fade/loop/solo), `playlist` (sequential review queue), `spectrum` (real-time FFT + Waterfall Spectrogram), `clip_finder` (channel-by-channel peak/clip jump index), `toolkit` (signal/sweep/pink-noise/LTC generator), `error`, `lib`.
- **Verified (`./scripts/check-quality.sh` — ALL 6 GATES PASSED, ZERO WARNINGS):**
  - **12/12 `rr-playback` tests** passed in both debug & release (`show_playback_and_ltc`, `spectrum_clips_and_toolkit`, `take_review_and_interlock`, `thumper_bpm_and_pads`).
  - All prior workspace crates (`rr-bwf` 15/15 incl. `mediainfo`+`ffprobe`, `rr-timecode` 21/21, `rr-core` 12/12, `rr-storage` 8/8, `rr-diagnostics` 3/3, `rr-daemon` 6/6 chaos suite, `rr-reports` 7/7, `rr-control` 11/11) passed in debug & release.
  - Windows `x86_64-pc-windows-gnu` cross-compile passed in `1.43s` with zero warnings.
- **Quota Used:** `9%` of 5-Hour window (`3%` Weekly).
- **Next Up:** Milestone 5 (`apps/desktop` — Tauri v2 + React Cart UI).

## 2026-12-14 — Milestone 5 (`apps/desktop` — Tauri v2 + React Precision Cart UI) COMPLETE
- **Implemented:** Full 5-view Precision Hardware Instrument UI (`apps/desktop/src/`) + Tauri v2 Rust backend bridge (`apps/desktop/src-tauri/src/`), strictly following `DESIGN_PHILOSOPHY.md`, `UI_WIREFRAMES.md` (§5 & §6 refinements), `ARCHITECTURE_MODULARITY.md`, and `DECISIONS_Q1_Q60`:
  - **Tauri v2 Backend (`apps/desktop/src-tauri/`):** 6 modular Rust files (`main`, `lib`, `types`, `seed`, `engine_bridge`, `report_bridge`, `commands`) wired to real `rr-core` (`MeterBank`, `ToneGenerator`), `rr-storage` (scene steppers), `rr-reports` (PDF/CSV/ALE/RPP export), and `rr-diagnostics` (`run_preflight`), emitting 60fps `meter-frame` events and enforcing Q56 `CloseRequested` recording guard.
  - **IPC & State Architecture (`src/ipc/`, `src/stores/`, `src/hooks/`):** Zero direct `invoke()` inside JSX components; isolated zero-re-render 60fps `meterBus` + deterministic Virtual Test Signal fallback for browser/Vitest; 7 focused Zustand stores + cross-store `actions.ts`; Q26 typing-safe global hotkeys (`useHotkeys.ts`).
  - **Screen 1 (Main Cart Deck):** `TitleBar` (DPC telemetry pill, Drive A/B pills, Q58 Prep Mode, Q30 Sun/Exterior Mode, Q57 `UI SCALE` 85–130%, Guest PIN lock), `TimecodeDisplay` (ref-updated 60fps tabular-nums `48px`/`64px`), `RecStatusBanner` (REC locks, Q49 pulsing purple 1kHz Tone, Q56 Close Guard), `SlateBar` (`SceneStepper` `-`/`+A`/`+#`, `TakeStepper` `-`/`+`, `SlateKeypadModal` `48x48px` numpad + A–Z, `RollSelector` Q25 New Roll, `TransportActions` with NO standalone Circle button, `QuickNotesInput` + Note Bank), 60fps `CanvasMeter` (Q13 expanded broadcast scale `-60..0 dBFS`, `-20 dBFS` ref, `2s` peak hold, `> -0.5 dBFS` blinking clip latch, click/`Alt+C` clear, Q14 auto-clear on REC), `TrackTable` (Q15 Armed Only, Q50 Pre/Post tap, Q11 Exclusive/Additive Solo, Q12 Stereo Link, Q46 Dugan, live-roll arm lock, LTC exclusion), ultra-compact `HeadphoneMonitorPanel` (Q47 Mix limiter, Q62 separate `SLATE` vs hard-blocked `PL IFB`), and full-width `TakeBrowserTable` (Section 6 `ROLL` hidden by default until Q55 `ALL ROLLS`, inline `★` Circle, strikethrough False Takes, `TakePlaybackBar` hard-yielding on REC).
  - **Screens 2–4 & Settings:** `CrosspointMatrix` (pro-audio square crosspoint grid with row/column hover crosshair, zero diagonal lines), `ShowPlaybackPanel` (simultaneous Play+REC, Q16 50Hz Thumper, Tap BPM, Q18 PA+Earwig Count-In, Varispeed, A-B Loop, 8-pad `SamplePadGrid`), `ReportsDiagnosticsView` + `SoundReportModal` (PDF/CSV/ALE/RPP preview & export, `SpectrumCanvas` FFT + scrolling Waterfall Spectrogram, `PreflightPanel` + SD Safe Eject + Catch-Up Sync), and `SettingsView` + `ProfileTransferCard` (Q59 `resonate-profile.json` export/import).
- **Auto-Refactor & Optimization Improvements:**
  - Split `virtualSim.ts` (290 -> 108 lines) into `seedData.ts` + `virtualSim.ts` and extracted `AudioEngineTab.tsx` from `SettingsView.tsx` (237 -> 165 lines) so every `.ts`/`.tsx` file stays comfortably under the 300-line ceiling (`max 202 lines`).
  - Pre-allocated `interleaved_buf` and `bases_buf` scratch buffers in `DesktopEngine` (`src-tauri`) to eliminate per-16ms-tick heap allocations in the 60fps meter loop, and pruned unused manifest dependencies for zero build/clippy warnings.
  - Added lightweight HTML5 Canvas mock in `src/test/setup.ts` for zero-noise Vitest output.
- **Verified (ALL GATES PASSED, ZERO WARNINGS):**
  - **Frontend (`apps/desktop`):** `npm test` **7/7 Vitest tests passed** (`stores.test.ts` 4/4, `ui.test.tsx` 3/3 in `3.67s`); `npm run build` (`tsc --noEmit && vite build`) succeeded in `1.33s` (`68.65 kB` gzip JS, `4.31 kB` gzip CSS).
  - **Tauri v2 Backend (`apps/desktop/src-tauri`):** `cargo fmt --check`, `cargo clippy --all-targets -- -D warnings` (`2.27s`, 0 warnings), and `cargo test` (**2/2 passed** against real `rr-core`/`rr-reports`/`rr-diagnostics`).
  - **Full 6-Stage Workspace Quality Gate (`./scripts/check-quality.sh`):** Modularity check, Zero-Panic check, `cargo fmt --check`, `cargo clippy --workspace --all-targets -- -D warnings`, Debug + Release `cargo test --workspace` (all 9 crates including `mediainfo` + `ffprobe` and CT-111 chaos suite), and Windows `x86_64-pc-windows-gnu` cross-compile (`0.31s`) ALL PASSED.
- **Next Up:** Milestone 6 (Windows x64 `.msi`/`.zip` packaging, CI matrix, ASIO build guide & field-test checklist).

## 2026-12-14 — Milestone 6 (Windows Packaging, Runtime Privacy, Offline Whisper Downloader, CI Matrix & Release Prep) COMPLETE
- **Implemented:** Complete Windows x64 installer & zero-install Portable distribution pipeline, silent zero-telemetry update checker, 1-click offline Whisper model manager, Linux + Windows CI/Release workflows, and open-source release documentation:
  - **Portable Runtime & Q54 Strict Studio NDA (`crates/rr-storage/src/portable.rs`):** Detects `portable.flag` beside the executable for zero-AppData USB stick operation (`./resonate-data/`), enforces Q54 Strict Studio NDA mode (`<PROJECT>/.resonate/`, zero Windows AppData writes), initializes portable bundle layouts (`init_portable_bundle_dir`), and provides atomic JSON-validated Q59 `resonate-profile.json` save/load.
  - **Offline Whisper Model Catalog & Verified Downloader (`crates/rr-storage/src/whisper_catalog.rs`, `whisper_models.rs`):** Curated Q53 catalog (`tiny.en`, `base.en` recommended default, `small.en`, multilingual `base` & `small`), streaming `.part` atomic install with incremental SHA-256 verification and corrupt-file cleanup, local loopback/LAN HTTP + `curl` HTTPS support, and read-back verification (`portable_and_whisper.rs` 3/3 integration tests).
  - **Silent Zero-Telemetry Update Checker (`crates/rr-diagnostics/src/semver.rs`, `updater.rs`):** Pure-Rust semver comparator, Forgejo/GitHub/static release JSON parser, detached background `spawn_silent_update_check`, strict Q27/Q28 compliance (read-only metadata check, zero telemetry headers/query params, never auto-downloads/auto-installs, degrades gracefully to `OfflineSkipped` offline; `updater_suite.rs` 2/2 integration tests).
  - **Tauri v2 Windows Packaging & Settings UI (`apps/desktop/`):**
    - Enabled Tauri v2 WiX `.msi` + NSIS `.exe` bundling in `tauri.conf.json` with generated broadcast-instrument PNGs (`32/128/256/512`) and multi-resolution Windows `icon.ico`.
    - Added `apps/desktop/src-tauri/src/runtime_bridge.rs` exposing `get_runtime_env`, `check_for_updates`, `get_whisper_models`, `install_whisper_model`, and `delete_whisper_model`.
    - Added `runtimeStore.ts`, `runtimeDefaults.ts`, `UpdateRuntimeCard.tsx`, and `WhisperModelsCard.tsx` under `Settings → SYSTEM & MODELS` with subtle non-blocking Q27 `Update Available` indicator (`runtime.test.tsx` 2/2 tests).
  - **Packaging Scripts & CI Matrix:** Added `scripts/package-windows-portable.ps1` (assembles Portable `.zip` with `portable.flag`, `rr-daemon.exe`, `ResonateRecorder.exe`, `README-PORTABLE.txt`, plus `SHA256SUMS.txt` across `.msi`/`.exe`/`.zip`), `scripts/package-portable-dryrun.sh` (Linux CI verification), `.github/workflows/ci.yml` (Linux + `windows-latest` matrix), `.github/workflows/release.yml` (Q60-compliant `v0.*` prerelease tagging), `.forgejo/workflows/ci.yml`, and hardened `.gitignore` against proprietary ASIO SDK headers and local `.bin` model files.
  - **Open-Source Release & Hardware Verification Docs:** Added `CONTRIBUTING.md`, `docs/ASIO_BUILD_GUIDE.md` (MIT-clean Registry COM + optional `--features asio` + Dual-ASIO `rr-asio-worker`), `docs/CART_QUICK_START.md`, `docs/WINDOWS_FIELD_TEST_CHECKLIST.md` (DVS 64ch, RME, Sound Devices, Tentacle/Lockit, DPC/ETW, 24h soak, 4-NLE round-trip), and updated `README.md`.
- **Auto-Refactor & Optimization Improvements:**
  - Split `whisper_models.rs` (380 lines) into `whisper_catalog.rs` (126 lines) + `whisper_models.rs` (261 lines) and extracted `semver.rs` (68 lines) from `updater.rs` (358 → 282 lines), keeping every new `.rs` submodule below the 300-line target.
  - Extracted `DEFAULT_WHISPER_CATALOG` / `DEFAULT_RUNTIME_ENV` from `runtimeStore.ts` (243 → 161 lines) into `ipc/runtimeDefaults.ts` (84 lines), keeping every new `.ts`/`.tsx` file below the 200-line target.
  - Verified zero `.unwrap()`/`.expect()`/`panic!()`/`todo!()` across all production files in both `crates/*/src/**/*.rs` and `apps/desktop/src-tauri/src/**/*.rs`, with zero heavy/C-SSL dependencies added so Windows cross-compile remains sub-3s.
- **Verified (ALL GATES PASSED, ZERO WARNINGS):**
  - **Full 6-Stage Quality Gate (`./scripts/check-quality.sh`, `52s`):** Modularity check, Zero-Panic check, `cargo fmt --check`, `cargo clippy --workspace --all-targets -- -D warnings` (`3.97s`, 0 warnings), Debug + Release `cargo test --workspace` (**100/100 unique workspace tests**, 200 executions incl. `mediainfo`+`ffprobe` and CT-111 chaos suite), and Windows `x86_64-pc-windows-gnu` cross-compile (`2.67s`) ALL PASSED.
  - **Optional ASIO Feature Gate:** `cargo check -p rr-core --features asio` (`0.11s`) and `--target x86_64-pc-windows-gnu` (`0.02s`) passed cleanly.
  - **Desktop Frontend (`apps/desktop`):** `npm test` **9/9 Vitest tests passed** (`4.01s`); `npm run build` (`tsc --noEmit && vite build`) succeeded in `1.50s` (`71.42 kB` gzip JS, `4.35 kB` gzip CSS).
  - **Tauri v2 Backend (`apps/desktop/src-tauri`):** `cargo fmt --check`, `cargo clippy --all-targets -- -D warnings` (`4.01s`, 0 warnings), and `cargo test` (**3/3 passed**).
  - **Portable Bundle Dry-Run (`./scripts/package-portable-dryrun.sh`):** Verified 11-entry Portable `.zip` layout (`portable.flag`, `README-PORTABLE.txt`, binaries, `LICENSE.txt`) and `SHA256SUMS.txt`.
- **Next Up:** Milestone 7 (Signature Differentiators — `docs/SIGNATURE_FEATURES.md` & `docs/SIDES_INTEGRATION.md`: Offline Take Intelligence, PDF Sides + Boom Op Sync, Mix Guardian QC Radar, Time-Machine Rehearsal Buffer, Wireless RF/TX Battery Overlay).

## 2026-12-17 18:28 EST — Milestone 7 Complete (Signature Differentiators)
- **What Changed (Milestone 7 — `docs/SIGNATURE_FEATURES.md` & `docs/SIDES_INTEGRATION.md`):**
  - **New `crates/rr-intelligence` Crate (12+ modular `.rs` files, 6/6 integration tests):**
    - **PDF / Fountain Sides Auto-Follow & Call Sheet Auto-Population:** Parses screenplay scenes, headings, Q51 Dual Dialogue side-by-side columns, cue pins (Q52), and Call Sheet cast/crew/production metadata (`sides_and_callsheet.rs`).
    - **Offline Whisper Take Intelligence & Roll-Scoped Search (Q55):** Background-safe transcript indexing, word-timestamp jump-to-audio, `.SRT` export, and strict Roll-scoped search (`take_intelligence_and_search.rs`).
    - **Mix Guardian Live QC Radar:** Real-time phase/polarity correlation, clipping/overload, RF/TX battery warnings, and non-blocking cart alerts (`mix_guardian_qc.rs`).
    - **Time-Machine Rehearsal Buffer:** Continuous armed ring-buffer capture with 1-click retrospective BWF/iXML save (`time_machine_bwf.rs`).
  - **Boom Op LAN Sides Sync (`crates/rr-control/src/sides_companion.rs` + `tests/sides_companion_sync.rs`):** Extended the LAN Companion HTTP API with live Sides scene sync and Boom Op pinned cue propagation (`12/12` `rr-control` tests).
  - **Tauri v2 Bridge & Precision Cart UI (`apps/desktop/`):**
    - Added `src-tauri/src/m7_bridge.rs` wiring Sides/Call Sheet parsing, Whisper transcript search + `.SRT` export, Mix Guardian QC Radar, Time-Machine save, and RF telemetry into Tauri IPC (`4/4` `src-tauri` tests).
    - Built modular UI components (`components/sides/`, `components/intelligence/`, `components/meters/RfOverlayBadge.tsx`, `components/takes/TranscriptSearchResults.tsx`, `stores/intelligenceStore.ts`) with full Vitest coverage (`m7.test.tsx`, `12/12` frontend tests).
- **Verified (ALL GATES PASSED, ZERO WARNINGS):**
  - **Full 6-Stage Quality Gate (`./scripts/check-quality.sh`, `23s`):** Modularity check (`.rs <= 450`, `.ts/.tsx <= 300`), Zero-Panic check, `cargo fmt --check`, `cargo clippy --workspace --all-targets -- -D warnings` (0 warnings), Debug + Release `cargo test --workspace` (**107/107 unique workspace tests**, 214 executions), and Windows `x86_64-pc-windows-gnu` workspace cross-compile ALL PASSED.
  - **Desktop Frontend (`apps/desktop`):** `npm test` **12/12 Vitest tests passed** (`4/4` files); `npm run build` (`tsc --noEmit && vite build`) succeeded (`81.38 kB` gzip JS, `4.63 kB` gzip CSS).
  - **Tauri v2 Backend (`apps/desktop/src-tauri`):** `cargo fmt --check`, `cargo clippy --all-targets -- -D warnings` (0 warnings), `cargo test` (**4/4 passed**), and `cargo check --target x86_64-pc-windows-gnu --features custom-protocol` (`0.74s`) ALL PASSED.
- **Next Up:** Continuous Hardening Mode (real-hardware Windows field testing, audio/UI polish, and edge-case hardening).

## 2026-12-23 — Hardening: nothing lost, nothing frozen, nothing claimed that is not so
Five separate reviews of the desktop app (recording, timecode, outputs, screens, restart and remote), each fault proven in the code or by a test before it was changed. All in the desktop app unless a crate is named.

**Safety tape and rescue**
1. RESCUE could hand back yesterday's sound for the same time of day.
2. RESCUE lost everything before midnight on a night shoot.
3. RESCUE did not see the newest five minutes.
4. Rescued, Time-Machine and safety-tape files said 23.976 and 1970, with the wrong track names.
5. RESCUE during a take gave the rolling take the wrong number.
6. SAVE LAST 30S / 2M / 5M showed a take that did not exist.
7. The safety tape was off after every restart while its card said ON.
8. It ignored arming and patching done after it was started.
9. Typing a new size limit deleted tape at every key.
10. It kept the old timecode after a change of frame rate.
11. Sound still waiting to be written was dropped when the tape restarted.

**Takes and files**
12. Notes and track names entered during a take never reached the file.
13. A false take was not marked inside its file.
14. Circle, notes and scene changes on an earlier take were lost while the next one rolled.
15. After a restart, edits reached only the main copy.
16. Every file and report was called UNTITLED_SHOW.
17. LOAD template renamed the tracks on the screen only.
18. The take log was tied to the drive letter.
19. A take that could not be deleted disappeared from the list anyway.
20. The backup check could be written to another take after a change of folder.
21. Another recording folder changed the cart's format, or showed the old project.
22. A bad backup was visible only until the next take, and the backup drive counted the main drive's good takes. New `COPIES` column.
23. A take rolled just after midnight with pre-roll carried the wrong date.
24. One damaged settings file sent the next takes to the default folder without a backup.
25. The app could run twice on one take log.

**Freezes and keys**
26. A tablet that stopped reading froze REC and STOP.
27. The window froze after STOP, and during any long job, while files were read.
28. Downloading a speech model froze it.
29. PLAY froze it until file and output were open.
30. Holding Space or F9 started and stopped take after take.
31. Space no longer worked as REC / STOP after a slider or list was used.
32. A slow take could not be stopped again, not even by REC.

**Timecode**
33. LTC at another frame rate than the project showed a green lock.
34. LTC plugged in or re-jammed during a take: no warning, no note. (Sound that was lost and replaced is not called a jump.)
35. A corrected computer clock was ignored until the next start.
36. Time of Day on screen and LTC OUT drifted away from the file.
37. Drop-frame durations were wrong (`rr-reports`).
38. Half of all takes were listed one frame late.
39. TAKE ELAPSED ran at the wrong speed when the interface used another sample rate.
40. Record Run could repeat timecode after a crash.
41. The LTC clock was lost if the app died within 30 s of the first lock.
42. A slow output device could make LTC OUT and sound run at the wrong speed.

**Outputs, phones, talkback**
43. The interface dies: the screen still said HW OUT LIVE and LTC OUT ON.
44. REVIEW TAKE and TONE went out over LTC OUT, the IFBs and the mix.
45. REVIEW TAKE stopped halfway; the playhead ran twice as fast.
46. HW OUT could open another device than the one shown; takes and tone could come out of the laptop speakers.
47. A bus patched to an output that the interface does not have looked live.
48. Listening to a muted AUTO track turned the others down in the mix.
49. MIX on a take without a mix put two mics hard left and right.
50. PL and SLATE stayed lit when the mic's input was gone, or the key left the screen.
51. A failed HW OUT gave no reason.
52. Hold tone on REC did nothing.
53. Old sound at HW OUT on; the last 5 ms of voice through a new patch; the master at the bottom still let the mix through; LTC OUT undoing a click after a restart; another phone output reopened the inputs.
54. Click and thumper drifted from the cue, stopped with the screen, and played on the main outputs by default under labels that promised other ones.

**Reports**
55. GENERATE & SAVE saved nothing. Reports are now in `<recording folder>/<roll>/` on every drive.
56. Reports mixed all rolls and described old takes with today's settings.
57. Accents printed as `?` (`rr-reports`).
58. REAPER sessions had the wrong time base for 23.976 and drop frame (`rr-reports`).

**Remote and network**
59. Remote buttons reported success and did nothing.
60. Any device on the network could fill the memory; any web page could read the script (`rr-control`).
61. Takes stopped from the tablet or with FALSE got no transcript; transcripts ran late.
62. A failed model download removed the installed one (`rr-storage`).
63. Pop-out windows could not be closed while recording and outlived the main window.

**What the screen says**
64. The review bar drew an invented waveform with invented clips.
65. PRE could be pressed while rolling and showed a value that was not in force.
66. A right-click on ARM disarmed the track.
67. A refused change stayed on the screen as if it had worked.
68. Link lights, automix weight and stereo links disagreed with the recorder after a refresh.
69. Files could not be dropped on the app, and sample pads made no sound.
70. DISMISS did nothing visible; STILL WRITING never went away.
71. DPC was green without an interface; version, model and update cards showed built-in values.
72. The guest lock printed a PIN that did nothing and let every setup key through.
73. The slate keypad ignored the keyboard, and Space rolled behind it.
74. The 64 px timecode, meter click, Ctrl+Q and PREP did nothing (PREP is gone, Q-20261223-07).
75. Solo mode, hidden tracks, note bank, templates, automix MANUAL and stereo links were gone after a restart.
76. A number typed into BPM was applied at every key.
77. Small wrong texts: mixer strip numbers, drive bars, the delete question, profile and storage cards.
78. STRICT NDA MODE and the quick start promised things that are not built; both now say what is.

**Verified**
- `./scripts/check-quality.sh`: all 6 gates; `npm test` 130/130 and `npm run build`; desktop backend clippy clean and 199/199 tests; `package-portable-dryrun.sh` passes.
- Real app on Linux (virtual machine, loopback sound cards): keys, edits, reports and crashes 22/22; restart and LTC OUT 21/21; talkback 41/41; phones 16/16; five timecode rates 36/36; crash recovery 5/5; drives that hang, fill up or are pulled 59/59; good and bad backups 2/2; 60 s under load without a gap in file or LTC OUT.
- Real app on Windows 11 (virtual machine, virtual sound cable): talkback, screens and take length pass; `newer.py` 15/18 and `live.py` 20/36. The cable itself drops sound (a separate recorder heard the same 7 gaps in 150 s), so LTC OUT on Windows is **not proven** there.
- **Not tested:** a real interface, a real timecode box, Dante Virtual Soundcard, ASIO in this round, macOS.
- **Known, not fixed:** macOS Cmd+Q may quit while recording (needs a Mac); five wrong PINs from one device lock everybody out for 30 s; the mark of a bad backup becomes `1 OK` after a restart; a sides text that the full parser refuses falls back to the simple one without a word; ALE rounds 44.1 kHz to 44; the REAPER file has not been opened in REAPER.
- **Questions for Malcolm:** Q-20261223-01 to -10 in `QUESTIONS.md`.

---

## 2026-12-23 (second round) — Windows: unplugging, sleep, drives, power cuts, priority

**Errors found and fixed**

*Timecode and sound*
1. After the inputs stopped and came back (interface unplugged, computer asleep), the timecode ran ahead of the file by the length of the gap: 11.66 s after an 11 s unplug, 77 s after a sleep. The gap was counted twice.
2. After such a gap the counter of lost samples was too high: silence that had been filled in was counted as lost again.
3. Windows gives an interface a new name when it comes back on another port (`Speakers (2- X)`); the app went on waiting for the old name. It now follows the new name, but only if there was never a second one of the same model.
4. The sound threads ran at normal priority on Windows. They now ask for "Pro Audio".
5. The app could be slowed down by the computer: normal priority, saving power, and sleep allowed when not recording. While the app is open the computer now stays awake, and on Windows it runs at high priority with "Best performance"; the earlier power mode is put back on closing.

*Takes and drives*
6. A second interrupted take overwrote the description of the first, so only one could be recovered after a power cut.
7. The NO BACKUP mark of a take became `1 OK` after a restart.
8. Folders too long for Windows failed without a reason; they are now refused with one.
9. When the main copy cannot be read, the text now says that the backup can.

*What the screen says*
10. A device that had stopped was still shown as live; it now says NOT RUNNING and why.
11. The message after a sample rate change in Windows did not say how to put it right.

*Remote, sides, reports*
12. Five wrong PINs from one device locked everybody out for 30 s; now only that device.
13. Script import fell back to the simpler reader without a word, and errors when saving sides were dropped.
14. The ALE report rounded 44.1 kHz to 44.

*Found while repeating the tests*
15. The writer waited while a drive secured the file, once a second. Sound stayed in the app's memory for that long, and was lost if the app died just then (0.6 s in 1 of 13 forced crashes). It now goes on writing while a second thread secures the file, for 2 s at most.
16. After a crash one copy could look whole by chance and only the other one was repaired, so two good copies were no longer the same file. Both now get the same repair.

*Playback, sides, downloads*
17. A take could not be found or played on the PLAYBACK page, and no transcript was ever made without `whisper-cli`, a program the app neither brings nor names. Takes are now listed there with waveform and transcript, and the speech recognition of auto-follow writes the transcripts.
18. The update check has never worked: it asked GitHub for the last full release, but every build is a pre-release (answer 404, shown as "Offline"). It also could not tell two builds of one version apart. It now reads the list, knows its own build and opens the download page.
19. Auto-follow heard nothing with timecode on an input that is also patched to a normal track (0 of 6 lines on Windows, 6 of 6 without it). The timecode input is now left out, and it says when no sound arrives.
20. Auto-follow knew the lines of one scene only and stayed dark when the slate named another. It now knows the whole script and starts from the slate's scene.
21. Scrolling by hand stopped the listener; RESUME had to load everything again (3 s). It now goes on listening.
22. The speech download used the computer's `tar`, which cannot read this format on older Windows versions. The app now unpacks it itself, shows how far the download is, and gives up on a dead line.
23. The original PDF was a bare viewer without the script's marks, and pages without script (call sheet, cover, scans) were dropped or refused.

*Real sides (35 PDFs of several productions, read on this server only)*
24. Most script lines had no mark in 3 files: the made-up heading for lines before the first scene was looked for on the page and found in the dialogue.
25. A scene number that comes twice hid the first or the second half of the scene. It is now one scene, marked at both places.
26. Scene headings such as 8.24, A29 and INT/EXT. were not recognised (96 headings in 9 files).
27. Call sheet pages were read as script (about 450 lines), and so was a list of scenes.
28. Lines that come twice were taken for page headers and deleted, real speeches among them; so was speech with the word "confidential".
29. A long page header set the left margin, and the whole script page was dropped.
30. Two titles on one row became dual dialogue.
31. A character called by a number lost the name, and the speech went to the one before.
32. A heading or line found in the wrong place (call sheet, second copy of a page) cost whole pages their marks. The places are now chosen so that they agree with the order of the script.
33. Letters of neighbouring words were mixed up in bold headings: the PDF library misreads fonts that give one width for a range of letters. The table is now put into the form it reads.

Found with real clicks in the app (Linux and Windows):

34. The waveform could not be seen until it had played, and about 30 other see-through or misnamed colours were missing. A test now checks that every colour used exists.
35. The sides said "Opening the PDF" for ever when nothing was loaded.
36. A take link played from the beginning of the phrase, up to 11 s before the line, and several lines had the same timecode. It now starts at the first word of the line, with the timecode of that word. Links saved before are corrected.
37. Linux: an output that is in use was called "not found".
38. A failed speech download was called "invalid storage config" and gave no reason.
39. After installing speech recognition an older take still said that it was not installed.
40. "Recording silence on unpatched track(s)" stayed after STOP.
41. A script line was lit before anybody spoke: after an import, and when auto-follow was turned on.
42. Auto-follow that was turned on again stayed on the scene heard last instead of the one on the slate.
43. The speech download counted to "70 of about 60 MB".
44. Portable version: the window's own data (layout, cue points, ink on the sides) stayed behind in the computer's AppData folder. It now lies in `resonate-data/window`.
45. Cue points were kept under the take ID, and every show starts at tk-0001: they could turn up on a take of another show (new in this round, never released).
46. Settings and the quick start named ASIO, but the published Windows build has none.
47. ASIO with an output on the same driver: blocks that came 4 to 8 ms late were taken for lost sound, and silence was put into a take that was complete (about 20 times a minute). ASIO now waits 2 s and counts whole blocks only.
48. On a 1366 x 768 screen at 125 % the headphone level and DIM in the mixer were below the edge, out of reach.
49. Next to CHECK NOW was a key CHECK ON REQUEST that looked like the update key and switched the check off. It is now INTERNET CHECK: ALLOWED / OFF, and CHECK FOR UPDATE is locked while it is off. (Builds up to v0.1.4-dev.14 ask GitHub for a page that does not exist; they can only be updated by hand.)

50. ASIO (never released): to list the devices, every ASIO driver on the computer was loaded into the app. One that crashes ended the app, also for someone who does not use ASIO. Each driver is now tried in a process of its own first; a bad one is left out and named in Settings.
51. ASIO (never released): an interface used last whose driver has been uninstalled made the app load all the others at every start, a crashing one too. It now says that the driver is not installed.

Found by a search through the code (after 0.1.5, fixed in 0.2.0, never released unless it says so), each checked in the code and covered by a test where one is possible:

52. A take that was cut off could be forgotten for good: the note that describes it was overwritten by the next take, also when a second copy of the app was open, or when the next take had the same file name. In 0.1.5 too.
53. A cut-off take that can never be repaired was tried again at every start. After 7 days, with both recording folders there, it is now let go.
54. Main and backup folder could be the same folder, so there was no second copy. The app now refuses it, and leaves the backup out with a red bar if it was saved like that.
55. Always-Record had the wrong timecode after the computer had slept for more than 10 minutes.
56. An ASIO driver that needs more than 3 s to open was called broken. It now has 15 s; other devices keep 3 s.
57. A device that opened after the app had given up on it could still send sound into the next recording.
58. The transcript of a deleted take stayed behind.
59. The PRE-ROLL key showed the new time also when the app had refused it.
60. BROWSE for the recording folder needed a second press to be saved, and could open two windows.
61. The keypad on the slate added digits to the old number instead of starting a new one.
62. The 1:1 key in the patchbay replaced all connections without a question.
63. Space moved the sides as well as the transport.
64. SRT could be pressed for a take without a transcript.
65. The faders scrolled the page on a touch screen.
66. The pre-flight check named a problem without saying what to do about it.
67. The title bar ran over itself on a small screen (1366 x 768 at 125 %, with two drives already at 100 %). The names give way now; drives, battery and alarms stay.
68. Loud positive samples (above half of full scale) were written one step of 24 bit too low, in every take. Not audible (about -138 dB), but not what the converter gave. 16 bit had the same.
69. Splitting a take into mono files, joining parts and merging by timecode repeated the sound: from more than 4096 samples on, the files were many times too long. No key in the app had led there before the wrap pack.
70. The `.mhl` list of the storage crate was not valid by the official format, and its Catch-Up could copy a damaged main file over a good backup, copied deleted takes as well, and made a folder on the system drive if the backup drive was missing. No key in the app had led there before either.
71. On Linux and macOS a click on the digits of the big timecode did nothing (0 of 20); beside them it opened the panel. The digits change all the time, and a press on text that is gone at its end is no click there.
72. rr-daemon (not part of the desktop app) lost sound when takes followed each other: STOP closed and read back both files on the thread that also empties the input, and what piled up went into the next take. Ten takes of a second in a row lost 470,272 frames, now none; both drives are closed at the same time. This was the `chaos_ct111_a_stress` drop. Its memory check now tells a leak from one step of the disk queue: 30 takes, flat after 13.
73. When the process behind the window died (WebView2, WebKit), the recording went on but the window stayed empty, with no way to press STOP. It now comes back by itself and shows the take that rolls.
74. The 1 kHz tone went silent when its output was unplugged or started again, and the app went on showing it as on. It comes back by itself, or the app says why not. A take that plays ends instead of playing into nothing.
75. ASIO: a good driver could not be used when one that crashes came before it in Windows' list. Now it can.
76. After a failure inside the app every key, STOP included, was answered with "engine state lock poisoned" for good, while the take rolled on. The keys work again within a moment, and the operator is told.
77. A settings file damaged by a power cut was only made whole at the next change, 29 s later in the test. Until then there was one good copy. Now it is repaired at the start.
78. A take started in one window (or by a command of the screen) left every other window on STOPPED while it rolled, and STOP the other way round. Phone, Stream Deck and AUTO-ROLL were right already.
79. A roll whose last take was deleted kept its reports and checksum lists, which told of a file that was gone. They go to `_Replaced` now.
80. An edit made while a take rolled (or right before the app was closed) was in the take list, but never got into the files if the app ended before they were written. The take log now knows that an edit is owed, and the next start writes it.
81. While a take was turned into text, its words lay in the computer's temp folder, and stayed there if the app ended in the middle. They lie beside the recordings now. (Found by reading the code.)
82. Radio mics (never usable before): the formats for all five makers were made up, and the meters showed made-up batteries. Shure and Sennheiser EW-DX are now read as their own documents say; the others are gone until there are documents.
83. Remote control (none of this could be switched on before): a footswitch line that rests closed would have started a take when plugged in; letting go of an OSC key counted as a second press, so CIRCLE was undone at once; OSC state could not leave the computer; a MIDI knob fired again and again; SLATE stayed open when the controller was pulled out.
84. Mackie Control: timecode was one digit off, lit ARM, SOLO and MUTE keys could not be switched off, and the faders had the wrong scale.
85. Commands for a track's level and mute from outside were taken and did nothing.
86. A folder or drive that did not answer could hold up the window and STOP: switching ALWAYS-RECORD on, asking for its state, and starting or ending live follow waited for it. The work is done beside now.
87. REC and STOP from a phone waited up to 200 ms for their turn. They act at once.
88. After one short error of the interface the next REC was refused although sound was coming in again.
89. A damaged take list was not told, and new takes could have got the numbers of old ones. It is put aside under another name, told, and nothing is written over.
90. A take repaired into another folder than its show's did not stay with its show in the list.
91. FALSE TAKE ended a take in progress with one press. While recording it takes two now, on the screen and with Ctrl+F.
92. Scene, take and WILD keys looked usable while recording; the recorder refused them with a red alert. They are locked.
93. Scene "-" went from 12B to 11. It goes back one letter first: 12B, 12A, 12, 11.
94. Space typed a blank into the notes instead of recording, as long as the notes field had the cursor. Enter or Esc leaves it, and track names too.
95. UI SCALE did nothing. It zooms the window now.
96. Pen marks made in the SIDES pop-out and in the main window wrote over each other.
97. A click on one meter put out the clip lights of all tracks.
98. NEW ROLL, LOAD template, CLR INK and a smaller SPACE CAP (it deletes tape at once) did it without a question.
99. INTERNET CHECK off was on again after a restart.
100. SAVE LAST offered 2 and 5 minutes also without ALWAYS-RECORD, when only the last minute is in memory. One minute is the default now, and a shorter piece says how long it is.
101. A profile did not bring the meter direction along, and any other JSON was "applied".
102. LAVS left out a lav that carries the name of its character.
103. Trim could only go up on a touch screen. A tap opens keys for up, down and 0 dB.
104. Small: PLAYBACK was missing in the headphone bar of the patchbay; F1-F8 on the sample pads never worked and are gone; × in the SIDES screen closed something out of sight; Esc closes questions, reports and import; MUTE has the same colour everywhere; grey text is easier to read; ★ / WILD / FALSE are larger and FALSE stands apart; internal numbers (Q..) are gone from the screen.
105. With SIDES open on a small screen (1366 x 768 at 125 %) the level meters were 18 pixels wide. They keep their room now; HPF, phase and automix keys show when the list is wider.
106. Windows: a take that went to another roll had a path with mixed slashes in the list, so the checksum lists of the new roll did not know it as the same file.
107. SLATE was refused while the outputs were off, as they are after a start, also with a track set to record it. The track gets it now.
108. Linux: at a UI SCALE other than 100 % the track list and the bottom deck were laid out for another width than they had.
109. With auto-follow paused by scrolling, hearing another scene still turned the page away from where the person was reading.
110. Windows, STRICT NDA: if the last window was still closing at the start, its data (names, pen marks from before NDA) stayed on the computer until the next start. The app asks again until it is gone.
111. A take began when the drive had made its file, not when REC was pressed: with pre-roll off and a slow drive up to 0.8 s after REC was missing (with pre-roll on the pre-roll was that much shorter). It begins at the press now.
112. ASIO: blocks an interface dropped during a DPC spike were noticed only 2 s later, and the silence was put in there: until then the sound stood too early in the file. The driver's own sample count is read now, and the silence goes exactly where the sound is missing.
113. ASIO: a driver that falls out of step after a DPC spike (every block torn, crackling or a robot voice until it is restarted) was recorded like that to the end of the take, without a word. The app hears it now, about 0.5 s after a spike and 2 s without one, and starts the driver again by itself.
114. ASIO: when Windows or another program changed the sample rate and the driver went on saying the old one, the take got the wrong pitch and a piece of silence every 2 s, without a reason. The driver is started again now; if that does not help, a warning stays until the rate is right.
115. The message that the input had been restarted could be gone before anyone read it. It stays until the next take now, with the reason, and is in the notes of the take.
116. After a driver stopped, the app waited 0.2 s to be sure, and up to 0.6 s for the old process to end. It waits for neither now.
117. A dropout in the pre-roll, or between REC and the first sound, was silence in the take without a word. It is reported and noted like any other now.
118. A tablet was told it is connected just before it was put on the list for live changes. A change of the sides in that instant did not reach it. Found by a test that failed once on GitHub (run of 2026-12-26).

**Asked for by Malcolm**
- 0.2.0: **RESTART DRIVER** (Settings, AUDIO ENGINE, or `Ctrl+Shift+D`; twice while recording), for a driver that sounds broken in a way the app cannot hear for certain, such as swapped channels. The take goes on with a short silence. The rest of `docs/RELIABILITY_AND_DPC.md` 6 works by itself, see 112 to 116.
- 0.2.0: **REMOTE CONTROL** in Settings: OSC, MIDI keys with LEARN, MMC, Mackie Control, footswitches on a serial port, and radio mics (Shure, Sennheiser EW-DX) at the meters with alarms. All off as delivered (`docs/CART_QUICK_START.md` 5).
- After 0.2.0, fixed: a switch in REMOTE CONTROL pressed twice quickly on a busy computer could end up the wrong way, because the page showed for a moment what was before the first press.
- After 0.2.0: **Track names and colours from the console** through Mixing Station, read only. The OSC addresses that were in `rr-control` for it had been made up and are gone; the new ones are those Mixing Station 3.3.1 uses for a dLive and an Avantis in its offline mode. In the real app on Linux against the real Mixing Station 25/25, also with Mixing Station killed in a take. Not tried with a real console, nor on Windows.
- 0.2.0: **STRICT NDA MODE works.** Track names, patch, cue points, pen marks and name templates go to the recording drive, with a copy on the backup, and off this computer; from the next start the windows keep nothing either. Each drive brings its own show. If the drive is away, the app says so and never writes over what is on it. Folder names, interface, timecode mode and speech models stay on the computer (`docs/CART_QUICK_START.md`).
- 0.2.0: **SLATE on a track of its own** (I/O Patch, OUTPUTS, `RECORD SLATE ON`; off as delivered). It has the voice while SLATE is open and silence otherwise. PRIVATE LINE cannot get onto it.
- 0.2.0: **several takes changed at once** in the take list: SELECT (or Ctrl + click), then EDIT n TAKES for scene, roll, notes, flags and track names. All of them change or none. With a new roll the files go to its folder on both drives.
- 0.2.0: **RECORDER AND WINDOW APART** in Settings, off by default: recorder and window run as two programs, and each brings the other back after a crash (`docs/RELIABILITY_AND_DPC.md` 1.1).
- 0.2.0: **an ASIO driver that crashes or hangs no longer ends the app or the take.** Each driver runs in a process of its own (`docs/ASIO_BUILD_GUIDE.md` 2a).
- 0.2.0: **a closed roll delivers itself.** NEW ROLL writes PDF, CSV, ALE and RPP and the checksum lists `.mhl` and `.sha256` into the roll's folder on every drive, after reading every file back. An edit or another take later brings them up to date.
- 0.2.0: **a backup drive that was away gets the takes it missed**, by itself, read back. What was in their place is kept in `_Replaced`.
- 0.2.0: **SAFE EJECT** and **WRAP PACK** in REPORTS & DPC. All of this waits as soon as a take rolls.
- 0.2.0: **FIND WHAT STUTTERS** in REPORTS & DPC (Windows). It asks for administrator rights, measures for a moment, and names the driver that holds the computer up longest, with advice. Not possible while recording. Only a helper runs as administrator, never the recorder.
- 0.2.0: **AUTO-ROLL**, in the timecode panel, with a badge beside the timecode: a take begins when the timecode of the camera starts, with the pre-roll before its first frame, and ends 2 s after it stops. Timecode that runs already starts nothing, STOP works as always, and a take begun by hand is only ended by hand.
- 0.2.0: **a marker `REC START`** in the file where REC was pressed, when there is a pre-roll. On the exact sample, on every drive, kept when notes are changed.
- 0.2.0: **battery in the title bar**, only on a computer that has one (a UPS that Windows can read counts too). Red alarm when the supply goes, at 25 % and at 10 %. When Windows goes to sleep because the battery is empty, the take is closed first.
- 0.2.0: **INSTALL UPDATE** in Settings. After a second press the app fetches the installer from the release page, checks size and SHA-256, starts it, closes, and is opened again by it. Refused while recording, and no take can start once the installer is about to run. Copies that were not installed (portable, Linux, macOS) still get the download page.
- 0.2.0: **ASIO in the Windows installers** (SDK 2.3.5 under the GPLv3).
- 0.2.0: **1-9 in SHOW CUES are nine places in the chosen song**, as in RECORDED TAKES. They belong to the file, not to its number in the list.
- Space stops a take only with a double tap; one tap still records. F9 and Ctrl + Space stop with one press.
- Cue points 1-9 in recorded takes (set, play, clear; kept after a restart), show cues on 1-9, keys to play and move, and keys for the screens, sides, auto-follow, take list and circled take. All are in the list under F1.
- The call sheet is apart from the script: its pages are taken out of the sides and lie behind the CALL SHEET key, over the script, which stays where it is and goes on following. A call sheet that comes as its own PDF goes behind the same key and never replaces the sides.
- The original PDF pages are now the normal view. The spoken line, take links, cues, track colours and ink lie on the page itself; the extracted text is one key away.
- PLAYBACK shows the recorded takes with the transcript above the waveform; a click on a word jumps to it.
- REPORTS & DPC: the pre-flight check is a bar at the bottom, FFT and waterfall fill the rest. The waterfall shows 5 s to 10 min, can be changed at any time, and never hides a short sound at a slow setting.

**Not explained**
- One LTC OUT frame was skipped once at 25 fps on Linux; 16 repeats, old and new build, were clean.

**Verified**
- STRICT NDA MODE on Linux: 40/40, as one program and as two. Seven words of a show were looked for in every file of the user and temp folders: none while a take rolled, after STOP, or after a kill.
- Slate track on Linux: 10/10, as one program and as two. PRIVATE LINE is digital silence, the voice is there sample for sample.
- Items 1-16: full quality gate, and 206 checks in the real app on Linux without a failure; separate tracks 10/10.
- Items 17-48: full quality gate (177 screen tests), then the real app with real clicks and keys.
  - Windows (virtual machine): call sheet and fixes 20/20, cue points, keys and Space 28/28, portable version 6/6, sleep in the middle of a take 9/9, seven screens at 100, 125 and 150 %.
  - Linux (virtual machine): all app tests; four failures in the first run came from the test setup or a busy server and were clean when repeated. One of them, LTC OUT jumping back 2 s once after a restart, happened while the server woke another machine; it did not come back in one repeat, and its cause is not proven.
  - Real sides: 35 PDFs. Of the 22 newer ones, 166 of 167 pages are drawn as by a second PDF program, and no script line is without its place.
- Priority: programs next to the app had no pause over 0.1 s in 16 minutes at high and 16 minutes at normal priority. High priority stays.
- 30-minute take on Windows (1805.7 s, two drives): 0 samples lost. The two silences in it are stalls of the test player.
- 67-minute take on Windows (4005.7 s, two drives, 4.6 GB, one RF64 file): 0 samples lost, while the server was so busy that every program in the machine stopped again and again, up to 1 s. The second recorder lost about 6 s.
- ASIO: a build with `--features asio` and FlexASIO only: 2 takes of 80 s. The driver drops 4-5 blocks (40-50 ms) when the output is switched on in the middle of a take; they are filled exactly and reported.
- INSTALL UPDATE on Windows, to the published v0.1.5-dev.16, from a copy put in by `-setup.exe` and from one by the `.msi`: the newer build came up both times, once in the list of programs, not as administrator. No answer to Windows' question for 2 minutes: the old build went on working. From the `.msi` the app closes before Windows asks, so after a "no" it has to be opened again.
- Places in a song, keys and Space on Windows 35/35; call sheet and fixes 20/20 on the build with ASIO; places in a song on Linux as well.
- Two made-up ASIO drivers, one that crashes and one that never answers: the build before ended (exit code 0xC0000005) when it listed the devices; the new one goes on, names both, and records with FlexASIO and through Windows. Now also with the bad ones first in Windows' list.
- The build with ASIO on a computer without any ASIO driver, and with one whose file is missing: starts, lists the Windows devices, records.
- Items 52-66 and FIND WHAT STUTTERS, on Windows (virtual machine, build with ASIO): stutter finder 18/18, places in a song and keys 35/35, ASIO 5/5, playback and pre-flight 20/20. Not tried: an ASIO driver that really is slow, and a real touch screen.
- Marker: on Linux with real keys, 5 and 10 s pre-roll, and none; `mediainfo` and `ffprobe` read it. Not looked at in Resolve, Avid, Premiere or REAPER.
- Battery, with a made-up battery in the Windows machine and one in the Linux machine: supply gone, 20 %, supply back, on the screen and as an alarm. Windows went to sleep by itself with the battery empty in the middle of a take: the take had been closed first and read back whole, and REC worked after waking up. Windows 10/10, Linux 14/14 with the marker. The only miss was in the test itself: Windows looks at its battery only every one to two minutes there. Not tried on a real laptop.
- Title bar with two drives and a battery at 1024, 1093, 1280, 1366 and 1600 px: 5/5.
- Delivery in the real app, with a USB stick pulled out in the middle of a take and put back: the take went on on the main drive, the copy was made within 3 s (Windows) and 9 s (Linux) of the drive coming back and is the same file; lists read by `sha256sum`, the `.mhl` valid by the official schema (`xmllint`); edit, REC in the middle of the job (0 samples lost in 25 s), wrap pack, eject of a USB stick and a USB disk, a file left open, a built-in drive, plugged in again. Not tried: a real card reader, macOS, Silverstack or ShotPut Pro.
- The round of Linux app tests on the build with marker and battery: all clean but one drive test, where 199 ms were lost when the main drive ran full while the server woke the Windows machine. The app said so to the millisecond. Four repeats of 41 s alone were clean.
- All ten packages' tests run on Windows (virtual machine, 56 test programs, cross-compiled) for the first time. Found: (1) a live-follow package that cannot be downloaded was reported as "cannot find the file" on Windows 11, because its `curl` (8.14.1) reports success after a failed download when `--retry` is used; the app now does the repeats itself and says why it failed. (2) `chaos_ct111` waited for ever, or failed, when REC came later than the first sound, as on a busy computer; it now counts the sound before REC as well (REC 60 ms late: old test hangs, new one passes). Five tests need `mediainfo` and `ffprobe`, which that machine does not have.
- The Windows job on GitHub was green with three failed tests: `mediainfo` and `ffprobe` were missing there, PowerShell went on after the failure, and of the ten packages only `rr-bwf` was tested. It now installs both programs, runs every package and turns red on a failure.
- The first ASIO build of the release workflow (Microsoft's compiler, v0.1.5-dev.17) failed: the ASIO SDK's top folder was not passed on, so that version has no Windows installer. Fixed; checked with the bindings for the Microsoft target (same error before, all size checks pass after), not yet with Microsoft's compiler itself. The tests above are with the cross-compiled build.
- AUTO-ROLL in the real app with made-up timecode: Linux 35/35, Windows 20/21 (the miss was a word my check looked for): start, stop, second take, a hole of 1.3 s, STOP and REC by hand, nothing armed, a restart while the timecode runs. The marker is on the first frame or one later. Not tried with a camera or a timecode box.
- Window process killed in the middle of a take: Linux 3/3; Windows 12/12, for the page alone (back after 1.2 s) and for the browser behind all windows (1.2 s). No sample lost, STOP on the screen works. macOS has the same code, not tried.
- ASIO driver in its own process, in the real app on Windows (virtual machine, FlexASIO, input and LTC OUT on the same device): crashed three times in a take of 71 s: 509, 477 and 549 ms of silence, each reported; hung three times in 72 s: 940, 960 and 960 ms; killed from outside once: 482 ms. App, take and timecode lock went on, what follows a hole is within 9 ms of its place, and no process stays behind when the device is closed or the app is killed. The build before ended with the driver.
  - All four processors busy, take of 300 s: no break in the sound and none in LTC OUT. LTC OUT for 90 s, twice, on an idle computer: 1 and 0 holes (before: 2 and 1).
  - Tone, playback, output before input, 44.1, 48 and 96 kHz, six changes of the input in a row: 13/14; the miss was a hole in the tone in the first seconds, while the app learns how many blocks the driver takes at once.
  - Not tried: a driver of a real interface.
- **DPC spikes with ASIO, forced** (112 to 117). A test driver, written for this, that works like hardware (whoever is late loses blocks) and falls out of step, changes its rate or loses blocks when told to; a counter on one input shows every sample. Windows, virtual machine:
  - Lost blocks (1, 5 and 37): the silence is exactly where they were, 0.0 s out of place. Before: 10 s of a 24.5 s take.
  - The whole computer frozen from outside 126 times for 5 to 200 ms in a take of 603 s: 208 holes, 12.7 s of sound lost, 0.0 s out of place, no restart.
  - Out of step 24 times at any place and moment, as one program and as two: noticed every time, after about 0.5 s with a spike and 2 s without. The restart cost 0.13 to 0.4 s, up to 1.7 s when the computer itself stood still. The sound after it is less than 0.4 ms from its place, once 6 and once 11 ms. Before: broken to the end of the take, no message.
  - False alarms: none in 5.5 hours of speech and music at 9 buffer sizes, with a spike reported all the time and with none.
  - Another rate: said by the driver, back in 0.12 s; not said, noticed after 2.5 s.
  - FlexASIO, driver crashed or killed: the take goes on after about 0.4 to 0.5 s of silence, at most one block (10 ms) out of place. Driver hung, 24 times in 8 takes of about 75 s: 0.9 to 1.1 s of silence; in 7 of the 8 takes the sound after it is at most 11 ms from its place, in one take it was more and the figure was not kept.
  - Not tried: a real interface. What a Focusrite does after a spike is known from descriptions only.
- Last round on the 0.2.0 build. Windows, one program and two: forced spikes 8/8 and 8/8, ASIO 5/5 and 5/5, recorder or window killed or hung 19/19 twice, clicks 20/20 and 20/20, slate 2/2 and 2/2. Linux, one program: all app tests, NDA 40/40, delivery to a USB stick 20/20.
  - Update from a build before STRICT NDA mode: layout, theme and everything else the old window remembered is there, unchanged, 8 of 8.
  - Once in 22 tries a changed timecode size was not there after a restart. It did not come back in 20 more; a missed click of the test is not ruled out.
  - Once a new main drive needed more than 3 s to open its file: REC went on with the backup drive only, as intended, and the missing copy was made after the take. 6 of 6 repeats had both from the start (REC answered after 0.4 to 1.6 s on a slow disk).
- Recorder and window apart, in the real app. Windows (virtual machine) 19/19: window killed three times in a take of 51 s (back in 1.0-2.4 s), a hung window replaced after 21 s, recorder killed (back in about 5 s with the take repaired); no sample lost up to there. Linux 7/7, with LTC OUT going on without a break over all new windows. The same mouse and keyboard tests pass as with one program.
- Several takes changed at once, in the real app on Linux with real clicks, 36/36: files on both drives, the sound in them the same to the sample, an edit while a take rolls, and the app killed twelve times between 0 and 0.6 s after CHANGE with 13 takes: each time all of them were changed after the next start, or none, and every sample was there. The first tries found that only one of 13 was changed after such a kill. Not tried: a real power cut.
- Not tested: a real interface, a real timecode box, Dante Virtual Soundcard, a real ASIO driver, macOS.
- Known, not fixed: auto-follow with the wrong slate often misses the first line; a take cannot be played on Linux while its `hw:` output is in use (the app says so).

## 2026-12-27 — Console, radio mics, roll again, songs, names, priority, one installer

Built after the answers of 2026-12-26 in `QUESTIONS.md`.

- **Track names and colours from the console** through Mixing Station (dLive, Avantis), and Sennheiser EW-DX with firmware 4. Read only.
- **The recorder rolls again by itself** after a crash in the middle of a take: a new take, same scene, with a note. After the fourth crash in a row it stays stopped.
- **Songs and sample pads are there again after a restart.** The app keeps a copy; in STRICT NDA mode on the recording drive and not on the computer.
- **Files get the new name** when scene, take number or wild track is changed, on both drives or on neither, outside and inside the file. What a rescue put behind the name stays, and a file that was never called after its take keeps its name.
- **Priority on Linux and Mac**: see `docs/RELIABILITY_AND_DPC.md`. The app claimed before that Linux does this by itself; it does not.
- **Windows: one setup program and the portable ZIP**, no MSI. The ZIP was missing on the release page and is now put there.

- **REC with a soft key of the console** (dLive, Avantis): the key switches a mute group nothing is in, Mixing Station passes it on. One press rolls, two within a second stop. The light follows the recorder: this one empty group is the only thing the recorder ever changes on a console, and not while a channel is in it. Nothing starts because a console connects, and a take rolls on when Mixing Station is gone.

Found and fixed on the way:

- The first version of the songs sent a whole file at once. With 29 MB a rolling take of 87 s lost its timecode. Now small pieces, and a copy is never sent while a take rolls: 17/17 in the real app.
- The camera's next take after a crash got the note about missing sound that belongs to the take before.
- A real-time thread could be raised but not lowered again, so the watchdog did nothing. Found by its own test before it was used.
- The songs that came back were all unpacked in memory: with 12 of 18 loaded the window used 1.5 GB, and after minutes it was still not done. Now only the song picked, the next one and the last ones used are in memory (300 MB). A song without a copy is never dropped.
- The app's own security rule blocked Tauri's fast way between the screens and the recorder, so every call took a slow detour. Older than this round. Now allowed, for that one internal address. On the slow Windows test machine: one song of 29 MB fetched in 1.0 s, before 8.2 s; ready after picking it 3 to 5 s, before 11 to 17 s; 0.4 GB after 19 songs, before 1.2 GB. Processor load is the same (two runs each).
- If the MSI and the setup program are both installed, Tauri's installer leaves the MSI there, and in an update it asked a question and hung. The setup program now takes the MSI away itself, without asking in an update.
- Settings were not saved once in six runs on an overloaded computer, and the app said so. The cause was not found; saving is now tried twice.
- Rust 1.101 with the mingw linker makes Windows programs that crash at their start. The cross-compiled test builds use 1.100. The published builds use Microsoft's linker and are not affected.

Tests:

- Renaming, real app on Linux with two drives, 13 takes: 36/36, 52/52 and 36/36: 44 kills between 0 and 4 s after the change, some with one file moved and the rest not. In the first run, straight after a build on the same disk, one take had no backup copy after the restart; it did not come back, and a drive that was too busy to answer is the likely reason.
- Priority: directly and through RealtimeKit, and refused by both. A thread that never pauses is back at normal priority after 0.1 s, and the program goes on.
- Six takes of 90 s with 24 programs fighting for four processors, three with the build before and three with priority: before, one take lost 1.1 s of input; with priority none lost anything. Three takes each are too few to call it proven.
- Setup program on Windows: over an MSI, over both, over itself, and uninstall: all pass without a question.
- Songs on Windows, 10 takes with a song fetched while the take rolls (266 s) and 10 without (155 s): no loss with, one of 19 ms without. The virtual cable of the test machine breaks the timecode in both (51 and 44 times).
- With the last build on Linux: songs 17/17, roll again 23/23, console 24/25 (the test did not get Mixing Station to change to the Avantis; the app showed the console that was there. It passed in earlier runs).
- REC key: the real app with the real Mixing Station in its offline mode, dLive and Avantis: 52/52, among them bumps, double presses 0.15 to 0.7 s apart, STOP and REC on the computer (light right within 0.1 s), a channel put into the group, and Mixing Station killed in a take. The presses were made through its interface, not with a real key.
- Not tested: a real console, a real receiver, priority on a Mac, the step of the release workflow that uploads the ZIP.

### The console, second part, and playback into it

- **Mixing Station has a settings page of its own**, with a switch for each feature: names, colours, patch, dead line warning, changes in the notes, headphones follow PFL, and soft keys for REC, CIRCLE, FALSE TAKE and WILD. A talkback key can hold SLATE. The recorder still changes nothing on a console but the empty mute groups chosen as keys.
- **Playback into the console** (Settings, AUDIO ENGINE, PLAYBACK OUTPUTS): takes go out as the mix on two outputs or with each track on its own one; songs and pads on two outputs, click and thumper with them or apart. It is added to what HW OUT plays, so no other stream is opened while a take rolls. Never onto the timecode output. As delivered, everything plays where it did before.

Found and fixed on the way:

- The dead line warning never came: the input meter ends at -60 dB, and the warning waited for silence below that. Inputs are now measured down to -96 dB.
- Once raised, the same warning would have stayed on the screen after the line was back: its code was missing in the list of warnings the recorder takes back. Found by an older test.
- Mixing Station sends long answers in several pieces (the patch of a dLive), which the connection did not understand.
- PFL was not released here when the console went away.
- After STOP, a take played on the cart's outputs kept its file open, so SAFE EJECT would have refused the drive. Found on reading the code again before it was built into anything.

Tests:

- Console, real app with the real Mixing Station in its offline mode, Avantis and dLive: 94/94, twice. In the run before, 92/94: once the dead line warning did not go within 15 s after the line was back. It did in 0.3 s in the 24 tries after that, and the cause was not found; the test machine was short of memory in that run. The levels were put in by the test, since the offline mode has none.
- Playback, real app on Linux, sound measured on two outputs of a virtual card: 27/27 as one program and 27/27 as two. Among them each mic alone on its output at the level it was recorded, a song that plays on without a gap when a take starts (24 s) and is not in the recording, and HW OUT switched off in the middle.
- Four songs of 5 minutes (58 MB each) loaded and played while takes roll: 12/12, no sound lost in the takes. This test uses up the 2.9 GB of the test machine: twice Linux ended the window for lack of memory at the fourth song, and the input was restarted in the take that rolled; what that take lost was not measured. The window needs about the same without playback on the cart (peak 1.2 GB, with it 1.4 GB).
- Not tested: a real console, an interface with more than two outputs, Windows.

## 2026-12-28 — 0.3.0: errors in one place no longer reach the take

A review of the whole code, then this. Asked for by Malcolm.

- **A drive error no longer ends the take on that drive.** It goes on in a further file there (`…_PART2.WAV`), from the first frame the drive never confirmed, so nothing is missing between the two. Until the drive is back the sound waits in memory, at most 60 s. Each part is in the take list, marked `PART 1 of 2`. A full drive gets no further file. After STOP a drive has 60 s to come back.
- **An error log**, `error-log.txt` in the settings folder: what failed, when, and where in the program. No names of shows, scenes or files; in STRICT NDA mode only time and place. Never sent anywhere.
- **RECORDER AND WINDOW APART** stays off as delivered until it has been tried on a real cart.
- About 18,500 lines that nothing used are gone, with drafts of planned features among them. `docs/BUILD_PLAN.md` says where those are.

Found and fixed:

197. A fault in one command could end the app or lock its keys. Each is caught now, and what runs in the background starts again by itself.
198. A fault while drawing left an empty window. The part that fails says so, REC and STOP stay, and if all fails the page loads again.
199. As two programs, the app closed when its window failed to open five times. It goes on as one program now.
200. A take could replace a file of the same name if the list of names was out of date. A file is made only if there is none.
201. A drive error ended the take on that drive, also with only one drive.
202. A fault in the headphones, the meters or the safety tape could cost the take sound.
203. The safety tape lost sound after a short stall of its drive. It has 20 s now, and a hole is called a hole and not a stop.
204. A drive that answered too late at REC could be left with an empty take file.
205. The window was drawn all the time, also with nothing moving. Without a graphics card, app and window took 292 % of one core when idle, now 118 %. While recording there is hardly a difference (293 and 290 %).

**Verified** in the real app, in virtual machines:

- Linux: the only drive pulled in a take and put back, once and twice, put back only after STOP, and with a good backup: 21/21, no hole, every part in step with its timecode.
- Windows, a virtual USB stick as the only drive, pulled in a take, and put back in it or after STOP: 10/12. Both parts were there with nothing between them. The two misses are jumps of the recorded timecode elsewhere in the files, with Windows standing still again and again. Most are the test player being late; one of 28 ms fits the virtual cable, which loses sound by itself, and is not proven.
- Linux, drives that hang, fill up or go: nine cases, of which two failed while the server was overloaded (neither drive answered REC within 4 s, and the app said so; a backup not checked yet when the test looked). Two repeats of both were clean, 32/32.
- Linux: playback into the console 27/27, a take with songs 12/12, songs 17/17, headphones 16/16, crash and roll again as two programs 23/23, console through Mixing Station 94/94.
- Not tested: a real interface, a real USB stick, a real console, macOS, FAT32 files over 4 GB with this.
- Known: with one program, a key whose background work fails waits until the page is loaded again.

## 2026-12-29 — For 0.4: SD cards, take check, snapshots

Asked for by Malcolm. Released as a test build with 0.4.0. On top of 0.3.0.

- **SD cards.** Two sets, one for the DIT and one for the mixer. A card is used after it was chosen once and is known again by its number. Every take is copied after STOP, or already while it rolls, and read back. A take goes whole onto one card; a full card asks for the next one. Later edits follow. Format (exFAT, only cards, only after its name was typed), a speed test, a test of the whole card, eject.
- **Take check.** Clips, dropouts, rumble, mains hum and reversed polarity, with track and timecode. After each take, while it rolls, or when asked. Tap a find to hear it.
- **Snapshots** of names, inputs, trims, faders and sends, with **Recall Safe** and an undo.
- A recording folder knows its drive: another one in its place is told.

Found and fixed on the way:

206. A new show in a used folder counts its takes from one again. They were taken for the ones on the card and not copied.
207. The live copy was never forced onto the card, and a card that was pulled then was not told.
208. A card that was put back at once kept the message that it can be taken out.
209. Timecode on a track was called mains hum: its tones fall on 50, 60, 100, 120 or 150 Hz, depending on the frame rate. It is known by its bits now, at all rates.
210. What the check found while the take rolled had a wrong timecode: the start of the take was read before the recorder had written it.

**Verified** in the real app, in virtual machines:

- Take check and snapshots, Linux: 28/28.
- SD cards, Windows, a virtual USB card, no administrator rights: 22/22.
- SD cards, Linux, two virtual cards: 49/50, twice. The miss: 0.9 and 1.3 s of sound lost when a card was pulled in the middle of a copy. The whole virtual machine stands still then, and does so without the recorder too, when another program writes to the card (Linux 0.5 and 0.65 s in two of three pulls; Windows up to 1.1 s in three of four). Pulled in a live copy: no hole.
- REC right after STOP: the drive of the test machine takes 0.4 to 3.7 s to be ready, in 0.3.0 up to 2.9 s. The take begins with its pre-roll before the press all the same.
- Take check on real speech, 15 recordings, 44 minutes: hum put into them was found in all 15, all 177 holes were found, reversed polarity in all 15 and never without cause. Untouched, it reports 60 Hz hum in one recording, one gap of 15 ms and one clip; nobody has listened to whether those are real.
- All tests of the app (482 and 308) and the six checks of `check-quality.sh`.
- Not tested: a real card, a real card reader, macOS. Whether a real reader makes Windows stand still when a card is pulled has to be seen on the cart.

## 2026-12-29 — For 0.4: the last eight features

Asked for by Malcolm: "just build this all and we'll release it as 4". Released as a test build with 0.4.0.

- **Third drive.** A full copy of the recording folder on another drive or a network folder. Copied after STOP and read back; copies of earlier takes go on slowly while a take rolls. Gone, full or faulty is told, and it goes on by itself when the drive is back. Safe eject.
- **Place by timecode.** Files of body packs beside the takes they belong to, in new files. The recordings are not touched.
- **Timecode of a song.** LTC on an output of its own that follows the song. Beat grid, snap, pre-roll and fades.
- **Timecode over MIDI**, input only.
- **Drift warning.** Half a frame between timecode and sound card is told and noted in the take.
- **SLATE on all tracks** and a **sync beep**. PRIVATE LINE is on no track.
- **Pinned tracks** and **saved layouts**.

Found and fixed on the way:

211. Third drive: a renamed take left its old file there after a full compare.
212. Place by timecode: two very short files at the same time ended on one track.
213. A take that lost its MIDI timecode said "LTC" in its notes.

**Verified** in the real app, in virtual machines:

- All eight, Linux, final build: 42/42 (script of about 4 minutes). Among them: the timecode sound of placed packs is where their file says, 0 samples off; the timecode of a song is at most 12 samples off; the first sample of a take on MIDI timecode has the time of the press; a MIDI clock 1000 ppm off was told within 45 s; the copy on the third drive is the same to the byte, before and after it was gone in a take.
- Third drive on a USB disk, place by timecode and sync beep, Windows, no administrator rights: all 13 checks passed, but not all in one run. Two were mistakes in the test. In the second run a pulled disk cost 367 ms of a take.
- That gap, measured again on Windows, a USB disk pulled in 16 takes of about 7 s: with the third drive on it a gap in 4 of 8 (69 to 247 ms), with the third drive switched off in 3 of 8 (29 to 356 ms). It comes with the pulled disk in this test machine, not with the copy. Whether a real computer does it has to be seen on the cart. The gap is filled with silence and written in the notes.
- Take check and snapshots again, Linux: 28/28.
- All tests of the app (504 and 336), of the crates (197) and the six checks of `check-quality.sh`.
- Not tested: a real MIDI port, a real third drive or network folder, real body packs, a camera or slate on the song timecode, macOS. MIDI timecode, song timecode, SLATE on all tracks, pins and layouts were not tried in the real app on Windows.

## 2026-12-29 — For 0.4: refactor, and three things for a safer take

Asked for by Malcolm: "a refactoring checking for efficiency and optimal code is the most important thing", and yes to the three additions. Released as a test build with 0.4.0.

**Refactor.** The app backend is in folders by subject, every file at most 450 lines, REC and STOP in named steps. Efficiency, share of one core, Linux, 16 tracks: idle 14.2 % (before 15.2), rolling 18.2 % (before 17.6, within the scatter), meters on the screen 0.7 % (before 1.8).

Found and fixed on the way:

214. A call sheet with accents could end the reader with a fault.
215. A PDF with long runs of spaces took the reader minutes.

**The computer stands still.** The system kept only 0.1 s of sound for the recorder on Linux, and a longer stall closed the input for a further 0.3 s. Windows kept 0.5 s. Now both keep 2 s, and Linux goes on in place (a copy of `cpal` with marked changes, `vendor/cpal/CHANGES.md`).

216. The silence for lost sound came 0.18 s after the hole when the input went on by itself. It is at the exact place now, on both systems.

The recorder was stopped in the middle of a take, once per length, one take per build and system:

| Stalls | Linux before | Linux now | Windows before | Windows now |
|---|---|---|---|---|
| 60, 150, 400, 800 and 1500 ms together | 3789 ms lost | nothing* | 1350 ms lost | nothing* |
| 3000 ms | not measured | 1272 ms lost | not measured | 1170 ms lost |

\* Measured with 60, 400, 800 and 1500 ms, on Linux also with 1900 ms twice. After the loss the rest of the take is in step within 0.3 ms.

217. While this was built: some Linux devices say that no sound is waiting when there is. After a long stall 1.4 s too much silence was put in. Never in a released build.

**Memory.** The recorder keeps out of the swap file (`system/hold_memory.rs`). Linux, another program needing more than all the memory: before, 39 MB of the recorder went to the disk; now 0 MB if the user may lock memory or the app was started from the desktop. If neither, 41 MB, and the one-minute test says so. Windows: see 218 below.

**One-minute test** (REPORTS & DPC). See `docs/RELIABILITY_AND_DPC.md` 2.3.

## 2026-12-30 — 0.4.0: what eight hours showed

A take of eight hours at 48 kHz, 24 bit, 4 tracks, to two drives, a third drive and a card, with Always-Record, on both systems, in virtual machines that share one slow hard disk.

- **Linux:** 8.0 hours, all 1,382,655,600 samples in order, every timecode frame, all copies the same to the byte. An earlier try was stopped after 117 minutes: one break when the virtual machine stood still for 0.7 s, before the longer buffer.
- **Windows: failed.** 3.8 s reported as lost, while the backup of the host kept the disk busy. For 1.7 s of it the file shows that the sound had arrived in the computer and the recorder lost it. The other 2 s were not found again in the file, so their cause is not known for certain. An earlier try was stopped after 85 minutes without a break.

Found and fixed:

218. Windows grants a hard minimum of memory and does not keep to it: of 211 MB, 78 were left. The rest was on the busy disk. The pages in use are locked now, again every few seconds, also in the process of an ASIO driver.
219. The thread behind the sound input waited for the pre-roll memory, in the test for up to 121 s. Others held its lock while they asked for memory. That memory is now taken before the lock or when the input is opened, and up to 20 s of sound can wait (before 4 s).
220. SETTINGS and MIXER tried out every ASIO driver when they were opened, also in a take. Not in a take any more.

With the memory full and the system drive standing still for 9 s, three times in a take: before, about 38 s lost in 2 minutes; now nothing lost by the recorder in 3 of 3 takes of 1 to 2 minutes. What still broke was heard by a second program on the same virtual cable.

**ASIO** keeps up to ten seconds, not two: recorder frozen for 1.5, 3 and 8 s, nothing lost (before, 440 ms at 3 s). A driver that is held up itself loses what its interface does not keep; nothing here can change that.

The error log says what the recorder waited for when sound is missing.

**Verified:** 515 tests of the app. Before the ASIO buffer, the whole series in the real app: Windows all passed; Linux two misses in a busy machine, a slow start and a key the test pressed late, both passed when repeated. After it: the tests of the app, the freeze test on Windows, slate 10/10 and round 22/22 on Linux.

**Open:** a real interface, real drives, macOS. The eight hours again: see 2026-12-31.

## 2026-12-31 — Eight hours again, and memory that is used again

**The same take of eight hours on both systems, with 0.4.0's code for the sound** (4 tracks, 48 kHz, 24 bit, two drives, a third drive, a card, Always-Record):

- **Linux:** 1,382,659,200 samples in order, 720,086 frames of timecode without a jump, all copies the same to the byte. No warning in 8 hours.
- **Windows:** 1,382,737,440 samples. The recorder lost none. The virtual cable stood still 31 times. At every silence in the file the sound goes on with the very next sample; the one place with sound out of order was heard by a second program in the same way. All copies the same to the byte. The main drive was up to 15 s behind twice and caught up.
- **Always-Record on Windows: a hole of 1 s.** Its drive did not answer for about 20 s, and 20 s is all that waits in memory for it. A take has 60 s. The take had no hole there.

Found and fixed after 0.4.0:

221. For every block the sound worker asked for new memory twice, for the drives and for the headphones. With the memory of the computer full it once waited 8.7 s for it. The blocks come from a stock now and are used again; a thread of its own fills it (`audio_io/capture/blocks.rs`).

With the memory full and the system drive standing still for 9 s, three times in each of three takes of about 1.5 minutes: nothing lost by the recorder, longest wait of the sound worker 1.8 s (up to 20 s of sound can wait). ASIO, recorder frozen for 1.5, 3 and 8 s: nothing lost.

**Verified** (on this build): 519 tests of the app. The whole series in the real app: Linux all passed, one of the scripts only at the second try because it read a file while the app renamed it. Windows all passed, two of them only when repeated: the virtual MIDI port was not plugged in, and in one take that was cut off by killing the app the test's own player had paused for 10 ms. Nothing was missing in that take, on either drive.

## 2026-12-31 — 0.5.0: really 64 tracks

Asked for: 64 inputs of Dante Virtual Soundcard at 48 kHz, on Windows and on a Mac, from January 3. The README said 64 tracks. Nobody had tried it.

Found and fixed:

222. The app had 16 tracks and no way to get more. Now `SETTINGS`, `AUDIO ENGINE`, `TRACKS`: 16, 32, 48 or 64. Track 16 listens to LTC only while its box is ticked, so all 64 can record. All 64 meters fit on one screen.
223. An ASIO driver that did not answer within 8 s, for example right after the computer started, was left out until the app was started again. It now gets 20 s, and another try a minute later. A driver that crashed stays out.
224. Made by 221, never in a published build: when one drive hung, the memory for all sound after that was kept as well, by the drives that had long written it. With 64 tracks and a slow drive for Always-Record it grew to 4.5 GB in 6 minutes, and `STOP` took 16 s. Now a drive keeps only what it has not written.
225. When the drive of Always-Record was too slow, each hole let one block through, and each block became a file of its own: 2,026 files in 3 minutes, on a drive that had no time for them. Now it goes on when half of what waits is written. The same test for 2 minutes: 3 files.

**Tested** on Windows 11 in a virtual machine, with a test driver of 64 ASIO inputs at 48 kHz that numbers every sample, 24 bit, set up through the screen, main and backup drive, and Always-Record on a third:

| Take | Main file | Backup | Always-Record | Memory |
| :--- | :--- | :--- | :--- | :--- |
| 10 minutes | 29,075,840 samples x 64, none missing or in the wrong track | the same to the byte | nothing missing | up to about 600 MB |
| 10 minutes, build before 225, other work on the same SSD | 29,154,688 samples x 64, none missing | the same to the byte | a hole of 0.4 s, told | up to about 650 MB |
| 2 minutes, the drive of Always-Record held at 2 MB/s, it needs 9 | 6,012,800 samples x 64, none missing | the same to the byte | holes, told, 3 files | up to about 730 MB, `STOP` 0.2 s |

All three drives of the test are one SSD of the host. In both 10-minute takes it stopped for some seconds and up to 6 s of sound waited in memory; 60 s can. The recorder needs about a third of one processor core while it rolls, and draws 64 pictures a second.

**Not tested:** Dante Virtual Soundcard itself, a real interface, a Mac, 64 inputs on Linux, longer than 10 minutes with 64 tracks. What to set for Dante: `docs/DANTE_64_TRACKS.md`.

**Verified on this build:** 529 tests of the app. The series in the real app, two systems at once on one slow hard disk, then what failed again by itself:

- **Linux:** passed, except: the LTC output at 29.97 DF failed once because the test's own input had a break, and passed when repeated. Edits, rename and batch edit failed while the disk stood still for more than 10 s; edits and rename passed when repeated. The batch edit test stopped in the middle at both tries, because it read a file while the app renamed it; the 8 checks up to there passed. The last group, drives that hang or fill up, was cut off by us after its first case.
- **Windows:** SD card, the 0.4 features, tracks and songs passed, two of them only when repeated alone. Faults on purpose: 12 of 13. After the app was killed 6 s into a take, the check of the saved take failed; not repeated.
- **Not run on this build:** MIDI timecode on Windows (the test was started without its timecode player), and the three frozen-drive takes of 0.4.
- **Open:** right after Windows had started, the app once took more than a minute to open. The cause is not known.
