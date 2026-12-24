# ASIO Build & Driver Architecture Guide (`rr-core`)

The published Windows installers contain ASIO. Everything else, and a plain `cargo build`, does without it and needs no Steinberg files.

---

## 1. Licence

Steinberg offers the ASIO SDK under its own licence **or under the GPLv3** (SDK 2.3.5, `LICENSE.txt`). The public build uses it under the **GPLv3**, which may be combined with our AGPLv3 (section 13 of both). So:

- The SDK is fetched when building and **never committed** (`asio-sdk/` and `ASIOSDK*/` are in `.gitignore`). The version, its address and its checksum are in `scripts/get-asio-sdk.ps1`; that is also where its source can be had.
- A build under our **commercial licence** must not contain it, unless Steinberg's own licence agreement has been signed.
- ASIO is a trademark and software of Steinberg Media Technologies GmbH.

---

## 2. Building With ASIO (`--features asio`, desktop app)

On Windows, with Visual Studio's C++ tools and LLVM (for `libclang`):

```powershell
$env:CPAL_ASIO_DIR = ./scripts/get-asio-sdk.ps1
$env:CXXFLAGS_x86_64_pc_windows_msvc = "-I$env:CPAL_ASIO_DIR"
$env:BINDGEN_EXTRA_CLANG_ARGS = "-I$env:CPAL_ASIO_DIR"
$env:LIBCLANG_PATH = "C:\Program Files\LLVM\bin"
cd apps/desktop
npx @tauri-apps/cli@2 build --bundles msi,nsis --features asio
```

`release.yml` and `ci.yml` do the same. The two `-I` lines are needed because the SDK's headers name each other from its top folder (2.3.5: `host/pc/asiolist.h`), which `asio-sys` does not pass on. The path must not contain a space. Without `--features asio` the app lists the WASAPI devices only.

---

## 2a. Bad ASIO Drivers, And Which Line To Pick

- An ASIO driver runs inside the program that uses it. So before a driver is loaded, the app tries it in a process of its own (`audio_io/driver_trial.rs`, 8 s at most). One that crashes or does not answer is left out until the app is started again, and `Settings → Audio Engine` says which and why. The other devices work as usual.
- A driver that stops during a take is opened again within about a second; the hole is filled with silence and reported. A driver that **crashes** during a take still ends the app; the take is repaired up to that moment at the next start.
- The plain Windows (WASAPI) line has half a second of reserve against stutter. ASIO has only the driver's own buffer. For recording, take the Windows line if it has all inputs; with ASIO, set the buffer in the driver's own panel to 512 samples or more.
- Drivers with packed 24-bit samples are not supported yet (32-bit, which most use, and 16-bit are).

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
