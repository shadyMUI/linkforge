# Build the Windows installer with the daemon inside.
# Usage: powershell -ExecutionPolicy Bypass -File scripts\build-installer.ps1
$ErrorActionPreference = 'Stop'
$root = Split-Path -Parent $PSScriptRoot
$shell = Join-Path $root 'apps\desktop\src-tauri'

Push-Location $root
try {
    cargo build --release --locked -p desktop-daemon
    if ($LASTEXITCODE -ne 0) { throw 'The daemon build failed.' }

    # Tauri looks for "<name>-<target triple>.exe".
    $triple = (rustc --print host-tuple)
    $binaries = Join-Path $shell 'binaries'
    New-Item -ItemType Directory -Force $binaries | Out-Null
    Copy-Item 'target\release\linkforge-daemon.exe' (Join-Path $binaries "linkforge-daemon-$triple.exe") -Force

    Set-Location $shell
    cargo tauri build --config tauri.installer.conf.json -- --locked
    if ($LASTEXITCODE -ne 0) { throw 'The installer build failed.' }
}
finally {
    Pop-Location
}
