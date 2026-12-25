# Resonate Recorder

**Open-source (GNU AGPLv3) cross-platform (Windows, macOS, Linux) production sound cart recorder** — a crash-safe, zero-telemetry, hardware-instrument alternative to Boom Recorder / Metacorder built in Rust + Tauri v2 + React.

> **Release Status (Q60):** Milestones 0–6 are implemented and verified in CI (Linux + Windows x64). Public **`v1.0.0`** will ship after Milestone 7 (Signature Differentiators) and real Windows cart hardware sign-off ([`docs/WINDOWS_FIELD_TEST_CHECKLIST.md`](docs/WINDOWS_FIELD_TEST_CHECKLIST.md)).

---

## Screenshots

![Resonate Recorder — Main Cart View](docs/screenshots/cart-view.png)

| Live Cart Mixer | 64ch Crosspoint I/O Matrix |
| :---: | :---: |
| ![Live Cart Mixer](docs/screenshots/mixer-view.png) | ![64ch Crosspoint I/O Matrix](docs/screenshots/io-matrix.png) |

| Show Playback, 50 Hz Thumper & Sample Pads | FFT / Waterfall Spectrogram & DPC Pre-Flight |
| :---: | :---: |
| ![Show Playback Deck](docs/screenshots/playback-view.png) | ![Reports & DPC Diagnostics](docs/screenshots/reports-dpc.png) |

---

## Key Capabilities

- **Crash-Safe Broadcast WAV / RF64 (`rr-bwf`):** Poly & Mono 16/24/32f, BEXT v2, iXML 2.10 + `sTRK` dual compatibility (Resolve, Avid, Premiere, Pro Tools), WAV `cue ` pre-roll markers, 5s/1s header flushing, and SHA-256 bit-identical in-place re-tagging (externally verified with `mediainfo` & `ffprobe`).
- **SMPTE 12M Timecode & Auto-Roll (`rr-timecode`):** Pure-Rust LTC synth & decoder across `23.976 / 24 / 25 / 29.97 DF / 29.97 NDF / 30` fps, mid-take free-run fallback, MTC, BLE TC trait, drift watchdog, and Auto-Roll with 5s pre-roll.
- **Lock-Free 64–512ch Audio Engine (`rr-core`):** Zero-alloc / zero-lock RT callback, `rtrb` 3–10s pre-roll ring buffer, 60fps `-20 dBFS` metering, Dugan automixer, `-1.0 dBFS` Mix limiter, separate `SLATE` vs hard-blocked `PL` IFB comms, WASAPI + MIT-clean ASIO COM discovery + Dual-ASIO `rr-asio-worker`, and built-in Virtual Test Signal Generator.
- **Triple-Drive Mirroring & SD DIT Workflow (`rr-storage`):** Primary + Backup + 3rd full mirror, Volume-GUID drive binding, 64–256 MB RAM stall-absorber queues, `_PART2` auto-split, SD live/post-take with read-back SHA-256 & 1-tap Safe Eject, Silverstack `.mhl`, Catch-Up Sync, `rclone` uploader, SQLite WAL + `project.json`, Portable USB (`portable.flag`) & Strict Studio NDA mode, and 1-click offline Whisper model manager.
- **Production Sides & Take Transcripts (`rr-intelligence`):** Import sides as PDF (text PDFs from any screenwriting app, including CID-font, watermarked, call-sheet-bundled and 2-up landscape sides), Final Draft `.fdx`, Fountain or plain text. Scenes, character cues, parentheticals, dual dialogue, `(MORE)`/`(CONT'D)` page breaks and revision `*` marks are kept; watermarks, cover pages and call sheets are dropped. Scanned PDFs (no text layer) are refused with a clear message. **Live auto-follow** listens to the program mix and follows the script word by word, so pickups and "back to one" land on the right line without anyone punching in a cue. Click **INSTALL LIVE FOLLOW** once (about 60 MB: an offline streaming English recogniser, sherpa-onnx + a 20M-parameter Zipformer, Apache-2.0); nothing leaves the machine. It runs on one low-priority thread, reads a copy of the inputs (never the audio callback) and backs off for 30 s if the capture path ever drops samples. Without the pack it falls back to following whoever is talking from the lav meters: name each lav after its character (e.g. `LAV JUNE`). After each take, offline Whisper (`whisper-cli` + a model from the built-in manager) writes a transcript with real per-sentence timestamps: it waits until you stop rolling (and steps aside if you roll again), runs at the lowest CPU priority, puts **▶ Txx @ timecode** links on the lines that were spoken, and saves the transcript and `.srt` next to the take. The loaded sides, original PDF, pinned cues and pen marks are kept in the project folder (`.resonate/intelligence/`), so they survive a restart; cues stay on their line when revised pages arrive, and POP-OUT opens the same live script in its own window.
- **DPC Watchdog & Out-of-Process Daemon (`rr-diagnostics`, `rr-daemon`):** Core-0/MMCSS Set Mode, ETW DPC driver attribution, wedged-driver circuit breaker, silent zero-telemetry update check, and UI-crash-surviving recording daemon.
- **Delivery, Control & Show Playback (`rr-reports`, `rr-control`, `rr-playback`):** Pure-Rust PDF/CSV/ALE/RPP sound reports + 1-Click DIT Wrap Pack, radio mic battery and signal from Shure and Sennheiser EW-DX receivers, MIDI/MMC/Mackie/OSC/serial footswitches/Stream Deck HTTP+WS, simultaneous Show Playback + 50 Hz accented Thumper + BPM Grid + Sample Pad + FFT/Waterfall Spectrogram.
- **Precision Cart UI (`apps/desktop`):** Tauri v2 + React dark-mode & Sun/Exterior daylight UI with isolated 60fps Canvas meters, touch Slate Keypad, Crosspoint I/O Matrix, and portable `resonate-profile.json`.

---

## Documentation

- **Cart Quick Start (30-Second First Roll):** [`docs/CART_QUICK_START.md`](docs/CART_QUICK_START.md)
- **ASIO & Dante Virtual Soundcard Build Guide:** [`docs/ASIO_BUILD_GUIDE.md`](docs/ASIO_BUILD_GUIDE.md)
- **Windows Hardware Field-Test Checklist:** [`docs/WINDOWS_FIELD_TEST_CHECKLIST.md`](docs/WINDOWS_FIELD_TEST_CHECKLIST.md)
- **Contributing & Engineering Guardrails:** [`CONTRIBUTING.md`](CONTRIBUTING.md)
- **Architecture & Specifications:** [`SPEC.md`](SPEC.md), [`docs/DESIGN_PHILOSOPHY.md`](docs/DESIGN_PHILOSOPHY.md), [`docs/BUILD_PLAN.md`](docs/BUILD_PLAN.md), [`PROGRESS.md`](PROGRESS.md)

---

## Quick Build & Verification

```bash
# Full 6-stage quality gate (modularity, zero-panic, fmt, clippy -D warnings,
# debug + release workspace tests with mediainfo/ffprobe, Win64 cross-compile)
./scripts/check-quality.sh

# Desktop UI tests & production bundle
cd apps/desktop && npm ci && npm test && npm run build

# Tauri v2 desktop backend tests
cd apps/desktop/src-tauri && cargo clippy --all-targets -- -D warnings && cargo test
```

### Windows Packaging (`.msi`, `-setup.exe`, Portable `.zip`)

```powershell
# 1. Build daemon + Tauri v2 Windows installers
cargo build --release -p rr-daemon
cd apps\desktop
npm ci
npx @tauri-apps/cli@2 build --bundles msi,nsis

# 2. Assemble zero-install Portable ZIP (with portable.flag) & SHA256SUMS.txt
cd ..\..
.\scripts\package-windows-portable.ps1 -Version 0.1.0 -OutDir dist-release
```


---

## License & Commercial Dual-Licensing

The Windows installers contain Steinberg's ASIO SDK, used under the GPLv3 ([details](docs/ASIO_BUILD_GUIDE.md)). ASIO is a trademark and software of Steinberg Media Technologies GmbH.

Resonate Recorder is dual-licensed under the **GNU Affero General Public License v3.0 ([`LICENSE`](LICENSE))** and a **Commercial License ([`COMMERCIAL-LICENSE.md`](COMMERCIAL-LICENSE.md))**:

- **Free for Sound Mixers:** Working production sound mixers and freelancers can download and use Resonate Recorder 100% free — including on paid commercial sets.
- **Anti-Theft Copyleft (AGPLv3):** Competitors and vendors cannot absorb this codebase into closed-source subscription products or hosted services without open-sourcing their entire product under AGPLv3.
- **Commercial Licensing:** Corporations, studios, rental houses, and OEMs seeking proprietary integration, private forks, or enterprise support can purchase a commercial license (see [`COMMERCIAL-LICENSE.md`](COMMERCIAL-LICENSE.md)).

---

## Built by a Working Sound Mixer

Built by **Malcolm** at **[Resonate Productions](https://resonateproductions.ca)** because working sound mixers shouldn't have to pay recurring monthly subscriptions just to run a reliable, crash-safe recorder on their own cart.

If this saves you money or stress on set, check out **[TrueKeep Invoice](https://truekeepinvoice.com)** — invoicing, running client tabs, gear kit rentals, day-rates/OT timecards, and **real-time tax set-asides per invoice** built specifically for freelance sound mixers, A1s, and film/AV crew.

---

## Transparency: AI-Assisted Development & Call for Contributors

This project was built with the assistance of AI coding tools — **and it is not a one-prompt throwaway build.** Every workflow, audio/timecode requirement, BWF/iXML contract, and cart UI decision was specified, directed, and iterated on with care by a working production sound mixer, backed by written architecture specs ([`SPEC.md`](SPEC.md)), strict modularity and zero-panic engineering gates ([`CONTRIBUTING.md`](CONTRIBUTING.md)), external `mediainfo`/`ffprobe` verification, and automated CI.

Resonate Recorder is open-sourced under GNU AGPLv3 specifically so **real Rust, audio DSP, Tauri, and cross-platform developers** — as well as fellow production sound mixers — can audit the code, challenge assumptions, catch edge cases, and help harden it into a rock-solid, set-proven tool. Issues, code reviews, hardware field tests, and PRs are very welcome.
