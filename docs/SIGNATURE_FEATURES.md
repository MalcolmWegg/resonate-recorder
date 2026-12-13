# SIGNATURE_FEATURES.md — Resonate Recorder Differentiators (Milestone 7)

All 5 signature features run strictly **off the real-time audio thread** (background worker threads / async network pollers) so capture reliability is never compromised.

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
