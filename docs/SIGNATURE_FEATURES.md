# SIGNATURE_FEATURES.md — Resonate Recorder Differentiators (Milestone 7)

All 5 signature features run strictly **off the real-time audio thread** (background worker threads / async network pollers) so capture reliability is never compromised.

> **This is the plan, not a description of the app.** The Mix Guardian (2) is called `TAKE CHECK` in the app. It reads the file, not the ring, and reports a mic with reversed polarity instead of phase cancellation, which two mics at different distances always have. RF is noticed as a dropout; squelch noise is not recognised. `SAVE LAST` (3) works from memory
> and from Always-Record, not from a scratch file of its own. A radio mic status exists for Shure and Sennheiser EW-DX (5).

1. **Offline Take Intelligence (`whisper.cpp` background worker):**
   - Automatically transcribes completed takes' Mix track offline (using the optional pre-downloaded Whisper model).
   - Full-text search in Take Browser: type any spoken word/phrase to jump straight to the exact Take and Timecode.
   - Optional per-take `.srt` / `.txt` transcript export for editors and Sound Reports.

2. **Real-Time Mix Guardian (On-Set Audio QC Radar):**
   - Silent non-RT DSP observer analyzing armed Mix & ISO ring taps for:
     - **RF / Wireless Dropouts & Squelch Hits**
     - **Wind Rumble / 60 Hz & 120 Hz HVAC Hum Spikes**
     - **Boom-vs-Lav Phase Cancellation (`Ø PHASE` warning)**
   - Drops non-destructive QC markers (exact TC + channel + severity) onto the take record so mixers catch issues at 2 AM before moving on.

3. **Time-Machine Rehearsal Buffer (Rolling SSD Scratch):**
   - Optional continuous 5–15 minute circular scratch recording to SSD while idle/armed.
   - 1-tap **`SAVE LAST 2 MIN`** (configurable 30s / 2m / 5m) converts the buffered rehearsal into a properly tagged BWF/iXML Wild/Rehearsal take without losing magic unscripted moments.

4. **1-Click Wrap & DIT Delivery Pack:**
   - Packages verified Poly/Mono BWF WAVs + branded PDF/CSV/Avid ALE Sound Reports + `.mhl`/`.sha256` DIT manifests + `.RPP` REAPER review session + `.srt` transcripts into a single `DELIVERY_{ROLL}/` folder with a `✓ 100% DIT VERIFIED` summary.

5. **Live Wireless RF & Transmitter Battery Overlay (`rr-control`):**
   - Modular receiver telemetry plugins (Shure Axient Digital / ShowLink, Sound Devices A20-Nexus, Wisycom, Lectrosonics) polling RF signal strength & TX battery over LAN/UDP.
   - Displays compact **RF bar + TX Battery %** directly on each mapped Lav track strip alongside the audio meter (alerts on low TX battery < 15% or RF dropout).

6. **Zero-Latency Dugan-Style Automixer (Optional Software Mix Bus — `rr-core`):**
   - Lock-free, zero-alloc gain-sharing automixer running strictly on the optional internal software Mix L/R bus (ISO tracks remain 100% untouched pre-fader), with per-channel automix enable/weight for clean 8–12 lav doc/reality/panel mixes.

7. **Cart Battery / UPS Power Watchdog (`rr-diagnostics`):**
   - Live Windows ACPI/UPS battery `%` and AC-loss status pill in the top bar.
   - On AC power loss or battery `< 15%`, automatically tightens BWF/RF64 header flush interval to `1 s`, flashes a high-priority power alarm, and cleanly finalizes any rolling take before critical OS hibernation/shutdown.

8. **Push-to-Talk Voice Slate Mic & Sync Beep (`rr-core`):**
   - Assignable cart slate mic input with a Push-to-Talk **`SLATE`** trigger (hotkey / foot pedal / Stream Deck) routing to Mix & Video Village while dimming headphones, plus optional 1-frame sync beep for tail-slates / non-TC cameras.

9. **Final Draft (`.fdx`) / Sides PDF / Call-Sheet Import & Color-Matched Sides Auto-Follow:**
   - Drop a `.fdx` script, Sides PDF, or Call-Sheet CSV to auto-populate the day's Scene list and Character/Actor Lav track names.
   - **Sides Auto-Follow Panel:** Automatically jumps to the active Scene's dialogue sides and **color-highlights each character's lines in their mapped Lav track color** (with optional live auto-scroll tracking active dialogue via the background `whisper.cpp` worker) so the mixer and boom op always see who speaks next.

---
**SPEC STATUS: FROZEN FOR IMPLEMENTATION (Milestones 1–7 + Continuous Hardening).**
