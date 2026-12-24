# DECISIONS_Q1_Q30.md — Complete 30-Point Zero-Assumption Specification

Every decision below is authoritative and overrides any generic default.

## Recording Mechanics, Naming & Metadata (Q1–Q5)
- **Q1 (Take Padding):** 2-digit zero-padded (`T01`, `T02` ... `T99`, `T100`).
- **Q2 (Default Roll Naming):** Classic film Sound Roll numbering **`S001`, `S002`...** (with 1-tap New Roll, customizable per project).
- **Q3 (Auto-Increment Timing):** Increment immediately on **`STOP`** (next Take number is pre-armed; `False Take` decrements it back by 1).
- **Q4 (Mirror Format):** Identical WAV format on Primary & Backup (enables byte-for-byte SHA-256 verification); Poly→Mono split available in Delivery/Conform.
- **Q5 (Short Takes):** Keep every roll regardless of duration (never auto-delete audio; mixer uses False Take if unwanted).

## Timecode, Frame Rates & Hardware Sync (Q6–Q10)
- **Q6 (Default FPS & UBITS):** `23.976 fps` default; `UBITS` copied from incoming LTC (or `MMDDYY` shoot date when on internal ToD clock).
- **Q7 (Mid-Take LTC Loss):** Seamlessly free-run internal clock from the last valid LTC frame (never stop rolling), turn TC badge amber `LTC LOST — FREE-RUN`, and log in Sound Report.
- **Q8 (FPS Mismatch):** Loud amber `FPS MISMATCH` banner with 1-tap `Switch Project FPS` when idle (never silently change project FPS).
- **Q9 (Auto-Roll Pre-Roll):** Still prepend `5 s` pre-roll stamped at `TC_start - 5s`, with a WAV `cue ` marker at the exact TC-roll frame.
- **Q10 (Sample Rate Mismatch):** Attempt to set interface to project SR (`48 kHz`); if externally locked (e.g., Dante `96 kHz`), show crimson `SAMPLE RATE MISMATCH` banner before rolling with 1-tap `Adopt Interface SR`.

## Monitoring, Metering & Mixing Ergonomics (Q11–Q15)
- **Q11 (Solo / PFL Mode):** **Exclusive** by default (single tap switches immediately), with `Shift+Click` / toggle for Additive Solo + 1-tap `CLEAR SOLOS`.
- **Q12 (Stereo Linking):** Support Stereo Pair Linking on adjacent tracks (linked Arm, Solo, Mute, Trim, L/R Pan).
- **Q13 (Meter Scale):** Expanded upper-range broadcast scale (`-60` to `0 dBFS`, stretching `-24` to `0 dBFS` across ~60% of meter width).
- **Q14 (Clip Latch Clear):** Auto-clear all clip latches on each new `REC` start (plus manual click / `Alt+C` clear anytime).
- **Q15 (Armed-Only View):** 1-tap **`ARMED ONLY`** filter toggle hiding disarmed tracks for zero-scroll active metering.

## Show Playback, Thumper, BPM & Sides (Q16–Q20)
- **Q16 (Thumper Pulse):** **`50 Hz` sine burst with accented downbeat** (Beat 1 slightly louder/higher pitch than Beats 2–4), configurable 30–70 Hz & decay.
- **Q17 (Playback LTC Offset):** Per-song configurable LTC Start Offset (e.g., Song 1 = `01:00:00:00`, Song 2 = `02:00:00:00`).
- **Q18 (Count-In Default Routing):** Route 4-beep Count-In to **BOTH PA Speaker and Actor Earwig/IFB** by default (each individually toggleable).
- **Q19 (Sides Revision Colors):** Track & display Hollywood Revision Color pill (`White / Blue / Pink / Yellow / Green / Goldenrod`) + date in Sides header.
- **Q20 (Whisper Timing):** Post-take transcription ON by default (low-priority thread after `STOP`, zero CPU while rolling); Live Auto-Follow Whisper toggleable ON when Sides are open (auto-pauses if DPC jitter `> 1.0 ms`).

## Storage, Mirroring, Sound Reports & DIT Delivery (Q21–Q25)
- **Q21 (False Takes on Reports):** **Always include False Takes** on Sound Reports, visually grayed out / strikethrough.
- **Q22 (PDF Page Format):** **US Letter Landscape** default (`A4` and `Portrait` selectable).
- **Q23 (3rd Async Backup):** Optional 3rd asynchronous post-take destination (copies completed takes to NAS/SMB/sync folder in background after `STOP`).
- **Q24 (Drive Binding):** Bind Primary & Backup by **Windows Volume GUID + Volume Label** (survives drive-letter swaps; loud warning if wrong drive appears on letter).
- **Q25 (New Roll Action):** Clicking `New Roll` (`S001 -> S002`) auto-generates `S001` Sound Reports (`PDF+CSV+ALE`) + `.mhl`/`.sha256`, verifies `Primary == Backup`, creates `S002`, and preserves current Track Names/Templates.

## Control, Updates, Privacy, Startup & Exterior Mode (Q26–Q30)
- **Q26 (Hotkey Safety While Typing):** Bare `Space` disables automatically whenever any text field has focus; modifier/hardware triggers (`Ctrl+R`, `F9`, MIDI, Foot Pedal, Stream Deck) **always** work even while typing Notes.
- **Q27 (Updates):** Silent background check on startup when online showing a subtle non-blocking `Update Available` badge in Settings (**never** auto-download or auto-install). *Changed 2026-12-24:* `INSTALL UPDATE` downloads and installs after the user has confirmed it, never while recording.
- **Q28 (Telemetry & Privacy):** **100% zero telemetry, zero analytics, zero phone-home** — strictly offline-first.
- **Q29 (Day-2 Startup):** Auto-reopen last active Project/Roll/Track Template immediately (ready to roll in 2s), run silent Crash-Recovery & Pre-Flight check, with 1-click `Switch / New Project` in title bar.
- **Q30 (Outdoor Legibility):** 1-tap **`Sun / Exterior Mode`** toggle (ultra-high-contrast daylight theme with bold black monospace numerals & heavy borders for direct sunlight).
