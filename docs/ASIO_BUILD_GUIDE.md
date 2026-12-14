# ASIO Build & Driver Architecture Guide (`rr-core`)

Resonate Recorder is **MIT-licensed from day one** and compiles cleanly on Linux and Windows **without any proprietary Steinberg ASIO SDK headers**. This guide explains both the default MIT-clean driver path and optional Steinberg ASIO SDK integration (`--features asio`).

---

## 1. Zero-Proprietary Default Build (Recommended)

Out of the box, `cargo build --release` builds with:
1. **Virtual Test Signal Backend (`virtual-backend`, default):** Deterministic 64-channel sine, pink noise, and SMPTE LTC generator for hardware-free CI and Offline Prep Mode (Q58).
2. **Windows WASAPI Backend (`rr-core::wasapi`):** Native Windows Audio Session API (Shared & Exclusive mode) with zero third-party SDK dependencies, ideal for laptop headphone monitoring, USB interfaces, and fallback operation.
3. **MIT-Clean Windows ASIO Discovery (`rr-core::asio`):** Enumerates installed Windows ASIO drivers directly from the Windows Registry (`HKLM\SOFTWARE\ASIO`) via clean-room COM CLSID discovery — zero Steinberg SDK headers required in the repository.

---

## 2. Optional Steinberg ASIO SDK Build (`--features asio`)

If you are building locally on Windows and want to link against the official **Steinberg ASIO SDK 2.3+** (which carries Steinberg's proprietary redistribution license and therefore **MUST NEVER** be committed to this repository):

1. Download the official Steinberg ASIO SDK directly from Steinberg's developer portal and accept Steinberg's license terms.
2. Extract it to a local folder outside git tracking (note: `asio-sdk/` and `ASIOSDK*/` are explicitly listed in `.gitignore`), e.g.:
   ```powershell
   $env:ASIO_SDK_DIR = "C:\SDKs\ASIOSDK2.3.3"
   ```
3. Build with the `asio` feature enabled:
   ```powershell
   cargo test -p rr-core --features asio
   cargo build --release -p rr-daemon --features rr-core/asio
   ```
4. Verify no proprietary headers are tracked by Git:
   ```powershell
   git status
   ```

> **Licensing Notice:** Public CI builds and MIT releases ship without Steinberg SDK headers. If you distribute custom binaries compiled against the Steinberg ASIO SDK, you are solely responsible for complying with Steinberg's ASIO SDK License Agreement.

---

## 3. Dual-ASIO Worker (`rr-asio-worker`) & Dante Virtual Soundcard (DVS)

Windows COM limits a single process to loading one active ASIO driver at a time. To support real production carts running **64ch Dante Virtual Soundcard (DVS) ASIO + 32ch USB Mixing Console ASIO simultaneously**:

- The primary ASIO interface runs in `rr-daemon` and establishes the master sample clock.
- Each secondary ASIO driver runs in an isolated subprocess communicating planar `f32` audio over a lock-free Windows named shared-memory ring (`AsioSharedRingHeader`, magic `"RRASIO01"`, fixed 56-byte wire header in `crates/rr-core/src/asio.rs`) with software ASRC (`rr-core::asrc`) when external word clock is absent.
- **3-Mode DVS Headphone Monitoring:**
  1. Dedicated WASAPI headphone out (laptop jack / USB DAC) while capturing ASIO.
  2. Bidirectional DVS ASIO Output Ch 1–2 straight to console Cue return / Dante headphone amp (~2–4 ms, single clock domain).
  3. Built-in software Headphone Monitor Matrix with Exclusive/Additive Solo, PFL, `-1.0 dBFS` Mix safety limiter (Q47), and hard-blocked `PL` IFB routing (Q62).

---

## 4. Recommended On-Set ASIO Buffer & Clock Settings

| Interface / Scenario | Sample Rate | Recommended Buffer | Notes |
| :--- | :--- | :--- | :--- |
| Dante Virtual Soundcard (64ch) | 48 kHz | 512 samples (10.6 ms) | Lock DVS + Console to single PTPv1/v2 Grandmaster; watch `SAMPLE RATE MISMATCH` banner (Q10). |
| RME Babyface / Digiface / Fireface | 48 kHz / 96 kHz | 128–256 samples | Enable Set Mode (`timeBeginPeriod(1)` + MMCSS + Core-0 avoidance). |
| Sound Devices Scorpio / 8-Series USB | 48 kHz | 256–512 samples | Use dedicated USB root controller; disable USB Selective Suspend. |
| High-DPC Rental Laptop (`p99 > 1 ms`) | 48 kHz | 512–1024 samples | Follow `rr-diagnostics` ASIO Buffer Advisor and ETW DPC offender remediation hints. |
