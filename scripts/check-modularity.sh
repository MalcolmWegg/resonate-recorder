#!/usr/bin/env bash
# Enforce anti-monolith line limits across Rust and TypeScript source files.
set -euo pipefail

MAX_RS=450
MAX_TS=300
FAIL=0

while IFS= read -r -d '' f; do
  lines=$(wc -l < "$f")
  if [ "$lines" -gt "$MAX_RS" ]; then
    echo "MODULARITY FAIL: $f has $lines lines (max $MAX_RS). Split into submodules."
    FAIL=1
  fi
done < <(find crates apps/desktop/src-tauri/src -type f -name '*.rs' ! -path '*/tests/*' ! -name '*_tests.rs' -print0 2>/dev/null || true)

if [ -d apps/desktop/src ]; then
  while IFS= read -r -d '' f; do
    lines=$(wc -l < "$f")
    if [ "$lines" -gt "$MAX_TS" ]; then
      echo "MODULARITY FAIL: $f has $lines lines (max $MAX_TS). Split into smaller components/hooks."
      FAIL=1
    fi
  done < <(find apps/desktop/src -type f \( -name '*.ts' -o -name '*.tsx' \) -print0 2>/dev/null || true)
fi

if [ "$FAIL" -ne 0 ]; then
  exit 1
fi
echo "Modularity check passed (all .rs <= $MAX_RS lines, all .ts/.tsx <= $MAX_TS lines)."
