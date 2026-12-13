# SPEC.md — Resonate Recorder

**Version:** 1.0.0  
**Status:** Approved for Implementation  
**License:** MIT  
**Target Platform:** Windows 10/11 (x64), with headless Linux CI/test support

---

## 1. Product Vision

Resonate Recorder is an open-source (MIT-licensed), Windows-native production sound cart recorder. It is the Windows equivalent of Boom Recorder / Metacorder, built cleanly from day one with **zero proprietary runtime dependencies**.

Key principles:

- **Open from day one.** No closed-source components, no paid SDKs required to build or run.
- **ASIO is optional.** The Steinberg ASIO SDK may be used as an optional build-time dependency for low-latency professional audio I/O. The default and fallback path is WASAPI.
- **Hardware-free testing.** A built-in Virtual Test Signal Driver generates sine, pink noise, and LTC test streams for up to 64 channels, enabling full CI testing on Linux and Windows without physical audio hardware.
- **Production-grade reliability.** Crash-safe recording, dual-drive mirroring, and deterministic file naming are first-class features, not afterthoughts.
- **Ergonomic cart operation.** The UI is designed for high-pressure on-set use: oversized timecode, one-tap metadata actions, touchscreen-friendly targets, and keyboard-first shortcuts.

---

## 2. Architecture & Tech Stack

### 2.1 Workspace Layout

```
resonate-recorder/
├── Cargo.toml                  # Workspace root
├── crates/
│   ├── rr-core/                # Real-time audio engine
│   ├── rr-bwf/                 # BWF/RF64 WAV reader/writer + metadata
│   ├── rr-timecode/            # LTC, MTC, ToD clock, Auto-Roll
│   ├── rr-storage/             # Dual-drive mirroring, file templates, health
│   ├── rr-reports/             # PDF/CSV/ALE sound reports
│   └── rr-control/             # MIDI, OSC, HTTP/WebSocket, hotkeys, pedals
├── apps/
│   └── desktop/                # Tauri v2 + React + TypeScript + Tailwind
├── tests/                      # Cross-crate integration tests
├── docs/
└── scripts/                    # CI helpers, test signal generation scripts
```

### 2.2 Crate Specifications

---

#### 2.2.1 `rr-core` — Real-Time Audio Engine

**Purpose:** Provide a unified real-time audio engine abstraction over ASIO and WASAPI backends, plus a Virtual Test Signal Generator for hardware-free testing.

**Responsibilities:**

- **Audio Backend Trait:**
  ```rust
  pub trait AudioBackend: Send + Sync {
      fn name(&self) -> &str;
      fn sample_rate(&self) -> u32;
      fn channel_count(&self) -> usize;
      fn start(&mut self, callback: Arc<dyn AudioCallback>) -> Result<(), BackendError>;
      fn stop(&mut self) -> Result<(), BackendError>;
      fn latency_samples(&self) -> u32;
  }

  pub trait AudioCallback: Send + Sync {
      /// Called on the real-time audio thread.
      /// `inputs` and `outputs` are interleaved or planar depending on backend config.
      /// MUST NOT allocate, lock, or perform I/O.
      fn process(&mut self, inputs: &[&[f32]], outputs: &mut [&mut [f32]], frame_count: usize);
  }
  ```

- **ASIO Backend (Windows, optional build-time):**
  - Compiled only when `--features asio` is enabled and the Steinberg ASIO SDK is present at build time.
  - Provides low-latency multi-channel I/O.
  - Graceful fallback to WASAPI if no ASIO driver is available at runtime.

- **WASAPI Backend (Windows, default):**
  - Uses Windows Audio Session API in shared or exclusive mode.
  - Supports up to 64 input channels (aggregated devices where available).
  - Automatic sample rate and buffer size negotiation.

- **Virtual Test Signal Generator (all platforms):**
  - Generates deterministic test signals for up to 64 channels.
  - Signal types: sine (configurable frequency per channel), pink noise, and SMPTE LTC timecode.
  - Runs headless on Linux and Windows for CI.
  - Configurable sample rate (44.1k, 48k, 96k, 192k) and buffer size.

- **Lock-Free Ring Buffer (`rtrb`):**
  - Continuous pre-roll buffer holding 3–10 seconds of audio (configurable).
  - Single-producer (audio callback), single-consumer (disk writer) per channel.
  - Zero allocations, zero locks on the real-time thread.
  - On record start, the pre-roll buffer is flushed to disk first, then live audio continues seamlessly.

- **Sample-Accurate Metering:**
  - Per-channel Peak and RMS metering.
  - 60 fps snapshot delivery to the UI via a lock-free SPSC queue.
  - Peak hold with configurable decay time.
  - RMS window configurable (default 300 ms).

- **Headphone Monitor Matrix:**
  - Low-latency monitor mix bus with per-channel:
    - PFL (Pre-Fade Listen)
    - Solo
    - Mute
    - Level trim
    - Pan (for stereo monitor bus)
  - L/R cart mix bus with per-channel level and pan.
  - Monitor output routed to a configurable output pair (ASIO/WASAPI).
  - All monitor processing on the real-time thread, lock-free.

**Non-Functional Requirements:**
- Zero heap allocations on the audio callback thread.
- Zero locks on the audio callback thread.
- All cross-thread communication via lock-free structures (`rtrb`, `crossbeam-channel` for non-RT paths).

**Test Commands:**
```bash
cargo test -p rr-core --features virtual-backend
cargo test -p rr-core --features virtual-backend --test pre_roll_integrity
cargo test -p rr-core --features virtual-backend --test metering_accuracy
```

---

#### 2.2.2 `rr-bwf` — BWF WAV / RF64 Reader & Writer

**Purpose:** Spec-compliant Polyphonic and Monophonic BWF WAV + RF64 (>4GB) file writing and reading, with full BEXT and iXML 2.10 metadata support, crash-safe header flushing, and in-place metadata re-tagging.

**Responsibilities:**

- **Polyphonic WAV (WAVE_FORMAT_EXTENSIBLE):**
  - Up to 64 channels in a single interleaved file.
  - Channel mask and channel order preserved.
  - 16-bit, 24-bit, and 32-bit float PCM support.

- **Monophonic WAV:**
  - One file per channel (Boom Recorder "ISO" mode).
  - Deterministic suffix naming (`_T01`, `_T02`, ...).

- **RF64 Support:**
  - Automatic switch to RF64 when file size exceeds 4GB.
  - `ds64` chunk with correct `riffSize`, `dataSize`, and `sampleCount` fields.
  - Backward-compatible `JUNK` chunk placeholder for WAV readers.

- **BEXT Chunk (Broadcast Audio Extension):**
  - Full support for all BEXT fields:
    - Description, Originator, OriginatorReference, OriginationDate, OriginationTime
    - TimeReference (sample count since midnight)
    - Version, UMID, LoudnessValue, LoudnessRange, MaxTruePeakLevel, MaxMomentaryLoudness, MaxShortTermLoudness
    - CodingHistory

- **iXML 2.10 Metadata:**
  - Full iXML 2.10 chunk support with fields:
    - `PROJECT`, `SCENE`, `TAKE`, `TAPE` (Roll), `CIRCLED`, `WILD_TRACK`, `FALSE_TAKE`, `NOTE`
    - `FILE_UID` (UUID), `UBITS` (User Bits)
    - `SPEED` / `TIMECODE_RATE` / `SAMPLE_RATE`
    - `TRACK_LIST` with per-track:
      - Channel index
      - Interleave index
      - Track name
      - Function (`MIX` or `ISO`)

- **Crash-Safe Header Flushing:**
  - Periodic header flush (configurable, default every 5 seconds) updates:
    - RIFF/RF64 size fields
    - `data` chunk size
    - BEXT `TimeReference`
    - iXML metadata
  - On sudden power loss, at most a few seconds of audio are lost; all previously flushed frames remain readable.
  - Uses `FlushFileBuffers` on Windows / `fsync` on Linux for the header region.

- **In-Place Metadata Re-tagging:**
  - Safely rewrite BEXT and iXML chunks in an existing file without re-encoding audio.
  - Preserves all audio sample data byte-for-byte.
  - Handles chunk size changes by rewriting the file structure (copy-on-write for the header region only).
  - Atomic operation: writes to a temporary file, then renames over the original.

- **Reader:**
  - Full BWF/RF64 parsing.
  - Streaming read support for large files.
  - Metadata extraction API for the Take Browser.

**Non-Functional Requirements:**
- Writer must not block the real-time audio thread.
- All disk I/O on dedicated writer threads.
- File format compliance verified against EBU Tech 3285 and iXML 2.10 specifications.

**Test Commands:**
```bash
cargo test -p rr-bwf
cargo test -p rr-bwf --test rf64_large_file
cargo test -p rr-bwf --test crash_safety_simulation
cargo test -p rr-bwf --test ixml_roundtrip
cargo test -p rr-bwf --test in_place_retag
```

---

#### 2.2.3 `rr-timecode` — Timecode Engine

**Purpose:** Real-time LTC decoding, Time-of-Day free-run clock, MTC input, and Auto-Roll trigger logic.

**Responsibilities:**

- **LTC Decoder:**
  - Decodes SMPTE LTC from any assigned audio input channel.
  - Supported frame rates: 23.976, 24, 25, 29.97 DF, 29.97 NDF, 30 fps.
  - Robust decoding with error detection and correction.
  - Outputs: timecode (HH:MM:SS:FF), user bits, frame rate, sync status.
  - Lock-free communication to the UI thread.

- **Time-of-Day (ToD) Free-Run Clock:**
  - Internal clock synchronized to system time at session start.
  - Drift compensation using system clock (configurable resync interval).
  - Generates timecode at the session frame rate.
  - Used when no external LTC source is assigned.

- **MTC (MIDI Timecode) Input:**
  - Receives MIDI Timecode via `rr-control` MIDI input.
  - Quarter-frame message assembly.
  - Full-frame message support.
  - Frame rate detection from MTC.

- **Auto-Roll Trigger:**
  - Automatically starts recording when external timecode starts running.
  - Automatically stops recording when external timecode stops.
  - Configurable debounce/hold-off time (default 500 ms start, 2 s stop).
  - Configurable pre-roll inclusion (uses `rr-core` pre-roll buffer).
  - Manual override always available.

**Non-Functional Requirements:**
- LTC decoding must run on a dedicated thread, not the audio callback thread.
- Timecode display updates at 60 fps minimum.

**Test Commands:**
```bash
cargo test -p rr-timecode
cargo test -p rr-timecode --test ltc_decode_accuracy
cargo test -p rr-timecode --test ltc_all_framerates
cargo test -p rr-timecode --test auto_roll_trigger
cargo test -p rr-timecode --test mtc_quarter_frame
```

---

#### 2.2.4 `rr-storage` — Storage & Mirroring Engine

**Purpose:** Real-time dual-drive mirroring, deterministic file naming, drive health monitoring, and non-blocking disk writer threads.

**Responsibilities:**

- **Dual-Drive Mirroring:**
  - Primary SSD + Backup SSD/SD/folder.
  - Every recorded frame is written to both destinations.
  - Configurable mirroring policy:
    - Strict (both must succeed, else recording stops with error)
    - Lenient (primary must succeed, backup failure warns but continues)
  - Per-drive write queue with independent writer threads.

- **Deterministic Filename/Folder Templates:**
  - Template syntax: `{PROJECT}/{ROLL}/{SCENE}_{TAKE}.WAV`
  - Supported variables: `{PROJECT}`, `{ROLL}`, `{SCENE}`, `{TAKE}`, `{DATE}`, `{TIME}`, `{SAMPLE_RATE}`, `{BIT_DEPTH}`, `{CHANNEL_COUNT}`, `{TIMECODE}`
  - Collision detection with automatic suffix (`_01`, `_02`, ...).
  - Configurable per project.

- **Drive Health Monitoring:**
  - Per-drive free space tracking (updates every 5 seconds).
  - Write latency monitoring (rolling average, p95, p99).
  - Warning thresholds: free space < 10% or < 30 minutes of recording time.
  - Critical thresholds: free space < 5% or < 10 minutes of recording time.
  - Health status exposed to UI via lock-free channel.

- **Non-Blocking Disk Writer Threads:**
  - Dedicated writer thread per drive.
  - Receives audio buffers from the pre-roll/record ring buffer.
  - Handles file creation, header writing, data writing, and periodic header flush.
  - Never blocks the audio callback thread.

**Non-Functional Requirements:**
- Writer threads must keep up with real-time data rates (up to 64ch × 192kHz × 32-bit float ≈ 49 MB/s per drive).
- Crash-safe: sudden power loss loses at most a few seconds of audio; existing frames remain readable.

**Test Commands:**
```bash
cargo test -p rr-storage
cargo test -p rr-storage --test mirroring_integrity
cargo test -p rr-storage --test filename_templates
cargo test -p rr-storage --test drive_health_monitoring
cargo test -p rr-storage --test crash_safety
```

---

#### 2.2.5 `rr-reports` — Sound Report Generator

**Purpose:** Generate professional sound reports per Roll/Day in PDF, CSV, and Avid ALE formats.

**Responsibilities:**

- **PDF Sound Report:**
  - Customizable production header (production name, director, date, location).
  - Logo support (PNG/SVG embedded).
  - Mixer and boom operator info fields.
  - Roll summary table: scene, take, timecode start/end, duration, circled, wild track, false take.
  - Notes field per take.
  - Configurable layout templates (A4/Letter, portrait/landscape).
  - Generated using a pure-Rust PDF library (no external dependencies).

- **CSV Export:**
  - One row per take.
  - Columns: Project, Roll, Scene, Take, Timecode Start, Timecode End, Duration, Circled, Wild Track, False Take, Notes, File UID, Sample Rate, Bit Depth, Channel Count.

- **Avid ALE Export:**
  - Standard ALE format for Avid Media Composer import.
  - Includes all metadata fields plus tape name and source file path.

- **Report Generation Triggers:**
  - Manual: user clicks "Generate Report" in UI.
  - Automatic: on roll change (end of roll).
  - Automatic: on session end.

**Non-Functional Requirements:**
- Report generation must not interfere with recording.
- Runs on a background thread.

**Test Commands:**
```bash
cargo test -p rr-reports
cargo test -p rr-reports --test pdf_generation
cargo test -p rr-reports --test csv_export
cargo test -p rr-reports --test ale_export
cargo test -p rr-reports --test report_content_accuracy
```

---

#### 2.2.6 `rr-control` — External Control Layer

**Purpose:** External control surface and trigger layer supporting MIDI, OSC, HTTP/WebSocket, USB foot pedals, and global hotkeys.

**Responsibilities:**

- **MIDI / Mackie Control:**
  - MIDI input for transport controls (Record, Stop, Play).
  - Mackie Control protocol support for fader/knob control of monitor mix.
  - MIDI Timecode (MTC) output passthrough to `rr-timecode`.
  - MIDI learn functionality for mapping arbitrary CC/notes to actions.

- **OSC Server/Client:**
  - OSC server for receiving commands (record, stop, metadata updates).
  - OSC client for sending status updates (timecode, recording state, meter levels).
  - Standard namespace: `/resonate/record`, `/resonate/stop`, `/resonate/scene`, `/resonate/take`, etc.

- **Stream Deck / HTTP-WebSocket API:**
  - HTTP REST API on localhost (configurable port, default 8080).
  - WebSocket endpoint for real-time status push.
  - Stream Deck plugin compatibility via WebSocket.
  - Endpoints:
    - `POST /api/record` — start recording
    - `POST /api/stop` — stop recording
    - `POST /api/circle` — mark current take as circled
    - `POST /api/false-take` — mark current take as false take
    - `POST /api/wild-track` — mark current take as wild track
    - `POST /api/metadata` — update scene/take/note metadata
    - `GET /api/status` — current status (timecode, recording state, drive health)
    - `WS /ws` — real-time status stream

- **USB Foot Pedal / Global Hotkeys:**
  - USB HID foot pedal support (configurable button mapping).
  - Global hotkeys (configurable, default: F9 = Record, F10 = Stop, F11 = Circle, F12 = False Take).
  - Hotkeys work even when app is not focused (Windows global hotkey registration).

**Non-Functional Requirements:**
- All control inputs processed on dedicated threads.
- Control latency < 50 ms from input to action.
- No impact on audio callback thread.

**Test Commands:**
```bash
cargo test -p rr-control
cargo test -p rr-control --test midi_mapping
cargo test -p rr-control --test osc_protocol
cargo test -p rr-control --test http_api
cargo test -p rr-control --test websocket_stream
cargo test -p rr-control --test hotkey_registration
```

---

### 2.3 Desktop UI (`apps/desktop`)

**Stack:** Tauri v2 + React + TypeScript + Tailwind CSS

**Layout (Boom Recorder / Metacorder style, high-contrast dark mode):**

```
┌──────────────────────────────────────────────────────────────────────────────┐
│  RESONATE RECORDER                                    [DRIVE STATUS BAR]     │
│                                                                              │
│  ┌────────────────────────────────────────────────────────────────────────┐  │
│  │  TC: 01:23:45:12  ● REC  [PRE-ROLL 5s]  [ARMED: 12/64]               │  │
│  │  STATUS BANNER (oversized, color-coded)                               │  │
│  └────────────────────────────────────────────────────────────────────────┘  │
│                                                                              │
│  ┌────────────────────────────────────────────────────────────────────────┐  │
│  │  SCENE: 42A   TAKE: 3   ROLL: 007   [AUTO-INCREMENT]                  │  │
│  │  [FALSE TAKE]  [WILD TRACK]  [CIRCLE TAKE]  [NOTE: ___________]       │  │
│  └────────────────────────────────────────────────────────────────────────┘  │
│                                                                              │
│  ┌────────────────────────────────────────────────────────────────────────┐  │
│  │  CH  ARM  ISO/MIX  SOLO  MUTE  NAME        PEAK/RMS METER (60fps)     │  │
│  │  01  [✓]  [ISO ]   [ ]   [ ]   Boom L      ████████░░░░░░░░░░░░░░░░   │  │
│  │  02  [✓]  [ISO ]   [ ]   [ ]   Boom R      ██████░░░░░░░░░░░░░░░░░░   │  │
│  │  03  [✓]  [ISO ]   [ ]   [ ]   Lav 1       ████░░░░░░░░░░░░░░░░░░░░   │  │
│  │  ... (up to 64 channels, scrollable)                                  │  │
│  └────────────────────────────────────────────────────────────────────────┘  │
│                                                                              │
│  ┌────────────────────────────────────────────────────────────────────────┐  │
│  │  TAKE BROWSER: [Recent Takes] [Metadata Editor] [Sound Reports]       │  │
│  └────────────────────────────────────────────────────────────────────────┘  │
│                                                                              │
│  STATUS BAR: [Primary: 1.2TB free] [Backup: 512GB free] [TC: LOCKED] [48k]  │
└──────────────────────────────────────────────────────────────────────────────┘
```

**UI Features:**

- **Oversized Timecode Display:** Large monospace font, color-coded (green = running, red = stopped, yellow = waiting for TC).
- **REC / PRE-ROLL / ARMED Status Banner:** Prominent color-coded banner.
- **60fps Canvas Peak/RMS Meters:** Up to 64 channels, hardware-accelerated Canvas rendering.
- **Per-Track Controls:** Arm, ISO/Mix assignment, Solo, Mute, Name, track color.
- **Reusable Track Templates:** Save/load track configurations (names, routing, arm state).
- **Scene/Take/Roll Auto-Increment Bar:** Configurable auto-increment behavior.
- **One-Tap Action Buttons:** False Take, Wild Track, Circle Take — large touchscreen-friendly targets.
- **Post-Record Take Browser:** Browse recorded takes, preview metadata, edit in place.
- **In-Place Metadata Editor:** Edit BEXT/iXML metadata without re-encoding audio.
- **Drive Mirroring Status Bar:** Real-time drive health, free space, write latency.
- **Keyboard-First Hotkeys:** All primary actions accessible via keyboard.
- **Touchscreen-Friendly:** Minimum 44×44 px tap targets for cart tablets.

**Tauri Backend Bridge:**
- Rust commands exposed to the React frontend via Tauri IPC.
- All heavy processing (audio, storage, timecode) in Rust.
- UI receives state updates via Tauri events (60 fps metering, timecode, status).

---

## 3. Non-Functional Requirements

### 3.1 Real-Time Audio Thread Guarantees

- **Zero heap allocations** on the audio callback thread.
- **Zero locks** on the audio callback thread.
- All cross-thread communication via lock-free structures (`rtrb`, `crossbeam-channel` for non-RT paths).
- Audio callback thread priority set to `THREAD_PRIORITY_TIME_CRITICAL` (Windows) / `SCHED_FIFO` (Linux, if permitted).

### 3.2 Crash Safety

- Sudden power loss loses **at most a few seconds** of audio (configurable header flush interval, default 5 seconds).
- All previously flushed frames remain readable.
- BWF/RF64 headers are periodically flushed to disk.
- Dual-drive mirroring provides redundancy against single-drive failure.

### 3.3 Headless Linux CI/Testability

- Every crate (`rr-core`, `rr-bwf`, `rr-timecode`, `rr-storage`, `rr-reports`, `rr-control`) must compile and pass unit + integration tests on Linux.
- Testing uses the Virtual Test Signal / LTC Generator backend — no physical audio hardware required.
- CI pipeline (GitHub Actions or similar) runs all tests on every push and nightly.

### 3.4 Performance Targets

- Audio latency (input → monitor output): < 10 ms with ASIO, < 30 ms with WASAPI.
- UI metering update rate: 60 fps.
- Timecode display update rate: 60 fps.
- Control input latency: < 50 ms.
- Maximum channel count: 64 input channels.
- Supported sample rates: 44.1 kHz, 48 kHz, 88.2 kHz, 96 kHz, 176.4 kHz, 192 kHz.
- Supported bit depths: 16-bit, 24-bit, 32-bit float.

### 3.5 Reliability Targets

- 12+ hours continuous recording without restart.
- Zero dropped samples during normal operation.
- Graceful degradation on drive failure (warning, not crash).
- Automatic recovery from temporary drive disconnection.

---

## 4. Milestone Roadmap

Each milestone is designed to be implementable and verifiable by autonomous overnight runs. All test commands must pass on Linux (headless CI) unless otherwise noted.

---

### Milestone 0: Workspace Scaffolding & CI Foundation

**Goal:** Establish the Rust workspace, crate structure, CI pipeline, and basic test infrastructure.

**Deliverables:**
- Workspace `Cargo.toml` with all 6 crates and desktop app scaffolded.
- GitHub Actions CI pipeline running `cargo build --workspace` and `cargo test --workspace` on Linux.
- Basic crate skeletons with module structure and public API stubs.
- Virtual Test Signal Generator skeleton in `rr-core` (sine wave generation only).
- `README.md` with build instructions.

**Acceptance Criteria:**
- [ ] `cargo build --workspace` succeeds on Linux.
- [ ] `cargo test --workspace` succeeds on Linux (even with trivial tests).
- [ ] CI pipeline runs on every push.
- [ ] Virtual Test Signal Generator produces a valid sine wave (verified by unit test).

**Test Commands:**
```bash
cargo build --workspace
cargo test --workspace
cargo test -p rr-core --test virtual_signal_sine
```

---

### Milestone 1: `rr-bwf` — BWF/RF64 Writer & Reader

**Goal:** Complete, spec-compliant BWF/RF64 writer and reader with full metadata support.

**Deliverables:**
- Polyphonic and monophonic WAV writing (16/24/32-bit float).
- RF64 support for files > 4GB.
- BEXT chunk with all fields.
- iXML 2.10 chunk with all specified fields.
- Crash-safe periodic header flushing.
- In-place metadata re-tagging.
- Streaming reader with metadata extraction.

**Acceptance Criteria:**
- [ ] All unit and integration tests pass on Linux (`cargo test -p rr-bwf`).
- [ ] Polyphonic & monophonic round-trip verified (16-bit, 24-bit, 32-bit float).
- [ ] RF64 header transition tested (simulated >4GB offsets & `ds64` validation).
- [ ] Crash-safety simulation verifies partial take readability after mid-write truncation.
- [ ] In-place metadata re-tagging preserves audio bytes bit-for-bit.

---

### Milestone 2: `rr-timecode` — LTC Decoder, ToD Clock, MTC & Auto-Roll

**Goal:** Real-time SMPTE LTC decoding across all film/TV frame rates, ToD free-run clock, MTC input, and Auto-Roll trigger state machine.

**Deliverables:**
- Pure-Rust (or clean C-free) LTC generator + decoder for `23.976`, `24`, `25`, `29.97 DF/NDF`, `30` fps.
- Time-of-Day free-run clock with drift compensation.
- MTC quarter-frame & full-frame parser.
- Auto-Roll trigger state machine with configurable start/stop hold-off and manual override.

**Acceptance Criteria:**
- [ ] `cargo test -p rr-timecode` passes across all 6 frame rates using generated LTC audio streams.
- [ ] Auto-Roll triggers start/stop cleanly with debounce and handles noisy/dropped frames without false triggers.

---

### Milestone 3: `rr-core` & `rr-storage` — Real-Time Engine, Pre-Roll & Dual-Drive Mirroring

**Goal:** End-to-end 64-channel recording pipeline with lock-free 3–10s pre-roll ring buffer, Peak/RMS metering, monitor matrix, and dual-drive mirrored BWF writing.

**Deliverables:**
- `AudioBackend` trait + Virtual Test Signal Generator (sine, pink noise, LTC) up to 64 channels.
- Windows WASAPI backend + optional `--features asio` Steinberg ASIO backend (cfg-gated for Windows).
- Lock-free `rtrb` 3–10s pre-roll ring buffer + zero-alloc audio callback.
- 60fps Peak/RMS metering snapshots + PFL/Solo/Mute/L-R monitor matrix.
- Dual-drive mirroring engine (`Strict` & `Lenient` policies), deterministic filename templates, drive health monitor.

**Acceptance Criteria:**
- [ ] `cargo test -p rr-core` and `cargo test -p rr-storage` pass on Linux.
- [ ] End-to-end integration test records 64ch Virtual Audio + LTC with 5s pre-roll to two temp directories, verifying byte-identical Poly/Mono BWF+iXML files and accurate `TimeReference`.

---

### Milestone 4: `rr-reports` & `rr-control` — Sound Reports & External Control

**Goal:** Production sound reports (PDF, CSV, Avid ALE) and external cart control (MIDI/Mackie, OSC, HTTP/WebSocket API for Stream Deck, hotkeys/foot pedal).

**Deliverables:**
- Pure-Rust PDF sound report generator (custom header/logo, mixer/boom op, roll table, circled/wild/false markers).
- CSV and Avid ALE exporters.
- Local HTTP REST + WebSocket status server (`/api/*`, `/ws`), OSC server/client, MIDI/Mackie mapper.

**Acceptance Criteria:**
- [ ] `cargo test -p rr-reports` validates generated PDF structure, CSV columns, and Avid ALE syntax.
- [ ] `cargo test -p rr-control` verifies HTTP/WS transport commands and OSC message handling.

---

### Milestone 5: `apps/desktop` — Tauri v2 + React Cart UI

**Goal:** Complete Boom Recorder / Metacorder-inspired high-contrast dark-mode Windows cart interface wired to the Rust engine.

**Deliverables:**
- Oversized Timecode display + REC / PRE-ROLL / ARMED banner.
- 60fps Canvas Peak/RMS meter bridge (up to 64 channels).
- Per-track Arm / ISO-Mix / Solo / Mute / Name + Track Templates.
- Scene / Take / Roll auto-increment bar + one-tap False Take / Wild Track / Circle Take buttons.
- Post-record Take Browser + in-place BWF/iXML Metadata Editor + Drive Mirroring status bar.
- Keyboard-first hotkeys + 44×44px touchscreen-friendly targets.

**Acceptance Criteria:**
- [ ] `npm run build` and TypeScript type-check pass cleanly in `apps/desktop`.
- [ ] Desktop UI connects to the Virtual Test Signal backend for full interactive demo & verification.

---

### Milestone 6: Windows Packaging, ASIO Verification & Open-Source Release Prep

**Goal:** Windows x64 installer (`.msi` / `.exe`), CI build matrix (Linux + Windows), and documentation for contributors.

**Deliverables:**
- CI workflow building Linux tests + Windows x64 Tauri bundle.
- `CONTRIBUTING.md`, ASIO SDK build guide, and user cart quick-start guide.
- Verification checklist on real Windows ASIO hardware (Dante Virtual Soundcard / RME / Sound Devices).
