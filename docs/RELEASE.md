# Release guide

This file lists the steps to build and ship a LinkForge release. Phase 6 adds
the release scaffolding. Nothing is signed for distribution, because there is
no code-signing certificate.

## Artifacts

| Artifact | Source | Status |
|---|---|---|
| Windows installer (NSIS) | `scripts/build-installer.ps1` | Built, unsigned |
| Linux packages (.deb, AppImage) | `.github/workflows/linux-packages.yml` | Built and tried on a virtual screen |
| Android APK | `android/app` | Release build, signed with the debug key |
| `linkforge-shell.dex` | `android-shell-server` | Built, attached to the release |

Every part has version `0.1.11`: the workspace `Cargo.toml`, `tauri.conf.json`,
`apps/desktop/ui/package.json` and `android/app/build.gradle.kts` (APK
`versionCode` 12). Raise `versionCode` too for the next APK.

## Updates from GitHub

Until LinkForge is on the Play Store, both apps update from GitHub releases.
The desktop window and the phone app read
`https://api.github.com/repos/shadyMUI/linkforge/releases?per_page=20` at start
and every 60 minutes, pick the highest semver tag that is not a draft, and
compare it with their own version. So a new release only needs the usual assets
(`LinkForge_<version>_x64-setup.exe` or `LinkForge_<version>_amd64.AppImage`
on Linux, and `LinkForge_<version>_android.apk`); a pre-release tag works too.

- Desktop: downloads to `%TEMP%/linkforge-update`, checks the SHA-256 from the
  GitHub API, and installs only when the user clicks "Update now". Windows runs
the NSIS installer silently and opens the app again; Linux replaces the
  AppImage or installs the `.deb` with `pkexec apt-get install -y`.
- Phone: downloads the APK to `cacheDir/updates`, checks the SHA-256, and
  opens Android's installer through a `FileProvider`. Android always asks the
  user to confirm; the first time also needs the "install unknown apps" switch
  for LinkForge (`REQUEST_INSTALL_PACKAGES`).

When the Play Store version starts, remove the phone updater and release the
APK only through the store.

The Android app also starts the shell server from the phone through Shizuku.
Its classes come from `android-shell-server/src/main/java` and are compiled
into the app APK.

## Desktop bundle

Requirements: Rust stable, Node 20+, Tauri v2 system packages, and the Tauri
CLI.

```bash
cargo install tauri-cli --version "^2"
cd apps/desktop/ui && npm ci
cd ../src-tauri && cargo tauri build
```

Outputs:

- Windows: `target/release/bundle/msi/` and `target/release/bundle/nsis/`.
- Linux: `target/release/bundle/deb/` and `target/release/bundle/appimage/`.
  Start the "Linux packages" workflow on GitHub and download its files. It runs
  `scripts/build-linux.sh`, then `scripts/smoke-linux.sh` opens both packages
  on a virtual screen. The .deb needs the FFmpeg 6 libraries of Ubuntu 24.04;
  the AppImage brings its own.

Linux packages need `libwebkit2gtk-4.1-dev`, `libappindicator3-dev`,
`librsvg2-dev` and `patchelf`. Windows needs WebView2 (installed on Windows 11)
and lets the Tauri CLI download NSIS and WiX on first use.

Icons: the tree has one PNG and one ICO. A Tauri bundle normally needs the full
icon set (`32x32.png`, `128x128.png`, `128x128@2x.png`, `icon.icns`,
`icon.ico`). Generate it with `cargo tauri icon path/to/icon.png` and commit the
result before the first bundle.

On Windows, `scripts/build-installer.ps1` builds an NSIS installer with the
daemon inside. The LinkForge window starts the daemon when none runs, and the
installer adds a per-user `Run` entry (`linkforge-desktop.exe --background`)
so it also starts at sign-in, as an icon beside the clock and without a window.
Closing the window leaves that icon; "Quit" in its card ends both programs. A plain `cargo tauri build` and the MSI still hold
the window only.

## Android APK

Requirements: JDK 17, Android SDK 36, NDK, `cargo-ndk`, and the checked-in
UniFFI Kotlin bindings.

```bash
cd android
./gradlew :app:assembleRelease
```

On the build PC the `lintVital` tasks hang without an error. Leave them out with
`-x lintVitalAnalyzeRelease -x lintVitalReportRelease -x lintVitalRelease`.

The Gradle task `cargoNdkBuild` cross-compiles `crates/core-uniffi` for
`arm64-v8a`, `armeabi-v7a` and `x86_64`. Use `-Plinkforge.skipRust` to compile
Kotlin only.

The release build uses the debug key of the build PC, so it installs over older
test builds. A store needs a real key: create a keystore outside the tree, wire
it into `android/app/build.gradle.kts` from environment variables, and keep the
secrets out of commits. Phones must then uninstall the old app first.

## Pro Mode dex

```bash
cd android-shell-server
./gradlew buildDex verifyDexBudget
```

The dex must stay under 150 KB. Pass it to the daemon with:

```bash
linkforge-daemon enable-pro --dex path/to/linkforge-shell.dex
```

The dex build was verified on 2026-12-12 with JDK 17 and the Android SDK:
`buildDex` succeeds and stays under the 150 KB budget.

## Call audio build

The `bt-hfp` crate is feature-gated and not linked into the daemon yet:

```bash
cargo test -p bt-hfp
cargo test -p bt-hfp --features bt-hfp
```

On Linux the feature needs `libpipewire-0.3-dev`, `libdbus-1-dev` and
`pkg-config`. This module was never compiled.

## Checks before a release

```bash
cargo check --workspace --all-targets
cargo clippy --workspace --all-targets -- -D warnings
cargo test -p core-proto -p core-crypto -p core-net -p core-uniffi \
  -p desktop-daemon -p linkforge-desktop -p adb-client -p video-player \
  -p bt-hfp -- --test-threads=1
cargo test -p bt-hfp --features bt-hfp
(cd apps/desktop/ui && npm ci && npm run build)
```

The CI workflow in `.github/workflows/ci.yml` runs the Rust and UI parts on
Windows and Ubuntu. 

## Measured budget (daemon)

Windows 11, release profile, empty state directory, no phone connected:

| Metric | Value |
|---|---|
| Ready (first `status` answer) | 140-158 ms over three warm runs |
| Idle working set after 5 s | 13.3-13.4 MiB (13,955,072-14,008,320 bytes) |
| Idle working set after closing the mirror | 4.7-6.5 MiB RSS; private commit stays about 72 MiB because the graphics driver keeps the pages. The daemon trims its working set 500 ms after the mirror hides |
| Binary size | 11.3 MB (11,290,624 bytes) |

One first run directly after the release build took 5.5 s. The cause was not
established; a virus scan of the new binary is likely. Warm runs stay under
160 ms.

Reproduce with:

```bash
cargo build --release -p desktop-daemon
STATE=/tmp/lf-measure; rm -rf "$STATE"; mkdir -p "$STATE"
START=$(date +%s%N)
LINKFORGE_STATE_DIR="$STATE" ./target/release/linkforge-daemon run &
until LINKFORGE_STATE_DIR="$STATE" ./target/release/linkforge-daemon status >/dev/null 2>&1; do sleep 0.02; done
echo "ready: $(( ($(date +%s%N) - START) / 1000000 )) ms"
```

Use `ps -W` (Git Bash) or `/proc/<pid>/status` to read the working set after
five idle seconds. Before packaging, repeat this on a clean machine and record
the result.

Not measured: window cold start, phone battery drain and call-audio delay.

## Device test: Xiaomi M2101K7BNY

One real phone was tested on 2026-12-12: Xiaomi/Redmi M2101K7BNY, Android 17
(SDK 37, LineageOS), arm64-v8a. Desktop: Windows 11, same Wi-Fi network.

| Check | Result |
|---|---|
| APK install and launch | Debug APK 48,735,591 bytes; app started and paired |
| Base Mode session | `tier: base`, RTT 7-9 ms, 1 pin, live mirror window |
| Mirroring and rotation | Portrait `864x1920`; landscape `1920x864`; desktop applied each new `VIDEO_CONFIG` |
| Latency, static screen | Total 31-38 ms (encode 24, network 2-4, desktop 4-5); phone encoded at 10 fps |
| Keyboard | Text, Enter and Ctrl+A worked in the browser (Jelly) through the mirror |
| Touch | Click and drag-to-scroll worked with the accessibility service |
| Multi-touch | Two-finger DOWN/MOVE/UP packets were injected. A 90 ms step was too fast for the browser; a 450 ms step zoomed the page. Click and drag still worked after |
| Clipboard | Desktop-to-phone push logged; phone-to-desktop assisted button returned text read by `Get-Clipboard` |
| Pro Mode | Elevation over normal adbd works after the AUTH-signature fix. The shell runs as UID 2000, the prompt-free virtual display opens, and the mirror is live and follows the phone through several screens: 9-14 ms total on a still screen (encode 0-1, network 2-4, desktop 7-10). The phone shows "Pro Mode" |
| Pro keyboard | Text typed in the mirror window reached the Settings search field. Ctrl+A then text replaced the field |
| Pro drag | A mouse drag in the mirror window scrolled the Settings list; logcat showed touch move and up injection |
| Pro clipboard | Desktop-to-phone push pasted into Settings. The assisted "Send clipboard to desktop" button returned the phone text; the daemon logged "phone clipboard copied to the desktop" |
| Pro latency, moving screen | 58-61 fps, 11 ms total (network 2, desktop 9), 0 dropped frames, about 30 Mbps |
| Pro input | A desktop click on the phone's "Stop sharing" button stopped the session. Logcat showed `LinkForgeRemote: touch action=0` then `LinkForgeGesture: inject action=0`, and the phone dropped the sharing card |

Defects found: a saved pin kept the old UDP port after a daemon restart (fixed
in the app by preferring the live mDNS address), an APK update disables the
accessibility service (re-enable after install), and a cancelled continued
multi-finger gesture could leave touch injection stuck until a reboot (the
pinch now uses complete 450 ms gestures; 90 ms was too short for the browser
to detect a scale).

Pro Mode freeze, found and fixed 2026-12-12: the decoder was never at fault.
The mirror window asked the OS for a redraw only while frames arrived. A still
phone screen sends in bursts with gaps longer than two seconds, so the window
went to sleep, left later frames in the channel, and showed the last picture
for good. The window now polls for the whole session and draws only when a new
frame is ready. The temporary ffmpeg child-process decoder was removed with
this fix, so no external program is needed.

Other Pro fixes of the same pass: the daemon binds QUIC port 62658 so the
phone keeps its stored address across restarts (a busy port falls back to a
free one); the daemon advertises `MirrorPro` when a shell token exists, which
is what makes the phone label read "Pro Mode"; the shell clipboard poll stops
after Android refuses the read instead of warning every 500 ms.

Pro limits: Android 10+ blocks clipboard reads from a background app, so the
Pro shell cannot read the phone clipboard either. Phone-to-desktop stays an
assisted tap in both modes. The Pro keyboard, drag, clipboard and moving-screen
latency were verified on 2026-12-12.

Mirror close, fixed 2026-12-12: the window loop only polled while the video
stream was open. A stop request that arrived after the stream ended left the
event loop asleep, so `stop-mirror` returned but the window stayed visible and
kept about 90 MB. The loop now polls until the stop flag is set, hides the
window, and the daemon trims its working set. A second mirror session starts
normally after the trim.

Still not measured: phone battery drain and a real Android 11-12 phone. The API 30 emulator installed and started the APK, found
the desktop over mDNS and started the foreground service on Connect; the
desktop rejected the unpaired emulator at certificate pinning, so a full Base
session there needs QR pairing. Android 12 remains untested.

## Device test: PC control from the phone, 2026-12-18

Same phone (Redmi Note 10S, Android 17, 1080x2400 at 440 dpi) and Windows 11
PC, release 0.1.9/0.1.10, APK installed with `adb install -r`.

| Check | Result |
|---|---|
| Connection | Existing pin; phone reconnected over mDNS/IPC, RTT 10 ms, tier Pro |
| Open PC control | Card "Controlla il PC" opens `PcRemoteActivity`; daemon logged `PC screen stream started screen_width=1536 screen_height=864 stream_width=1280 stream_height=720 fps=12` |
| Live picture | Phone showed the live PC desktop (1280x720 JPEG in a 16:9 band); screen updates appeared within about a second |
| Zoom and pan | Zoom buttons 100% -> 135% (new `Sposta` button); pan with `Sposta` moved the picture; reset to 100% |
| Shortcuts menu | `Combinazioni` listed all entries, scrolled down to Win, Win+D, Win+E, Win+L, Ctrl+Shift+Esc, Shift+F10, F5, Stampa, Esc |
| Android keyboard | `Tastiera` opened the IME (`mInputShown=true`), the toolbar moved above the keyboard and the stream kept running; closing hid it and restored the layout |
| Screen off/on | After the 60 s screen timeout the daemon logged `phone stopped the PC screen stream`; waking the phone restarted it by itself |
| Close and reopen | `Chiudi` stopped the stream on the PC and returned to the status screen; reopening started a new stream |
| No leaks/errors | No app crash or ANR in logcat; no warning or error in the daemon log |

Defect found and fixed for 0.1.10: on a 393 dp wide screen the single-row
toolbar overflowed, so `+` (and reset once `Sposta` appeared) slipped off
the right edge. The controls are now two rows and all stay on screen.

Not tested live in this pass: mouse and keyboard injection into the PC (the
PC was in use on another foreground app during the test, so no SendInput was
sent), pinch and two-finger gestures (double tap, scroll and right click) and
rotation, because `adb shell input` has only one pointer and the activity is
fullSensor (physical rotation needed). Zoom, pan and layout are covered by
`PcViewMathTest` and `PcCombosTest`.

## Missing before a public release

- Device verification on a Windows 11 PC, a Linux PC and Android 11-16 phones.
- Uninstall tests; the GitHub update path has not run on a real phone yet.
- Code signing for the Windows bundle and the APK.
- A full icon set and store metadata.
- Store metadata and screenshots that match the current window.
- A decision on how the daemon starts with the desktop session (service,
  autostart entry or sidecar).
