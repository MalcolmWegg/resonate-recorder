# ARCHITECTURE_MODULARITY.md — Component Decomposition & Anti-Monolith Contract

To prevent monolithic "God files" during autonomous overnight builds, **Resonate Recorder** enforces strict modular decomposition across both Rust and TypeScript.

---

## 1. Hard File-Size & Responsibility Budgets (CI-Enforced)

Every commit MUST pass `./scripts/check-modularity.sh`:
- **Rust files (`crates/**/*.rs`):** Target `<= 300` lines; **hard ceiling `450` lines**.
  - `lib.rs` MUST stay a thin module declaration & public re-export façade (`<= 80` lines).
  - Integration tests live in `crates/<crate>/tests/*.rs`, never bloating implementation files.
- **TypeScript / React files (`apps/desktop/src/**/*.{ts,tsx}`):** Target `<= 200` lines; **hard ceiling `300` lines**.
  - Strictly **one React component per file**.
  - Zero direct `invoke()` / Tauri IPC calls inside JSX components (all IPC goes through `src/ipc/` and `src/stores/`).
  - 60fps Canvas meters MUST be isolated in `CanvasMeter.tsx` using refs/requestAnimationFrame so React never re-renders the track table at 60Hz.

---

## 2. Rust Crate Module Map (No Monolithic Files)

Each crate MUST split responsibilities into small, single-purpose submodules:

- **`crates/rr-bwf/src/`**: `lib.rs`, `error.rs`, `riff.rs`, `rf64.rs`, `bext.rs`, `ixml.rs`, `cue.rs`, `writer.rs`, `reader.rs`, `retag.rs`, `crash_recovery.rs`
- **`crates/rr-timecode/src/`**: `lib.rs`, `types.rs`, `framerate.rs`, `ltc_synth.rs`, `ltc_decode.rs`, `tod.rs`, `mtc.rs`, `ble.rs`, `auto_roll.rs`, `drift.rs`
- **`crates/rr-core/src/`**: `lib.rs`, `bitset.rs`, `backend.rs`, `virtual_backend.rs`, `wasapi.rs`, `asio.rs`, `ring_buffer.rs`, `metering.rs`, `monitor_matrix.rs`, `patchbay.rs`, `asrc.rs`, `tone_gen.rs`
- **`crates/rr-storage/src/`**: `lib.rs`, `mirror.rs`, `writer_thread.rs`, `template.rs`, `health.rs`, `checksum.rs`, `mhl.rs`, `catchup.rs`, `project_db.rs`, `snapshots.rs`, `conform.rs`
- **`crates/rr-reports/src/`**: `lib.rs`, `model.rs`, `pdf.rs`, `csv.rs`, `ale.rs`
- **`crates/rr-control/src/`**: `lib.rs`, `midi.rs`, `osc.rs`, `http_api.rs`, `ws.rs`, `hotkeys.rs`, `web_companion.rs`
- **`crates/rr-diagnostics/src/`**: `lib.rs`, `jitter.rs`, `preflight.rs`, `etw_dpc.rs`, `set_mode.rs`
- **`crates/rr-daemon/src/`**: `lib.rs`, `ipc.rs`, `protocol.rs`, `state.rs`, `watchdog.rs`, `main.rs`
- **`crates/rr-playback/src/`**: `lib.rs`, `take_player.rs`, `show_engine.rs`, `markers.rs`, `varispeed.rs`, `sample_pad.rs`, `playlist.rs`

---

## 3. Desktop UI Component Map (`apps/desktop/src/`)

```text
apps/desktop/src/
├── ipc/
│   ├── daemonClient.ts          # Tauri IPC / event bridge
│   ├── commands.ts              # Typed command wrappers
│   └── types.ts                 # Shared DTOs matching rr-daemon protocol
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
