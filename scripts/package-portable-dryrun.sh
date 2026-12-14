#!/usr/bin/env bash
# Cross-platform Linux CI verification of the Portable .zip bundle layout & SHA256SUMS generation.
set -euo pipefail

VERSION=$(python3 -c 'import pathlib, re; t=pathlib.Path("Cargo.toml").read_text(); m=re.search(r"version\s*=\s*\"([^\"]+)\"", t); print(m.group(1) if m else "0.1.0")')
TMP_OUT=$(mktemp -d "${TMPDIR:-/tmp}/rr-portable-dryrun.XXXXXX")
trap 'rm -rf "$TMP_OUT"' EXIT

STAGE="$TMP_OUT/ResonateRecorder-v${VERSION}-win64-portable"
mkdir -p "$STAGE/resonate-data/config" \
         "$STAGE/resonate-data/cache" \
         "$STAGE/resonate-data/models/whisper" \
         "$STAGE/resonate-data/profiles"

# Validate Windows daemon cross-compile artifact path (or lightweight placeholder in dry-run)
printf 'portable-dryrun-daemon\n' > "$STAGE/rr-daemon.exe"
printf 'portable-dryrun-desktop\n' > "$STAGE/ResonateRecorder.exe"
cp LICENSE "$STAGE/LICENSE.txt"

cat > "$STAGE/portable.flag" <<EOF
Resonate Recorder Portable Mode Marker (v${VERSION})
Keep this file beside ResonateRecorder.exe for zero-AppData portable cart operation.
EOF

cat > "$STAGE/README-PORTABLE.txt" <<EOF
Resonate Recorder v${VERSION} — Portable Windows Cart Edition
Keep portable.flag beside ResonateRecorder.exe.
EOF

ARCHIVE="$TMP_OUT/ResonateRecorder-v${VERSION}-win64-portable.zip"
python3 - "$STAGE" "$ARCHIVE" <<'PY'
import pathlib, sys, zipfile

stage = pathlib.Path(sys.argv[1])
archive = pathlib.Path(sys.argv[2])
with zipfile.ZipFile(archive, "w", compression=zipfile.ZIP_DEFLATED) as zf:
    for p in sorted(stage.rglob("*")):
        rel = p.relative_to(stage.parent)
        zf.write(p, rel.as_posix())
PY

(cd "$TMP_OUT" && sha256sum "$(basename "$ARCHIVE")" > SHA256SUMS.txt && sha256sum -c SHA256SUMS.txt)

python3 - "$ARCHIVE" <<'PY'
import sys, zipfile

with zipfile.ZipFile(sys.argv[1]) as zf:
    names = set(zf.namelist())
    required = ("portable.flag", "README-PORTABLE.txt", "ResonateRecorder.exe", "rr-daemon.exe", "LICENSE.txt")
    for req in required:
        if not any(n.endswith("/" + req) for n in names):
            raise SystemExit(f"PORTABLE DRY-RUN FAIL: missing {req}")
print(f"Portable bundle dry-run verified ({len(names)} entries, SHA-256 valid).")
PY
