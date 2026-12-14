#!/usr/bin/env bash
# Start both Linux packages on a virtual screen. For each one, check that the
# window opens, that it starts the daemon, and that the daemon answers and
# stays alive after the window closes. Screenshots go to target/smoke.
set -euo pipefail
cd "$(dirname "$0")/.."
out=$PWD/target/smoke
mkdir -p "$out"

ask() {
  python3 - "$1" <<'PY'
import json, os, socket, sys
path = f"{os.environ['XDG_RUNTIME_DIR']}/linkforge-daemon-{os.environ['USER']}.sock"
with socket.socket(socket.AF_UNIX) as link:
    link.settimeout(10)
    link.connect(path)
    link.sendall((json.dumps({"cmd": sys.argv[1]}) + "\n").encode())
    reply = json.loads(link.makefile().readline())
assert "snapshot" in json.dumps(reply), reply
print("daemon answers:", json.dumps(reply)[:300])
PY
}

try_package() {
  local name=$1 program=$2
  echo "== $name"
  "$program" >"$out/$name.log" 2>&1 &
  local window=$!
  for _ in $(seq 30); do
    sleep 1
    ask snapshot >/dev/null 2>&1 && break
  done
  ask snapshot
  sleep 5
  import -window root "$out/$name.png"
  kill -0 "$window"
  kill "$window"
  sleep 5
  ask snapshot
  pgrep -a linkforge-daemo
  pkill linkforge-daemo
  sleep 2
}

if [ "${1:-}" = inside ]; then
  printf 'test\n' | gnome-keyring-daemon --unlock --components=secrets >/dev/null
  try_package deb /usr/bin/linkforge-desktop
  try_package appimage "$(ls "$PWD"/target/release/bundle/appimage/*.AppImage)"
  exit
fi

sudo apt-get install -y ./target/release/bundle/deb/*.deb
chmod +x target/release/bundle/appimage/*.AppImage
export USER=${USER:-$(id -un)}
XDG_RUNTIME_DIR=$(mktemp -d)
export XDG_RUNTIME_DIR
chmod 700 "$XDG_RUNTIME_DIR"
export LANG=de_DE.UTF-8
xvfb-run -a -s "-screen 0 1280x800x24" dbus-run-session -- bash "$0" inside
