# AGENTS.md — Resonate Recorder Engineering & Overnight Run Contract

Every autonomous or human contributor working on **Resonate Recorder** MUST follow these non-negotiable engineering and verification rules.

## 1. Source of Truth
Before writing any code, read:
- `docs/DESIGN_PHILOSOPHY.md` — **THE CONSTITUTION:** Calm Hardware Deck, Precision Hardware Instrument (zero bouncy animations, color=meaning), Quiet-on-Set (no unsolicited sounds or blocking modals while rolling), 30-Second First Roll, Capture Always Wins, Open Data.
- `docs/DECISIONS_Q1_Q30.md` — Authoritative 30-point zero-assumption contract (S001 rolls, 23.976 default, exclusive solo, 50Hz accented-downbeat Thumper, PA+Earwig count-in, strikethrough False Takes on reports, Volume-GUID drive binding, Sun/Exterior Mode, zero telemetry).
- `docs/DECISIONS_Q31_Q60.md` — Authoritative Q31–Q60 contract (SD live/post-take + read-back SHA-256 + 1-tap Safe Eject + exFAT formatter + card spanning, 5 RF receiver ecosystems, Dugan controls + Mix limiter, Dual Dialogue + Boom Op script cues + Studio NDA zero-AppData mode, Prep Mode, portable `resonate-profile.json`, full M1–M7 `v1.0.0` bar).
- `docs/BUILD_PLAN.md` — Unified Milestone 1–7 master execution map.
- `QUESTIONS.md` — Async Q&A inbox: check for any `[ANSWERED]` items first and apply them; if a genuine ambiguity arises during a headless run, log it as `[OPEN]` with 2–3 options, take the safest reversible default (or move to the next unblocked task), and NEVER stall.
- `SPEC.md` — Product vision, crate boundaries, Milestone 0–6 roadmap.
- `PROGRESS.md` — Current milestone status and next task.
- `docs/MIXER_JUDGMENT.md` — Authoritative on-set production sound mixer judgment (live-roll locks, backup-drive catch-up sync, Wild/False Take rules, LTC exclusion, pre-roll cue marker, 4-way Resolve/Avid/Premiere/Pro Tools dual metadata, Take Playback, LAN Web Companion).
- `docs/RELIABILITY_AND_DPC.md` — What the app does today when something goes wrong: recorder and window apart, late sound and which driver causes it, lost and restarted interfaces, slow and missing drives, power cuts, DIT `.mhl`/`.sha256` manifests.
- `docs/PLAYBACK_AND_TOOLKIT.md` — Plan (its first lines say what is not in the app): dual playback architecture (Take Review Player vs Show/Cue Playback Engine with simultaneous record + LTC out + varispeed + Sample Pad) and WildTrax-parity extensions (Batch Metadata/Note Banks, Snapshots + Recall Safe, Place-by-Timecode Conform, 512ch bitsets, BLE TC, Spectrum Analyzer, Guest Mode). Visual reference: `docs/ui-reference.jpg`.
- `docs/ARCHITECTURE_MODULARITY.md` — Strict anti-monolith decomposition contract (Rust `.rs` <= 450 lines, React `.tsx`/`.ts` <= 300 lines, enforced by `./scripts/check-modularity.sh`).
- `docs/SIGNATURE_FEATURES.md` — Plan (its first lines say what is not in the app): Milestone 7 differentiators (Offline Take Intelligence, Real-Time Mix Guardian QC, Time-Machine Rehearsal Buffer, 1-Click DIT Wrap Pack, Live Wireless RF/TX Battery Overlay — all strictly non-RT).
- `docs/SIDES_INTEGRATION.md` — Production PDF Sides (2-up, watermark strip, revision stars) + Call-Sheet parser, clean text + raw PDF toggle, track-color highlighting, Boom Op LAN sync, live whisper.cpp auto-follow + next-speaker track pulse, and post-record line-to-take playback jump.
- `docs/AUDIO_PIPELINE.md` — The way of the sound through the app, memory, rules for the sound callback, monitor matrix.
- `docs/BWF_IXML_SPEC.md` — Byte-exact WAV/RF64, BEXT v2, iXML 2.10, crash-safe flushing, in-place re-tagging, False Take workflow.
- `docs/TIMECODE_AND_ROLL.md` — SMPTE 12M LTC decoder/synth, ToD clock, Auto-Roll state machine.
- `docs/UI_WIREFRAMES.md` — High-contrast dark-mode cart UI, -20 dBFS meter ballistics, hotkeys, 44x44px tablet tap targets.

## 2. Non-Negotiable Engineering Guardrails
1. **Zero-Alloc / Zero-Lock Audio Callback:** The real-time audio callback thread MUST NEVER allocate on the heap (`Vec::push`, `String`, `Box`, `format!`), acquire a `Mutex`/`RwLock`, or perform file/network I/O. Use `rtrb` and atomics only.
2. **External Validator Proof for Audio/Metadata:** Every `rr-bwf` integration test MUST verify generated WAV/RF64/BEXT/iXML files with external tools installed in CT 111 (`mediainfo --Output=XML` and `ffprobe`), NOT only with our own parser.
3. **Bit-Identical In-Place Re-Tagging:** In-place BWF/iXML metadata edits MUST preserve raw `data` chunk audio bytes bit-for-bit (verified via SHA-256).
4. **Real Signal LTC Testing:** `rr-timecode` tests MUST synthesize real `f32` LTC audio waveforms across all 6 framerates (`23.976`, `24`, `25`, `29.97 DF`, `29.97 NDF`, `30`) and decode them end-to-end (including polarity inversion and ±5% drift).
5. **Windows Cross-Compile Safety:** Every Rust commit MUST pass BOTH Linux tests AND Windows target type-checking:
   - `cargo fmt --check`
   - `cargo clippy --workspace --all-targets -- -D warnings`
   - `cargo test --workspace`
   - `cargo check --workspace --target x86_64-pc-windows-gnu`
- `./scripts/check-modularity.sh` (MUST pass — zero monolithic files)
6. **Cart-Grade UI (No Generic SaaS Slop):** Follow `docs/UI_WIREFRAMES.md` strictly—high-contrast dark instrument styling (Sound Devices / Boom Recorder aesthetic), 60fps Canvas meters (`-20 dBFS` ref, `2s` peak hold, `> -0.5 dBFS` red clip latch), `44x44px` minimum touch targets.
7. **Safety & Repo Hygiene:**
   - Never touch files outside `/home/dev/projects/resonate-recorder`.
   - Never commit secrets, API keys, or large binary `.wav` test artifacts (write test WAVs to `std::env::temp_dir()`).
   - Never force-push. Commit cleanly per completed milestone/sub-milestone only after all checks pass.
   - Always update `PROGRESS.md` and append a concise summary to `REPORT.md` at the end of every run.
- `docs/MIXER_JUDGMENT.md` — Authoritative on-set production sound mixer judgment (live-roll locks, backup-drive catch-up sync, Wild/False Take rules, LTC exclusion, pre-roll cue marker, 4-way Resolve/Avid/Premiere/Pro Tools dual metadata, Take Playback, LAN Web Companion).
- `docs/RELIABILITY_AND_DPC.md` — What the app does today when something goes wrong: recorder and window apart, late sound and which driver causes it, lost and restarted interfaces, slow and missing drives, power cuts, DIT `.mhl`/`.sha256` manifests.
- `docs/PLAYBACK_AND_TOOLKIT.md` — Plan (its first lines say what is not in the app): dual playback architecture (Take Review Player vs Show/Cue Playback Engine with simultaneous record + LTC out + varispeed + Sample Pad) and WildTrax-parity extensions (Batch Metadata/Note Banks, Snapshots + Recall Safe, Place-by-Timecode Conform, 512ch bitsets, BLE TC, Spectrum Analyzer, Guest Mode). Visual reference: `docs/ui-reference.jpg`.
- `docs/ARCHITECTURE_MODULARITY.md` — Strict anti-monolith decomposition contract (Rust `.rs` <= 450 lines, React `.tsx`/`.ts` <= 300 lines, enforced by `./scripts/check-modularity.sh`).
- `docs/SIGNATURE_FEATURES.md` — Plan (its first lines say what is not in the app): Milestone 7 differentiators (Offline Take Intelligence, Real-Time Mix Guardian QC, Time-Machine Rehearsal Buffer, 1-Click DIT Wrap Pack, Live Wireless RF/TX Battery Overlay — all strictly non-RT).
- `docs/SIDES_INTEGRATION.md` — Production PDF Sides (2-up, watermark strip, revision stars) + Call-Sheet parser, clean text + raw PDF toggle, track-color highlighting, Boom Op LAN sync, live whisper.cpp auto-follow + next-speaker track pulse, and post-record line-to-take playback jump.

## 3. Mandatory 4-Phase Closed-Loop Workflow (Every Milestone)
Every overnight or interactive milestone build MUST execute all 4 phases before committing:
1. **Build & Test:** Implement the milestone across clean, focused submodules (`<= 250` lines target for `.rs`, `<= 180` for `.tsx`/`.ts`) with thorough unit + integration tests (including external `mediainfo`/`ffprobe` checks for `rr-bwf` and synthesized signal tests for `rr-timecode`).
2. **Auto-Refactor & Optimization Pass (Mandatory Before Push):**
   - Split any file approaching line caps and extract duplicated logic.
   - Audit every real-time audio/playback hot path for zero heap allocations, zero locks, and minimal branching.
   - Audit every error path: zero `.unwrap()`, `.expect()`, `panic!()`, or `todo!()` in production `src/` code—return typed `Result`s and degrade gracefully.
   - Inspect compiler/clippy diagnostics and eliminate all warnings and dead code.
3. **Full 6-Stage Quality Gate:** Run `./scripts/check-quality.sh` (modularity + zero-panic + `cargo fmt` + `clippy -D warnings` + debug & release `cargo test` + `x86_64-pc-windows-gnu` cross-compile). **Zero failures allowed.**
4. **Commit, Push & Report:** Commit cleanly to `main`, push to `origin`, update `PROGRESS.md`, and append verified metrics (tests, timings, refactor notes) to `REPORT.md`.

## 4. Continuous Hardening Mode (Post-Milestone 6)
Once Milestones 1–6 are marked `DONE`, spare-token runs automatically switch to **Continuous Hardening**: fuzz/property-testing BWF/iXML/LTC parsers, running tests with faults in them (`docs/RELIABILITY_AND_DPC.md` §5), profiling and optimizing hot paths, and tightening UI responsiveness—always passing `./scripts/check-quality.sh` before pushing.
