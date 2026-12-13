# PROGRESS.md — Resonate Recorder Milestone Tracker

| Milestone | Scope | Status | Verification Command |
| :--- | :--- | :--- | :--- |
| **Milestone 0** | Workspace scaffold, `SPEC.md`, `docs/`, `AGENTS.md`, CT 111 toolchain | **DONE** | `cargo test --workspace` |
| **Milestone 1** | `rr-bwf`: Poly + Mono BWF/RF64, BEXT v2, iXML 2.10, crash-safe flush, in-place re-tag (`mediainfo` + `ffprobe` verified) | **DONE** | `cargo test -p rr-bwf` |
| **Milestone 2** | `rr-timecode`: LTC synth + decoder (6 framerates), ToD clock, MTC parser, Auto-Roll state machine | **DONE** | `cargo test -p rr-timecode` |
| **Milestone 3** | `rr-core` & `rr-storage`: Virtual 64ch backend, WASAPI/ASIO cfg backends, `rtrb` 3–10s pre-roll, 60fps meters, monitor matrix, dual-drive mirroring | **NEXT** | `cargo test -p rr-core -p rr-storage` |
| **Milestone 4** | `rr-reports` & `rr-control`: Pure-Rust PDF/CSV/ALE sound reports, HTTP/WS Stream Deck API, OSC, MIDI/Mackie, hotkeys | PENDING | `cargo test -p rr-reports -p rr-control` |
| **Milestone 4.5** | `rr-playback` & WildTrax Toolkit: Show/Cue Playback (multi-bus, LTC out, markers, count-in, A-B loop, varispeed, Sample Pad, Playlist), Batch Metadata + Note Banks, Snapshots + Recall Safe, Place-by-Timecode Conform, BLE TC, Spectrum Analyzer | PENDING | `cargo test -p rr-playback` |
| **Milestone 5** | `apps/desktop`: Tauri v2 + React dark-mode Boom Recorder cart UI, 60fps Canvas meters, Take Browser, in-place Metadata Editor | PENDING | `npm run build` in `apps/desktop` |
| **Milestone 6** | Windows x64 `.msi`/`.exe` packaging, CI matrix, ASIO build guide & open-source release prep | PENDING | Full Windows + Linux CI |
| **Milestone 7** | Signature Differentiators (`docs/SIGNATURE_FEATURES.md`): Offline Take Intelligence, Mix Guardian QC Radar, Time-Machine Rehearsal Buffer, 1-Click DIT Wrap Pack, Wireless RF/TX Battery Overlay | PENDING | `./scripts/check-quality.sh` |
