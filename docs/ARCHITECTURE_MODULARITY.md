# ARCHITECTURE_MODULARITY.md — Component Decomposition & Anti-Monolith Contract

To prevent monolithic "God files" during autonomous overnight builds, **Resonate Recorder** enforces strict modular decomposition across both Rust and TypeScript.

---

## 1. Hard File-Size & Responsibility Budgets (CI-Enforced)

Every commit MUST pass `./scripts/check-modularity.sh`:
- **Rust files (`crates/**/*.rs` and `apps/desktop/src-tauri/src/**/*.rs`):** Target `<= 300` lines; **hard ceiling `450` lines**.
  - `lib.rs` MUST stay a thin module declaration & public re-export façade (`<= 80` lines).
  - Integration tests live in `crates/<crate>/tests/*.rs`, never bloating implementation files. Unit tests of the app are in `*_tests.rs` beside the file they test and do not count.
- **TypeScript / React files (`apps/desktop/src/**/*.{ts,tsx}`):** Target `<= 200` lines; **hard ceiling `300` lines**.
  - Strictly **one React component per file**.
  - Zero direct `invoke()` / Tauri IPC calls inside JSX components (all IPC goes through `src/ipc/` and `src/stores/`).
  - 60fps Canvas meters MUST be isolated in `CanvasMeter.tsx` using refs/requestAnimationFrame so React never re-renders the track table at 60Hz.

---

## 2. Rust Crate Module Map (No Monolithic Files)

Each crate MUST split responsibilities into small, single-purpose submodules:

- **`crates/rr-bwf/src/`** (WAV and RF64 files, metadata, repair): `atomic_io.rs`, `background_sync.rs`, `bext.rs`, `crash_recovery.rs`, `cue.rs`, `error.rs`, `header.rs`, `ixml.rs`, `ixml_parser.rs`, `mono_writer.rs`, `reader.rs`, `reader_parse.rs`, `retag.rs`, `rf64.rs`, `riff.rs`, `samples.rs`, `sanitize.rs`, `sound_devices.rs`, `writer.rs`, `writer_config.rs`
- **`crates/rr-timecode/src/`** (LTC, time of day, auto-roll): `auto_roll.rs`, `error.rs`, `framerate.rs`, `ltc_decode.rs`, `ltc_frame.rs`, `ltc_synth.rs`, `tod.rs`, `types.rs`, `user_bits.rs`
- **`crates/rr-core/src/`** (automixer, mix filters, limiter, tone): `dugan.rs`, `error.rs`, `metering.rs`, `mix_dsp.rs`, `tone_gen.rs`
- **`crates/rr-storage/src/`** (take list, copies, checksums, speech models): `catchup.rs`, `checksum.rs`, `conform.rs`, `error.rs`, `health.rs`, `live_follow_pack.rs`, `mhl.rs`, `portable.rs`, `project_db.rs`, `read_back.rs`, `template.rs`, `whisper_catalog.rs`, `whisper_models.rs`
- **`crates/rr-reports/src/`** (sound reports): `ale.rs`, `csv.rs`, `error.rs`, `model.rs`, `pdf.rs`, `pdf_writer.rs`, `rpp.rs`
- **`crates/rr-control/src/`** (companion page, OSC, MIDI, console, radio mics): `auth.rs`, `command.rs`, `companion/`, `console_key.rs`, `console_signals.rs`, `console_values.rs`, `error.rs`, `gpio_serial.rs`, `http_api.rs`, `http_routes.rs`, `mackie.rs`, `midi.rs`, `mixing_station.rs`, `osc.rs`, `radio.rs`, `remote_key.rs`, `sides_companion.rs`, `web_companion.rs`, `ws.rs`, `ws_client.rs`
- **`crates/rr-diagnostics/src/`** (computer checks, updates, power): `driver_advice.rs`, `error.rs`, `etw_dpc.rs`, `full_speed.rs`, `host_probe.rs`, `installer.rs`, `power_ups.rs`, `preflight.rs`, `releases.rs`, `semver.rs`, `set_mode.rs`, `updater.rs`
- **`crates/rr-intelligence/src/`** (sides, call sheets, transcripts): `callsheet.rs`, `error.rs`, `pdf_extract.rs`, `pdf_fonts.rs`, `pdf_layout.rs`, `pdf_layout_lines.rs`, `script_follow.rs`, `sides_blocks.rs`, `sides_clean.rs`, `sides_fdx.rs`, `sides_fountain.rs`, `sides_model.rs`, `sides_parser.rs`, `sides_text_dual.rs`, `transcript.rs`, `whisper_json.rs`
- **`crates/rr-playback/src/`** (tempo, spectrum and take check): `bpm_analysis.rs`, `clip_scan.rs`, `drop_watch.rs`, `error.rs`, `low_watch.rs`, `polarity.rs`, `spectrum.rs`, `take_check.rs`

The parts that belong to the running recorder are in `apps/desktop/src-tauri/src/`, in nine folders. A file with parts has them in a folder of its own name (`recorder_bridge.rs` and `recorder_bridge/`). The modules are private, so the compiler reports code nobody uses.

| Folder | What is in it |
| :--- | :--- |
| `audio/` | Sound devices in and out, meters, spectrum, monitor mix, talkback |
| `takes/` | REC and STOP, the writer thread of each drive, take list, Always-Record tape, rescue, take check |
| `drives/` | Free space, SD cards, third drive, handing over a roll, finding packs |
| `timecode/` | The clock, LTC and MIDI timecode in, auto-roll, user bits |
| `playback/` | Takes, songs, clicks and sounds to the outputs |
| `remote/` | Phone page, consoles, MIDI controllers, OSC, radio mics |
| `script/` | Sides, live follow, transcripts, reports |
| `system/` | Settings, error log, the second program for the windows, power |
| `cart/` | The engine that ties them together, its state for the screen, snapshots |

The way of the sound: `audio/audio_io/capture/callback.rs` (driver thread, never waits) → `capture/worker.rs` → `capture/sinks.rs` → `takes/drive_writer.rs` (one thread per drive) → `rr-bwf`.

---

## 3. Desktop UI Component Map (`apps/desktop/src/`)

```text
apps/desktop/src/
├── ipc/
│   ├── daemonClient.ts          # Tauri IPC / event bridge
│   ├── commands.ts              # Typed command wrappers
│   └── types.ts                 # Shared DTOs matching src-tauri/src/cart/types.rs
├── stores/
│   ├── transportStore.ts        # REC / STOP / PRE-ROLL / TC state
│   ├── slateStore.ts            # Scene / Take / Roll / Notes / Note Banks
│   ├── tracksStore.ts           # Armed / Solo / PFL / Mute / Names / Patchbay
│   ├── takesStore.ts            # Take Browser rows & inline metadata edits
│   ├── monitorStore.ts          # Headphone output, L-R/Solo/PFL, Dim
│   ├── diagnosticsStore.ts      # DPC jitter, drive health, Pre-Flight alerts
│   └── layoutStore.ts           # Modular panels, List/Grid, Guest Mode PIN
└── components/
    ├── top-bar/
    │   ├── TitleBar.tsx
    │   ├── DpcTelemetryPill.tsx
    │   └── DriveStatusPills.tsx
    ├── hero/
    │   ├── TimecodeDisplay.tsx
    │   └── RecStatusBanner.tsx
    ├── slate/
    │   ├── SlateBar.tsx
    │   ├── SceneStepper.tsx         # Big - / +A / +# buttons + click-to-open keypad
    │   ├── TakeStepper.tsx          # Big - / + buttons + click-to-open numpad
    │   ├── RollSelector.tsx
    │   ├── SlateKeypadModal.tsx     # Touch-friendly on-screen numpad & A-Z slate pad
    │   ├── TransportActions.tsx     # REC, STOP, FALSE TAKE, WILD, 1kHz TONE (no Circle btn)
    │   └── QuickNotesInput.tsx      # Inline notes + 1-tap Note Bank popover
    ├── meters/
    │   ├── TrackTable.tsx
    │   ├── TrackRow.tsx
    │   ├── CanvasMeter.tsx          # Isolated 60fps Canvas Peak/RMS meter
    │   └── MeterScaleHeader.tsx
    ├── takes/
    │   ├── TakeBrowserTable.tsx     # Full-width columnar metadata table
    │   ├── TakeRow.tsx              # Separate clickable Scene, Take, Roll, TC, Dur, Flags, Notes
    │   ├── InlineEditableCell.tsx   # Click cell -> inline edit or SlateKeypadModal
    │   └── TakePlaybackBar.tsx      # Confidence check play/scrub + Export Report button
    ├── monitor/
    │   └── HeadphoneMonitorPanel.tsx # Dedicated HP monitor panel (separate from Export!)
    ├── reports/
    │   └── SoundReportModal.tsx     # PDF / CSV / ALE preview & export
    └── playback/
        ├── ShowPlaybackPanel.tsx
        ├── CueMarkerBar.tsx
        └── SamplePadGrid.tsx
```

---

## 4. Refactoring Rule for Every Milestone
Before committing any milestone, the builder MUST:
1. Run `./scripts/check-modularity.sh`.
2. If any file approaches `> 250` lines (Rust) or `> 180` lines (TSX), split cohesive helpers/subcomponents into their own module *before* pushing.
