# MIXER_JUDGMENT.md — Production Sound Mixer Behavioral Contract

This document captures Malcolm's explicit on-set production sound judgment from deep spec review. Every crate and UI component MUST honor these exact behaviors—never guess or substitute generic DAW conventions.

---

## 1. Recording Defaults & Mix/ISO Architecture
- **Default Format:** `48 kHz / 24-bit PCM` **Polyphonic BWF WAV** out of the box (with `32-bit float`, `Monophonic ISO`, and `96/192 kHz` selectable per project).
- **Mix vs. ISO Tracks:** Support **BOTH** workflows:
  1. **Hardware-fed Mix channels (default):** e.g., Ch 1–2 fed from cart mixer/Dante (`Mix L/R`), Ch 3+ fed as ISOs—tagged `MIX` vs `ISO` in iXML `<TRACK_LIST>` and `bext.Description`.
  2. **Optional Internal Software Mix Bus:** Allow enabling an internal stereo Mix L/R bus generated from live ISO inputs and printed directly to assigned Mix tracks.
- **Default Path & Filename Template:** `{PROJECT}/{ROLL}/{SCENE}_{TAKE}.WAV` (e.g., `MyFilm/S001/12A_T03.WAV`). Monophonic mode appends `_T{CH:02}`. Collisions auto-suffix `_01`, `_02` (never overwrite).

---

## 2. Live-Roll Safety, Mirroring & Disaster Recovery
- **Backup Drive Failure Mid-Take:** **NEVER stop a live recording** if the Backup drive disconnects or throws a write error while Primary is healthy. Immediately flash a loud amber/red Backup Drive alarm banner, continue recording cleanly to Primary, and provide a **1-click "Catch-Up Sync"** action to mirror missing/incomplete takes once Backup reconnects.
- **Live-Roll UI Locks (while `RECORDING` is active):**
  - **LOCKED:** Sample rate, bit depth, primary/backup drive paths, and **track Arm/Disarm** (prevent accidental mid-take disarm).
  - **EDITABLE LIVE:** Scene, Take, Circle Take, Wild Track, Notes, Track Names, and Headphone Monitor Solo/PFL/Mute.

---

## 3. Slate, Wild Track & False Take Workflows
- **Alphanumeric Slate Controls:** Support standard film slates (`12`, `12A`, `12B`, `12AA`) with 1-tap **`+Letter`** (`12A → 12B`) and **`+Number`** (`12B → 13`) buttons that automatically reset `Take = 1`, PLUS optional **Shot List / Script CSV import**.
- **Wild Track:** Tag `WILD_TRACK=TRUE` in iXML, suffix the filename (e.g., `12A_WILD_T01.WAV`), and **do NOT advance the main Scene's Take counter**.
- **False Take:** Never delete audio. Tag `FALSE_TAKE=TRUE` in iXML (in-place), move the file to `{PROJECT}/{ROLL}/FalseTakes/` (mirrored on both drives), and **decrement the Take counter back by 1** (minimum `1`). *Desktop app today: tagged and counted back, not moved (Q-20261223-03).*

---

## 4. Timecode, LTC & Pre-Roll Precision
- **LTC Input Channel Safety:** When an audio input channel is assigned as the **LTC Timecode source**, automatically **exclude it from recording AND mute it from the headphone monitor mix** (no screeching LTC in ears), with an optional explicit override to record it as an Aux track.
- **Pre-Roll Timestamping (`TimeReference` + Cue Marker):** Stamp BEXT `TimeReference` with the **exact timecode of the first pre-roll sample** (TC at Record press minus pre-roll duration) so NLE auto-sync is frame-accurate, AND write a standard WAV `cue ` chunk marker at the exact sample offset where Record was pressed. *Desktop app today: timecode yes, marker not yet (Q-20261223-04).*

---

## 5. 4-Way Post-Production Compatibility (NLE / DAW Matrix)
Every recorded Poly/Mono BWF file MUST be 100% compatible with:
1. **DaVinci Resolve**
2. **Avid Media Composer** (BWF/iXML + Avid ALE export)
3. **Adobe Premiere Pro**
4. **Pro Tools** (track names, iXML roles, circled takes)

**Mandatory Dual Metadata Tagging:** Write BOTH:
- Full **iXML 2.10** (`PROJECT`, `SCENE`, `TAKE`, `TAPE`, `CIRCLED`, `WILD_TRACK`, `FALSE_TAKE`, `NOTE`, `FILE_UID`, `UBITS`, `SPEED`, `TRACK_LIST` with `FUNCTION` = `MIX`/`ISO`), AND
- Sound Devices-compatible **`bext.Description`** key-value lines (`sPROJECT=...`, `sSCENE=...`, `sTAKE=...`, `sTAPE=...`, `sCIRCLED=...`, `sTRK1=...`, `sNOTE=...`) so legacy and modern NLEs/DAWs all read track names and slate metadata identically.

---

## 6. Cart Playback, Meters & LAN Web Companion
- **Built-In Take Playback (Confidence Check):** Click any take in the Take Browser for instant playback to headphones/output with **Mix/ISO track soloing and scrub bar**. **CRITICAL:** Playback MUST immediately abort/yield if Record or Auto-Roll triggers.
- **Meter Ballistics:** `-20 dBFS` reference, 60fps Canvas meters, `2s` Peak Hold, red clip latch (`> -0.5 dBFS`, clearable via click/hotkey), yellow warning (`-12` to `-3 dBFS`), green below `-12 dBFS`.
- **LAN Web Companion (`rr-control`):** Serve a lightweight mobile/tablet web UI from the local HTTP/WebSocket server with:
  - **Read-Only Monitor Mode** (for Boom Op / Script Supervisor: live TC, REC banner, Scene/Take/Notes).
  - **PIN-Protected Mixer Mode** (for Mixer on iPad/phone: live metadata edits, Circle/Wild/False tags, transport control).

---

## 7. Patchbay, Multi-Device Capture & Calibration Tone
- **Arbitrary Input → Track Patchbay:** Any physical/virtual input channel can be patched to any logical recording track (`Track 1..64`).
- **Contiguous Armed Poly WAV Packing:** When tracks are disarmed, Polyphonic WAVs pack **ONLY armed tracks contiguously** (Sound Devices / Boom Recorder standard) and record each track's logical channel index, interleave index, track name, and `MIX`/`ISO` function in iXML `<TRACK_LIST>` and `bext.Description`.
- **Separate Headphone Monitor Output:** Allow routing the low-latency Headphone Monitor Matrix to an independent **WASAPI output device** (e.g., laptop headphone jack or USB DAC) while capturing from an ASIO driver (critical for Dante Virtual Soundcard rigs).
- **Multi-Device Aggregate Capture:** Support capturing from multiple Windows sound cards simultaneously:
  - One **Primary Master Device** (ASIO or WASAPI) sets the master sample clock.
  - Secondary capture device(s) (WASAPI, or additional ASIO via isolated capture worker) patch into the same track pool.
  - Hardware-clocked devices (Wordclock/AES/Dante) align directly; unsynced devices use transparent **ASRC drift compensation** (e.g., `rubato`) with a live UI indicator (`CLOCK LOCKED` vs `ASRC ±ppm`).
  - *Desktop app today: one input device at a time. Outputs may be another device.*
- **Reference Tone Generator:** Built-in `1 kHz @ -20 dBFS` sine calibration tone, routable to armed Mix/ISO tracks and headphone monitor for head-of-roll camera/post alignment.

---

## 8. Portable Project State (5-Second Spare-Laptop Swap) & Cart Multi-Monitor
- **Portable Drive-Resident State:** Store `project.json`, reusable Track Templates, and the **SQLite Take Log database** directly inside BOTH the Primary and Backup project folders (kept in sync atomically). If the cart laptop dies on set, plugging either SSD into a spare Windows laptop resumes the exact Shoot Day, Roll, Scene/Take counter, Track Names, and Take Log within seconds.
- **Track Color Groups:** Built-in visual color groups across 64 channels (e.g., `Mix = Gold`, `Boom = Green`, `Lav = Cyan`, `Plant = Purple`, customizable) for instant high-stress scanning.
- **Single-Screen & Multi-Monitor Pop-Outs:** Default single-window all-in-one cart layout optimized for 13–15" laptops/tablets, PLUS detachable **pop-out windows** (Take Browser, Sound Report, Oversized Timecode) for dual-screen cart rigs.

---

## 9. Windows Packaging & Offline Model Distribution
- **Dual Windows Distribution:** Ship BOTH a standard Windows `.msi` installer AND a **zero-install Portable `.zip`** (config/cache stored beside the `.exe` when a `portable.flag` file is present, so a mixer can run straight off a USB stick on any rental cart laptop).
- **Lightweight Installer + Optional Offline Whisper Model:** Keep the base app small (~20 MB) and offer a 1-click "Download Offline Transcription Model" (`tiny.en` / `base.en` / `small.en`) in Settings, cached locally for 100% offline on-set word-jump transcription.
