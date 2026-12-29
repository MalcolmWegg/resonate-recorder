# PLAYBACK_AND_TOOLKIT.md — On-Set Playback Engine & WildTrax-Parity Power Features

This document specifies the **On-Set Production Playback Engine (`rr-playback`)** and the **WildTrax-parity workflow & toolkit extensions** for Resonate Recorder.

> **This is the plan, not a description of the app.** Playback runs in the desktop app (`src-tauri/src/playback_bridge.rs`,
> `play_out.rs`, `songs.rs`, and `src/ipc/showPlayer.ts`); `rr-playback` finds the tempo and draws the spectrum. Not in the app: timecode out that follows a song,
> named markers and song sections found by themselves, placing files by
> timecode, joining split takes, Bluetooth timecode, channel names from Dante, the clip and peak finder, sweeps and pink noise.

---

## 1. Dual Playback Architecture & Safety Interlock

Playback is strictly split into two distinct engines with clear interlocks:

1. **Take Review Player (Confidence Check):**
   - Plays back any recorded multi-track BWF take from the Take Browser / Library with waveform scrub and per-channel Mix/ISO soloing.
   - **Hard Interlock:** Immediately aborts/yields if Record or Auto-Roll triggers.
2. **Show / Cue Playback Engine (`rr-playback`):**
   - Designed for music videos, choreography, lip-sync, and live cue playback.
   - **Simultaneous Playback + Record:** Explicitly supports playing stereo/multitrack backing tracks, click tracks, and earwig cues while simultaneously recording live dialogue/vocal ISOs.
   - **Frame-Accurate LTC Out:** Generates real-time SMPTE LTC locked to playback position on a dedicated output channel to feed camera/smart slate.

---

## 2. Multi-Bus Playback Output Patchbay
Route playback stems and utility signals independently to any ASIO/WASAPI output channels:
- **Bus A — On-Set PA Speaker:** Clean music/cue mix (never click unless explicitly routed).
- **Bus B — Actor Earwig / IFB:** Cue mix + optional click/count-in beeps.
- **Bus C — LTC Timecode Out:** Frame-accurate SMPTE LTC synced to cue timeline (including varispeed rate adjustment).
- **Bus D — Video Village / Headphone Monitor:** Reference mix for director/mixer.

---

## 3. Show Playback Transport Tools
- **Named Cue Markers:** Define named markers (`Intro`, `Verse 1`, `Chorus`, etc.) with 1-tap jump buttons and keyboard/MIDI/Stream Deck hotkeys.
- **Keys 1-9 (PLAYBACK screen):** an empty number sets a cue point at the playhead, a set one plays from there, `Shift` + number clears it. RECORDED TAKES has nine per take, SHOW CUES nine per song (also while recording; the song is chosen with the up and down arrows). They are kept on this computer and not written to the audio file; a song is known by its file name and length. `0` stops. `K` play/stop, `J`/`L` 5 s, arrows 1 s and the list, `Home`, `A` A-B loop, `B` tap BPM. `Space` always records. No key works while typing, behind an open window or when the cart is locked.
- **Pre-Roll & Count-In:** Configurable jump-before-marker pre-roll (e.g., `2–4 s` or bar-aligned) + optional audible 4-beep count-in routed selectively to PA and/or Earwig.
- **A–B Loop, Smooth Fades & Panic Cut:** Seamless A–B loop regions, configurable Fade-In / Fade-Out curves, and an instant **Panic Cut** button (`Esc` / hotkey / foot pedal) that mutes PA immediately without stopping live recording.
- **Varispeed Playback:** High-quality varispeed (`25%`–`200%`, e.g., `50%` half-speed / `200%` double-speed for 48fps/120fps slow-mo shoots) with synchronized LTC output adjustment.
- **Sample Pad & Sequential Playlist:**
  - **Sample Pad:** Grid of instant one-tap WAV cue pads with per-pad fade-in/out, loop toggle, solo, and color coding.
  - **Review Playlist:** Ordered playback queue with custom titles/colors for client/director review sessions.

---

## 4. WildTrax-Parity Workflow & Toolkit Extensions

### 4.1 High-Channel Scaling & Routing (`rr-core`)
- **Dynamic Track Bitsets (up to 512 Tracks):** Replace fixed 64-bit masks with dynamic bitsets (`[u64; 8]`) so the engine scales seamlessly from 2 to 256–512 tracks without architectural changes.
- **Dante Auto-Channel-Name Discovery:** Automatically query/read channel labels from Dante network devices where available.
- **Diagonal Quick-Patch:** `Alt+Click` in the visual I/O Patchbay patches an entire diagonal (`1→1, 2→2, ...`) in one click.

### 4.2 Metadata, Snapshots & Conform (`rr-bwf` / `rr-storage`)
- **Batch Metadata Editing + Custom Note Banks:** Edit Scene/Roll/Circled/Notes across multiple selected takes at once (in-place BWF/iXML re-tag), plus 1-tap reusable Note Banks (`"Plane overhead"`, `"HVAC hum"`, `"Clothing rustle"`, `"Generator"`).
- **Snapshots + Recall Safe:** Save/recall partial session snapshots (Cast A / Cast B / Unit 2: track names, arm, inputs, trims, faders and sends) while **Recall Safe** protects live settings from accidental overwrite. Scene and roll are left out on purpose: an old snapshot must not bring back a wrong slate.
- **Timeline / Conform Utility ("Place by Timecode"):** Non-destructively align and merge external body-pack ISOs (e.g., Tentacle Track E, Zoom F2, Zaxcom) with cart poly files by BEXT `TimeReference`, stitch auto-split segments, or split poly → mono before delivery.

### 4.3 Timecode, Toolkit & Cart UI (`rr-timecode` / `apps/desktop`)
- **Bluetooth Timecode:** Receive wireless timecode over BLE from **Tentacle Sync** and **Ambient LockitBT** devices (Windows BLE backend behind a clean trait).
- **Audio Toolkit Panels:** Real-time **Spectrum Analyzer** (live input or playback hum/RF troubleshooting), **Channel-by-Channel Clip/Peak Finder** across recorded takes, and **Signal/LTC Generator** (1 kHz `-20 dBFS` tone, sine sweeps, pink noise, SMPTE LTC).
- **Advanced Cart UI Controls:** Track Pinning (pin Mix/Booms to top), Drag-and-Drop Track Reorder, List vs. Grid meter view, Modular Layout Presets saved per project, and **PIN-Locked Guest Mode** (lock config while allowing 2nd operator/A2 to roll transport). *Today the lock has no PIN: it stops accidental changes, not people (Q-20261223-06).*

---

## 5. Advanced Show Playback Upgrades (Thumper, BPM Grid & Word-Jump Transcription)
- **Built-In Thumper Generator (Dedicated Bus E — THUMPER):** Synthesize a clean, configurable sub-bass beat pulse (`35–60 Hz` sine/thump envelope, adjustable frequency & decay) locked sample-accurately to the song's BPM grid and routed to a dedicated **Thumper Output Bus** for silent-dialogue dance scenes (easily high-passed out of boom/lav mics in post).
- **Auto-BPM Detection + Tap Tempo + Visible BPM Beat Grid:**
  - Automatically detect song BPM and downbeat phase on file load.
  - Provide a tactile **`TAP BPM`** button + beat-grid nudge/downbeat-set control.
  - Overlay a crisp **BPM Beat & Bar Grid** directly on the Show Playback waveform (`Bar 1, 2, 3...` + beat subdivisions) so Cue Markers, A–B Loops, Pre-Roll (`2 bars` / `4 bars`), Click Track, and the **Thumper Generator** all snap and lock tightly to the grid.
- **Auto-Section Marking & Offline Word-Level Transcription (Jump-to-Word):**
  - Automatic song-structure/energy-change marker suggestions (`Intro`, `Verse`, `Chorus`, `Bridge`).
  - Optional offline word-level transcription (e.g., local `whisper.cpp` / ONNX Whisper running asynchronously on a background thread—never on the RT audio thread!) indexing lyric/dialogue words with exact timestamps so the operator can search or click **any word** to jump playback directly to that lyric/line (with configurable bar/second pre-roll).
