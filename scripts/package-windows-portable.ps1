<#
.SYNOPSIS
    Assemble the Resonate Recorder Windows x64 zero-install Portable .zip bundle
    with portable.flag, rr-daemon.exe, ResonateRecorder.exe, and SHA256SUMS.txt.

.DESCRIPTION
    Creates a self-contained portable cart distribution that stores all settings,
    cache, profiles, and offline Whisper models beside the executable (zero
    Windows AppData writes) whenever portable.flag is present.
#>
[CmdletBinding()]
param(
    [string]$Version = "0.1.0",
    [string]$OutDir = "dist-release",
    [string]$DaemonExe = "target\release\rr-daemon.exe",
    [string]$DesktopExe = "apps\desktop\src-tauri\target\release\resonate-desktop.exe",
    [string]$BundleDir = "apps\desktop\src-tauri\target\release\bundle"
)

Set-StrictMode -Version Latest
$ErrorActionPreference = "Stop"

New-Item -ItemType Directory -Force -Path $OutDir | Out-Null
$stageName = "ResonateRecorder-v$Version-win64-portable"
$stageDir = Join-Path $OutDir $stageName
if (Test-Path $stageDir) {
    Remove-Item -Recurse -Force $stageDir
}
New-Item -ItemType Directory -Force -Path $stageDir | Out-Null

if (-not (Test-Path $DesktopExe)) {
    throw "Missing desktop executable: $DesktopExe (run Tauri release build first)"
}
if (-not (Test-Path $DaemonExe)) {
    throw "Missing daemon executable: $DaemonExe (run cargo build --release -p rr-daemon first)"
}

Copy-Item -Path $DesktopExe -Destination (Join-Path $stageDir "ResonateRecorder.exe")
Copy-Item -Path $DaemonExe -Destination (Join-Path $stageDir "rr-daemon.exe")
if (Test-Path "LICENSE") {
    Copy-Item -Path "LICENSE" -Destination (Join-Path $stageDir "LICENSE.txt")
}

@"
Resonate Recorder Portable Mode Marker (v$Version)
Keep this file beside ResonateRecorder.exe to store all settings, cache,
profiles, and offline Whisper models inside ./resonate-data/ (zero AppData writes).
"@ | Set-Content -Encoding UTF8 -Path (Join-Path $stageDir "portable.flag")

@"
Resonate Recorder v$Version — Portable Windows Cart Edition
===========================================================

1. Keep portable.flag beside ResonateRecorder.exe.
2. All settings, profiles, cache, and offline Whisper models are stored in
   ./resonate-data/ with zero Windows AppData or Registry writes.
3. Project audio, project.json, SQLite Take Log, and audit.jsonl stay on your
   Primary and Backup shoot drives for 5-second spare-laptop swaps.
4. For optional Steinberg ASIO SDK builds or Dante Virtual Soundcard setup,
   see docs/ASIO_BUILD_GUIDE.md and docs/CART_QUICK_START.md.
"@ | Set-Content -Encoding UTF8 -Path (Join-Path $stageDir "README-PORTABLE.txt")

foreach ($sub in @("resonate-data\config", "resonate-data\cache", "resonate-data\models\whisper", "resonate-data\profiles")) {
    New-Item -ItemType Directory -Force -Path (Join-Path $stageDir $sub) | Out-Null
}

$zipPath = Join-Path $OutDir "$stageName.zip"
if (Test-Path $zipPath) {
    Remove-Item -Force $zipPath
}
Compress-Archive -Path $stageDir -DestinationPath $zipPath -CompressionLevel Optimal

# Collect MSI and NSIS installers if present
if (Test-Path $BundleDir) {
    Get-ChildItem -Path $BundleDir -Recurse -Include *.msi, *.exe | ForEach-Object {
        Copy-Item -Path $_.FullName -Destination (Join-Path $OutDir $_.Name) -Force
    }
}

# Generate SHA256SUMS.txt across all release artifacts
$hashLines = Get-ChildItem -Path $OutDir -File | Where-Object { $_.Extension -in ".zip", ".msi", ".exe" } | Sort-Object Name | ForEach-Object {
    $h = (Get-FileHash -Algorithm SHA256 -Path $_.FullName).Hash.ToLowerInvariant()
    "$h  $($_.Name)"
}
$sumsPath = Join-Path $OutDir "SHA256SUMS.txt"
$hashLines | Set-Content -Encoding ASCII -Path $sumsPath

Write-Host "Portable bundle ready: $zipPath"
Write-Host "Checksums written:     $sumsPath"
