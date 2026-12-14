# Contributing to Resonate Recorder

Thank you for helping build an open-source (MIT), crash-safe Windows production sound cart recorder!

Before opening a pull request, read:
- [`docs/DESIGN_PHILOSOPHY.md`](docs/DESIGN_PHILOSOPHY.md) — The 6 constitutional laws (Calm Hardware Deck, Precision Instrument Physicality, Quiet-on-Set, 30-Second First Roll, Capture Always Wins, Open Data).
- [`docs/DECISIONS_Q1_Q30.md`](docs/DECISIONS_Q1_Q30.md) & [`docs/DECISIONS_Q31_Q60.md`](docs/DECISIONS_Q31_Q60.md) — Authoritative production sound mixer decisions.
- [`docs/ARCHITECTURE_MODULARITY.md`](docs/ARCHITECTURE_MODULARITY.md) — Strict anti-monolith decomposition rules.

---

## 1. Non-Negotiable Engineering Guardrails

1. **Zero-Alloc / Zero-Lock Audio Callback (`rr-core`):** The real-time audio thread MUST NEVER allocate (`Vec::push`, `String`, `Box`, `format!`), acquire a `Mutex`/`RwLock`, or perform file/network I/O. Use `rtrb` ring buffers and atomics only.
2. **Zero-Panic Production Code:** No `.unwrap()`, `.expect()`, `panic!()`, `todo!()`, or `unimplemented!()` in production `crates/*/src/**/*.rs` (enforced automatically by `./scripts/check-quality.sh`). Return typed `Result`s and degrade gracefully.
3. **Strict File-Size Modularity (`./scripts/check-modularity.sh`):**
   - Rust source files (`crates/**/*.rs`, excluding `tests/`): target `<= 300` lines, hard ceiling **`450` lines** (`lib.rs <= 80` lines).
   - TypeScript / React files (`apps/desktop/src/**/*.{ts,tsx}`): target `<= 200` lines, hard ceiling **`300` lines**, strictly one React component per file, and zero direct Tauri `invoke()` calls inside JSX components.
4. **External Proof for Audio & Metadata (`rr-bwf`):** Any change to BWF/RF64/BEXT/iXML/cue writers MUST pass external `mediainfo --Output=XML` and `ffprobe` validation in `cargo test -p rr-bwf`, plus bit-identical SHA-256 verification on in-place re-tagging.
5. **No Proprietary SDKs in Git:** Never commit Steinberg ASIO SDK headers, proprietary vendor blobs, secrets, API keys, or binary `.wav` test artifacts (write test WAVs to `std::env::temp_dir()`).
6. **Zero Telemetry (Q28):** Never add analytics, crash-reporting phone-home, or tracking headers.

---

## 2. Local Development Setup

### Linux (Ubuntu / Debian)
```bash
sudo apt-get install -y build-essential pkg-config mediainfo ffmpeg mingw-w64 \
  libwebkit2gtk-4.1-dev libappindicator3-dev librsvg2-dev patchelf
rustup component add rustfmt clippy
rustup target add x86_64-pc-windows-gnu
```

### Windows 10/11 x64
1. Install **Visual Studio Build Tools** (Desktop development with C++), **Rust (`rustup`)**, **Node.js 22+**, and **WebView2 Runtime**.
2. Optional WiX Toolset v3 / NSIS for building `.msi` and `-setup.exe` bundles (automatically handled by Tauri CLI v2).
3. For optional Steinberg ASIO SDK builds, see [`docs/ASIO_BUILD_GUIDE.md`](docs/ASIO_BUILD_GUIDE.md).

---

## 3. Mandatory Pre-PR Verification Commands

Run all checks locally before pushing:

```bash
# 1. Full 6-stage Rust gate (modularity, zero-panic, fmt, clippy -D warnings,
#    debug + release cargo test across all 9 crates, Windows x64 cross-compile)
./scripts/check-quality.sh

# 2. Optional ASIO feature gate check
cargo check -p rr-core --features asio
cargo check -p rr-core --features asio --target x86_64-pc-windows-gnu

# 3. Desktop frontend tests & production build
cd apps/desktop && npm ci && npm test && npm run build

# 4. Tauri v2 desktop backend clippy & tests
cd apps/desktop/src-tauri && cargo fmt --check && cargo clippy --all-targets -- -D warnings && cargo test

# 5. Portable bundle layout dry-run
./scripts/package-portable-dryrun.sh
```

---

## 4. Pull Request Checklist

- [ ] Matches `docs/DESIGN_PHILOSOPHY.md` and `docs/DECISIONS_Q1_Q60.md`.
- [ ] All 6 stages of `./scripts/check-quality.sh` pass with zero warnings.
- [ ] Desktop UI (`npm test && npm run build`) and `src-tauri` tests pass with zero warnings.
- [ ] New behavior is covered by unit and/or integration tests.
- [ ] No secrets, proprietary headers, or binary test files staged.

---

## 5. License

All contributions are licensed under the **MIT License** (see [`LICENSE`](LICENSE)).
