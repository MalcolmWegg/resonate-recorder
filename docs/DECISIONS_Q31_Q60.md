# DECISIONS_Q31_Q60.md — 3rd Backup, SD Cards, RF, Automix, Sides & Release Bar (Q31–Q60)

Every decision below is authoritative and overrides any generic default.

## 3rd Backup, SD Card Recording & Media Swapping (Q31–Q35)
- **Q31 (SD Card Write Mode):** Support **BOTH** per card slot: Live Mirroring (via 256 MB RAM stall-absorber queue) OR Post-Take Auto-Copy (copies + SHA-256 verifies right after `STOP`).
- **Q32 (DIT SD Handoff & Hot-Swap):** 1-tap **`SAFE EJECT FOR DIT`** button (finishes pending writes, generates Roll Sound Reports + `.mhl`/`.sha256`, flushes OS write cache, safely ejects); inserting a fresh card offers 1-tap `Initialize for Next Roll` or `Catch-Up Sync`.
- **Q33 (Safe SD Formatter & Benchmark):** Built-in Safe Removable Media Formatter (`exFAT`, `128 KB` allocation unit optimized for WAV) + sequential write benchmark, strictly restricted to removable drives with typed confirmation (impossible to touch `C:\` or Primary SSD).
- **Q34 (3rd Backup Scope):** Always a **100% identical full mirror** of Primary on the 3rd destination (WAVs + Reports + `.mhl`/`.sha256` + `project.json`).
- **Q35 (SD Card Full Mid-Day):** Never stop Primary; flash `SD CARD FULL — INSERT NEXT CARD`, auto-finalize Roll report + `.mhl` on the full card for DIT handoff, and seamlessly resume copying onto the newly inserted card.

## Multi-Drive Integrity, Read-Back Verification & SD Health (Q36–Q40)
- **Q36 (Background Copy During New REC):** Throttle background post-take copy to low I/O priority while rolling (Primary SSD + audio keep 100% priority) and resume full speed on `STOP`.
- **Q37 (Metadata Edit Propagation):** In-place BWF/iXML edits automatically propagate to **ALL** connected drives (Primary + Backup + 3rd), recompute SHA-256/`.mhl`, and queue pending sync for any temporarily disconnected drive.
- **Q38 (True Read-Back Verification):** Perform **true read-back SHA-256** off removable SD flash after `STOP` (catching silent SD write corruption like ShotPut Pro/Silverstack), with fast stream-hash on internal NVMe SSDs.
- **Q39 (Dynamic Remaining-Time Thresholds):** Display both GB and dynamic **`HH:MM left`** (computed from active armed channels & SR): Amber `< 60 min`, Crimson `< 15 min`.
- **Q40 (SD Insert Health Probe):** Automatically run a fast `2 MB` write + read-back + delete probe on every newly inserted SD card to catch write-protect tabs, fake capacity, or failing flash before rolling.

## Wireless RF Telemetry, Dante & External Hardware (Q41–Q45)
- **Q41 (Wireless RF Ecosystems):** Modular network telemetry plugins for **Shure Axient Digital / ULX-D**, **Sound Devices A20-Nexus / Astral**, **Wisycom**, **Lectrosonics**, and **Sennheiser EW-DX / Spectera**.
- **Q42 (Dante Name Sync):** Fill empty/default tracks only by default, with an explicit `Overwrite All Track Names from Dante` option (never clobber custom actor names).
- **Q43 (External Record Triggers):** Support **LTC Auto-Roll**, **OSC/HTTP** (Stream Deck / Bitfocus Companion), **MIDI MMC**, and **GPIO / Serial RS-232** contact closure.
- **Q44 (USB Foot Pedal Default):** 3-Pedal default: Left = `False Take`, Center = `Record/Stop`, Right = `Push-to-Talk Voice Slate` (fully remappable).
- **Q45 (MIDI / Mackie Control Feedback):** Full bidirectional feedback (motorized faders, REC/Solo/Mute LEDs, TC scribble strip).

## Dugan Automixer, Mix-Bus Limiter, Voice Slate & Metering (Q46–Q50)
- **Q46 (Dugan Controls):** Per-channel `AUTO / MANUAL / OFF` + Weight/Priority trim (`-12` to `+12 dB`) + subtle real-time Gain-Reduction bar on the optional software Mix bus (ISOs stay 100% raw!).
- **Q47 (Mix-Bus Safety Limiter):** Transparent true-peak safety limiter (`-1.0 dBFS` ceiling) on the optional software Mix L/R bus & Headphone out (toggleable, default ON; raw ISOs untouched).
- **Q48 (Voice Slate Routing):** Routes to **Mix L/R + Video Village + Headphones ONLY** by default (keeps actor ISOs 100% clean), with an optional `Print Slate to All Armed Tracks` toggle.
- **Q49 (1 kHz Tone Safety):** Bright pulsing purple `TONE ACTIVE (-20 dBFS)` banner + optional auto-off on `REC` start (with a `Hold Tone for Head-of-Roll` override toggle).
- **Q50 (Default Meter Tap):** **Pre-Fader Input Level** by default (exact digital level hitting ISO WAVs), with a global toggle to view Post-Fader Mix levels.

## Sides Auto-Follow, Boom Op Cues & Studio NDA Privacy (Q51–Q55)
- **Q51 (Dual Dialogue):** Render side-by-side in both actors' Lav colors and highlight **BOTH** tracks simultaneously as active/next speakers.
- **Q52 (Pinned Script Sound Cues):** Tap any line in Sides to pin a colored Sound/Boom Cue (`"Cue Boom 2"`, `"Door slam headroom"`), synced live between Mixer cart and Boom Op iPad.
- **Q53 (Whisper Language Models):** Default to fast English (`base.en`), with 1-click Settings download for Multilingual (`base` / `small`) on French/bilingual/international sets.
- **Q54 (Strict Studio NDA Mode):** Sides PDFs, parsed scripts, and Whisper transcripts live **ONLY** inside the removable project folder (zero leftovers in Windows AppData when ejected).
- **Q55 (Take Search Scope):** Search active Roll (`S001`) by default with a 1-tap `All Rolls` toggle.

## Quit Safety, Prep Mode, Portable Profiles & v1.0.0 Bar (Q56–Q60)
- **Q56 (Accidental Close While Rolling):** Block accidental `X` / `Alt+F4` / `Ctrl+Q` while `REC` is active with a non-blocking banner `RECORDING ACTIVE — STOP BEFORE CLOSING` (the recorder keeps rolling regardless).
- **Q57 (HiDPI & UI Scale):** Built-in `UI SCALE` selector (`85% / 100% / 115% / 130%`) + native Windows HiDPI scaling.
- **Q58 (Offline Prep Mode):** Open and prep full projects offline without audio hardware (Track Templates, Virtual I/O patch, Sides/Call Sheet import, Cast colors, Show Playback cues & BPM grid).
- **Q59 (Portable Cart Brain):** 1-click Export/Import all global settings (Hotkeys, MIDI/Foot-Pedal maps, Note Banks, Track Templates, Color Groups, UI Scale) as a single `resonate-profile.json`.
- **Q60 (Public `v1.0.0` Release Bar):** Hold public open-source `v1.0.0` until **every Milestone 1–7 feature** (including Sides Auto-Follow, Show Playback/Thumper, SD Safe Eject, DPC Watchdog, and RF Overlay) is complete and field-tested on real Windows hardware.

## Mixing Station, Slate vs. Private Line Comms & Cloud Auto-Upload (Q61–Q63)
- **Q61 (Mixing Station Universal Console Bridge — `rr-control`):** Connect to **Mixing Station's unified OSC + REST/WebSocket API** (unlocking 30+ consoles: X32/Wing, SQ/Avantis/dLive, Yamaha DM3/QL/CL, M32, Soundcraft, etc.) for:
  - Syncing Channel Names & Colors (fill-empty by default or explicit sync).
  - Controlling Console Preamp Gain / 48V Phantom / Trim / Mute directly from Resonate Recorder track strips.
  - Bidirectional triggers: Console User Buttons trigger `REC` / `STOP` / `FALSE TAKE`, and Resonate Recorder triggers Console `SLATE` / `PL` / Mute Groups.
- **Q62 (Separate `SLATE` vs. `PRIVATE LINE (PL)` Comms):**
  - **`SLATE` (PTT or Latch):** Routes mixer comms mic to Mix L/R + Video Village + Headphones (printed on Mix when rolling; dims HP).
  - **`PRIVATE LINE (PL)` (PTT or Latch):** Routes mixer comms mic **STRICTLY to Boom Op / A2 IFB bus ONLY** — **hard-blocked** at the audio routing layer from ever hitting any recorded track, Mix L/R, or Video Village. Both triggerable via hotkey, foot pedal, Stream Deck, or Mixing Station.
- **Q63 (Cloud Auto-Upload — Dropbox / Google Drive / S3 / SFTP):** Support **BOTH**:
  1. Zero-config local sync folder target (Dropbox / Google Drive / OneDrive desktop app).
  2. Built-in optional **`rclone`** background post-take uploader (MIT, supports Google Drive, Dropbox, OneDrive, Backblaze B2, S3, SFTP) with configurable **bandwidth cap**, **auto-pause/throttle while rolling**, resumable chunked uploads, and live `CLOUD: N/M UPLOADED ✓` status badge.
