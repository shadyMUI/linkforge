#!/usr/bin/env bash
# Build the Linux packages with the daemon inside.
# Usage: bash scripts/build-linux.sh
set -euo pipefail
cd "$(dirname "$0")/.."

cargo build --release --locked -p desktop-daemon --features ffmpeg

# Tauri looks for "<name>-<target triple>".
binaries=apps/desktop/src-tauri/binaries
mkdir -p "$binaries"
cp target/release/linkforge-daemon "$binaries/linkforge-daemon-$(rustc --print host-tuple)"

npm --prefix apps/desktop/ui ci
cd apps/desktop/src-tauri
cargo tauri build --config tauri.linux-bundle.conf.json -- --locked
