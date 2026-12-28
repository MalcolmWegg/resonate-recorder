# PROGRESS.md — Resonate Recorder Milestone Tracker

| Milestone | Scope | Status | Verification Command |
| :--- | :--- | :--- | :--- |
| **Milestone 0** | Workspace scaffold, `SPEC.md`, `docs/`, `AGENTS.md`, CT 111 toolchain | **DONE** | `cargo test --workspace` |
| **Milestone 1** | `rr-bwf`: Poly + Mono BWF/RF64, BEXT v2, iXML 2.10, crash-safe flush, in-place re-tag (`mediainfo` + `ffprobe` verified) | **DONE** | `cargo test -p rr-bwf` |
| **Milestone 2** | `rr-timecode`: LTC synth + decoder (6 framerates), ToD clock, Auto-Roll state machine | **DONE** | `cargo test -p rr-timecode` |
| **Milestone 3** | `rr-core`, `rr-storage` & `rr-diagnostics`: Dugan/Mix DSP, SQLite WAL take list, checked copies, checksums, pre-flight and driver check. WASAPI/ASIO, pre-roll, meters, headphones (`PL` hard-block) and two-drive writing are in the desktop app | **DONE** | `cargo test -p rr-core -p rr-storage -p rr-diagnostics` |
| **Milestone 4** | `rr-reports` & `rr-control`: Pure-Rust PDF/CSV/ALE/RPP sound reports, HTTP/WS Stream Deck API + PIN/QR LAN Companion, OSC, Mixing Station bridge, radio mics (Shure, Sennheiser EW-DX), MIDI/MMC/Mackie, GPIO/Serial | **DONE** | `cargo test -p rr-reports -p rr-control` |
| **Milestone 4.5** | `rr-playback`: automatic tempo, FFT + Waterfall Spectrogram. Take and song playback (cue points, A-B loop, varispeed, 50 Hz accented Thumper, sample pads) is in the desktop app | **DONE** | `cargo test -p rr-playback` |
| **Milestone 5** | `apps/desktop`: Tauri v2 + React dark-mode & Sun/Exterior cart UI, 60fps Canvas meters, Slate Steppers + Touch Keypad, Crosspoint I/O Matrix, Show Playback, FFT/Waterfall + DPC Pre-Flight, Sound Report Generator & `resonate-profile.json` | **DONE** | `npm test && npm run build` in `apps/desktop` |
| **Milestone 6** | Windows x64 `.msi`/`.exe`/Portable `.zip` (`portable.flag`) packaging, silent Q27/Q28 update check, Q53 offline Whisper model downloader, Linux+Windows CI matrix, ASIO build guide & Windows field-test checklist | **DONE** | `./scripts/check-quality.sh && ./scripts/package-portable-dryrun.sh` |
| **Milestone 7** | Signature Differentiators (`docs/SIGNATURE_FEATURES.md` & `docs/SIDES_INTEGRATION.md`): Offline Take Intelligence, PDF Sides + Boom Op Sync, SAVE LAST, Wireless RF/TX Battery Overlay | **DONE** | `./scripts/check-quality.sh && (cd apps/desktop && npm test && npm run build)` |
| **Hardening** | Continuous Hardening Mode: Windows real-hardware field-test polish, performance tuning, fuzz/edge-case tests, and UI ergonomics. 2026-12-23: timecode, drives, talkback, outputs and restart done on virtual machines (see `REPORT.md`); real interfaces, real timecode box and macOS still to do | **IN PROGRESS** | `./scripts/check-quality.sh` |
