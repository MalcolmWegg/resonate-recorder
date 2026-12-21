#!/usr/bin/env bash
# Full quality, modularity, zero-panic, release-test, and Windows cross-compile gate.
set -euo pipefail

echo "=== 1/6 Modularity Check ==="
./scripts/check-modularity.sh

echo "=== 2/6 Zero-Panic Production Code Check ==="
# Check non-test Rust source lines (above #[cfg(test)]) for unwrap/expect/panic/todo
python3 - <<'PY'
import pathlib, re, sys

bad = []
pat = re.compile(r'\.(unwrap|expect)\s*\(|\b(panic|todo|unimplemented)!\s*\(')
paths = sorted(pathlib.Path("crates").glob("*/src/**/*.rs"))
# Desktop backend too (whole-file test modules are named *_tests.rs).
paths += sorted(p for p in pathlib.Path("apps/desktop/src-tauri/src").glob("**/*.rs")
                if not p.name.endswith("_tests.rs"))
for path in paths:
    lines = path.read_text().splitlines()
    for i, line in enumerate(lines, 1):
        if "#[cfg(test)]" in line:
            break
        stripped = line.strip()
        if stripped.startswith("//"):
            continue
        if pat.search(stripped):
            bad.append(f"{path}:{i}: {stripped}")

if bad:
    print("ZERO-PANIC GATE FAILED (remove unwrap/expect/panic/todo from production src/):")
    for b in bad:
        print("  " + b)
    sys.exit(1)
print("Zero-panic production check passed.")
PY

echo "=== 3/6 Rust Formatting Check ==="
cargo fmt --check

echo "=== 4/6 Clippy (-D warnings) ==="
cargo clippy --workspace --all-targets -- -D warnings

echo "=== 5/6 Workspace Tests (Debug + Release) ==="
cargo test --workspace
cargo test --release --workspace

echo "=== 6/6 Windows x64 Cross-Compile Check ==="
cargo check --workspace --target x86_64-pc-windows-gnu

echo "ALL 6 QUALITY GATES PASSED."
