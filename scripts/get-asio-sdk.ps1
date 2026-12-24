# Fetches Steinberg's ASIO SDK for a Windows build with `--features asio` and prints its folder.
# The SDK is used under the GPLv3 (docs/ASIO_BUILD_GUIDE.md). It is never committed.
param([string]$OutDir = (Join-Path ([IO.Path]::GetTempPath()) "rr-asio-sdk"))
$ErrorActionPreference = "Stop"
$ProgressPreference = "SilentlyContinue"
$url = "https://download.steinberg.net/sdk_downloads/ASIO-SDK_2.3.5_2026-12-10.zip"
$sha256 = "ef5c3d2d6ce0ee83adfd90dad9fc1c77a7e0e82e46218312ff610919503d8da6"

New-Item -ItemType Directory -Force -Path $OutDir | Out-Null
$zip = Join-Path $OutDir "sdk.zip"
Invoke-WebRequest -Uri $url -OutFile $zip
if ((Get-FileHash $zip -Algorithm SHA256).Hash -ne $sha256) {
    throw "The ASIO SDK is not the one this project was tested with."
}
Expand-Archive -Path $zip -DestinationPath $OutDir -Force
$sdk = Get-ChildItem $OutDir -Directory | Where-Object { Test-Path (Join-Path $_.FullName "common/asio.h") } | Select-Object -First 1
if (-not $sdk) { throw "No asio.h in the ASIO SDK." }
# Forward slashes: bindgen takes a backslash in its arguments for an escape.
$sdk.FullName.Replace('\', '/')
