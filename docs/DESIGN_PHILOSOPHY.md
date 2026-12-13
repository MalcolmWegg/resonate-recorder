# DESIGN_PHILOSOPHY.md — The Resonate Recorder Constitution

Every architectural, UX, visual, and error-handling decision in **Resonate Recorder** MUST obey these 6 non-negotiable design laws. When two options conflict, this document is the tie-breaker.

---

## 1. Calm Hardware Deck + Progressive Disclosure
The main cart screen at 5:30 AM MUST feel calm, uncluttered, and immediately legible under stress. Deep power tools (I/O Patchbay, Dugan Automixer, Show Playback, Thumper, Spectrum/Spectrogram, Conform, DPC ETW Diagnostics, Sides) live in clean tabs, drawers, or pop-out windows—never crowding the primary recording deck.

## 2. Precision Broadcast / Hardware Instrument Physicality
Design like a **Sound Devices Scorpio / Tektronix broadcast monitor**, never like a consumer SaaS web app:
- Matte obsidian/charcoal surfaces with crisp 1px borders and high-contrast monospace numerals.
- **Zero bouncy/spring animations** — instant, deterministic `< 16 ms` state snaps.
- **Color is strictly reserved for meaning:** Crimson = `REC` / Clip, Green = `TC LOCKED` / Healthy, Amber = `PRE-ROLL` / Warning / `UNSYNCED ASRC`, and Track Group Colors for rapid 64+ channel scanning.

## 3. The Quiet-on-Set Rule
- **NEVER** emit unsolicited audio beeps, chimes, or OS error sounds out of speakers (visual status banners only; any optional confirmation chime MUST be opt-in and routed strictly to headphones).
- **NEVER** pop up a blocking modal dialog (`OK / Cancel`) while recording is active. Alerts while rolling are non-blocking, high-contrast banners.

## 4. 30-Second First Roll
A mixer on a fresh rental laptop MUST be able to launch Resonate Recorder, pick an audio interface and destination folder, and hit Record in **under 30 seconds** with battle-tested film defaults (`48 kHz / 24-bit Poly BWF`, `-20 dBFS` ref, `5 s` pre-roll, `{PROJECT}/{ROLL}/{SCENE}_{TAKE}.WAV`)—zero mandatory wizard or manual required.

## 5. Capture Always Wins
Audio capture and disk integrity outrank *everything*. If any secondary subsystem fails (Whisper transcription, Sides PDF parsing, RF telemetry polling, LAN Web Companion, Sound Report PDF, or even the Tauri UI itself), it MUST degrade silently to a non-blocking warning badge and **NEVER** stall, drop samples, or interrupt recording.

## 6. Open Data, Zero Lock-In (MIT From Day One)
Everything is transparent and community-extensible: human-readable `project.json`, standard SQLite Take Log (WAL mode), append-only `audit.jsonl`, spec-compliant BWF/RF64/iXML/ALE/MHL outputs, and a clean documented HTTP/WebSocket/OSC API.
