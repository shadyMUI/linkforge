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

Every part has version `0.1.13`: the workspace `Cargo.toml`, `tauri.conf.json`,
`apps/desktop/ui/package.json` and `android/app/build.gradle.kts` (APK
`versionCode` 14). Raise `versionCode` too for the next APK.

The last published release is 0.1.13 (pre-release); its text is
`docs/release-notes/0.1.13.md`. It has the Windows installer, the Android APK and
`linkforge-shell.dex`. The Linux packages come from the Linux packages workflow
and are not attached to that release.

For the next release: publish the APK, the dex and the installer together, then
change the version, the links, the sizes and the hashes in `README.md` and
`site/index.html`, not before: the Pages workflow downloads the released files.

## Updates from GitHub

Until LinkForge is on the Play Store, both apps update from GitHub releases.
The desktop window and the phone app read
`https://api.github.com/repos/shadyMUI/linkforge/releases?per_page=20` at start
and every 60 minutes, pick the highest semver tag that is not a draft, and
compare it with their own version. So a new release only needs the usual assets
(`LinkForge_<version>_x64-setup.exe` or `LinkForge_<version>_amd64.AppImage`
on Linux, and `LinkForge_<version>_android.apk`); a pre-release tag works too.

- Desktop: downloads to `%TEMP%/linkforge-update` (Linux:
  `~/.cache/linkforge/update`, readable by the user only), checks the SHA-256
  from the GitHub API, and installs only when the user clicks "Update now".
  Windows runs the NSIS installer silently and opens the app again; Linux
  replaces the AppImage or installs the `.deb` with `pkexec apt-get install -y`.
  **Versions 0.1.8 to 0.1.11 cannot update themselves on Windows**: the
  command that starts the installer has quotes that `cmd` cannot read, so
  LinkForge closes and nothing is installed. Version 0.1.12 has the fix, so
  users of those versions install it by hand once. Say this in its release notes.
- Phone: downloads the APK to `cacheDir/updates`, checks the SHA-256, and
  opens Android's installer through a `FileProvider`. Android always asks the
  user to confirm; the first time also needs the "install unknown apps" switch
  for LinkForge (`REQUEST_INSTALL_PACKAGES`).

When the Play Store version starts, remove the phone updater and release the
APK only through the store.

The Android app also starts the shell server from the phone through Shizuku.
Its classes come from `android-shell-server/src/main/java` and are compiled
into the app APK. When the Shizuku UserService does not start within 10 s, the
app runs `com.linkforge.shell.Main` from its own APK through Shizuku instead.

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

Icons: the tree has the full set (`icon.png`, `32x32.png`, `128x128.png`,
`128x128@2x.png`, `icon.icns`, `icon.ico`). After a change of the drawing run
`python scripts/make-icons.py`, which writes them all, and commit the result.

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
cd android
./gradlew -p ../android-shell-server buildDex verifyDexBudget
```

The dex must stay under 150 KB. Pass it to the daemon with:

```bash
linkforge-daemon enable-pro --dex path/to/linkforge-shell.dex
```

The dex build was verified on 2026-12-12 and 2026-12-19 with JDK 17 and the
Android SDK: `buildDex` succeeds and stays under the 150 KB budget (46,480
bytes on 2026-12-19, 53,840 bytes on 2026-12-22). Ship the dex and the APK
together: the app has the same classes inside for Shizuku.

## Call audio build

The `bt-hfp` crate is feature-gated and not linked into the daemon yet:

```bash
cargo test -p bt-hfp
cargo test -p bt-hfp --features bt-hfp
```

On Linux the feature needs `libpipewire-0.3-dev`, `libdbus-1-dev` and
`pkg-config`. The Windows backend compiles and its tests pass with
`--features bt-hfp`; the Linux backend and call audio on a real device are still
untested.

Call audio stays out of the app until these parts exist: the daemon must start
the backend during a call and stop it after, the window needs a switch and a
device choice, and the phone must be paired with the PC over Bluetooth. On
Windows the operating system itself owns the hands-free profile, so the backend
can only use the audio devices that Windows makes for a paired phone. Each part
needs a test with a real call, a SIM and a Bluetooth adapter.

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
| Ready (first `status` answer) | 308-310 ms over three warm runs on 2026-12-22 (140-158 ms on 2026-12-12; the machine load was not the same) |
| Idle working set after 5 s | 15.4-15.6 MiB (16,195,584-16,310,272 bytes) |
| Idle working set after closing the mirror | 4.7-6.5 MiB RSS; private commit stays about 72 MiB because the graphics driver keeps the pages. The daemon trims its working set 500 ms after the mirror hides |
| Binary size | 13.3 MB (13,313,024 bytes) |

The first run after a build is slower: 2.0 s and 6.6 s on 2026-12-22. The cause
was not established; a virus scan of the new binary is likely. Warm runs stay
under the budget of 500 ms.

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

## Device test: code after 0.1.11, 2026-12-22

Redmi Note 10S (Android 17, no SIM) and Windows 11, same Wi-Fi network. APK
installed with `adb install -r`, PC programs from the NSIS installer. The shell
server for Pro Mode was started by hand over ADB as UID 2000.

| Check | Result |
|---|---|
| Installer | Silent install, install over an old copy and silent uninstall end with code 0. The uninstall removes the programs, the shortcuts and the `Run` entry, and keeps `adb-key.pkcs8` and `shell-token` |
| Beside the clock | Closing hides the window, a click on the icon opens it, the right button opens the card, "Quit" ends the window and the daemon |
| Files | 60 MB download with the right SHA-256, cancel, resume after the daemon was killed, restart when the file changed on the phone, upload, rename, delete, a folder of 2,500 files shows the first 2,000 and says so |
| Photos | Up to 16 MiB in the viewer; a 20 MB photo is refused there and saved to the PC without a change |
| Clipboard | Text with accents and an image to the phone, text to the PC |
| Notifications | A test notification arrived; dismissing it on the PC removed it from the phone |
| Music | Track, play and pause with the LineageOS player. Seek had no effect there, see below |
| Base Mode mirror | Consent dialog, 40 ms total, 10 fps on a still screen. Input not tried: the accessibility service was off |
| Pro Mode | Phone screen and app windows together; touch, drag, wheel, text, Ctrl+A, Shift+Home, Back, Home, screen off and on |
| PC control | Tap, drag, text, delete, Ctrl+A and zoom reached a test window on the PC. Two-finger gestures were not tried |

Defects found on the phone and fixed: app windows never opened on Android 17,
because the system refused the launch and the shell server did not read the
answer; keys and text did nothing in the Pro Mode copy of the phone screen; a
green line was on the right edge of Pro Mode windows; the mirror window opened
with its bar under the Windows taskbar; play and pause were ignored by players
that cannot see LinkForge.

Known limit: such a player also ignores seek, and no headset button does it.

The 0.1.12 packages were tried the same day. The command of "Update now" took a
running 0.1.11 build with the fix to 0.1.12 and opened LinkForge again after 8 s;
after the release, "Update now" in that build also downloaded 0.1.12 from GitHub
and installed it. The APK installed over
0.1.11, the phone connected again, and an app window and the phone screen opened
in Pro Mode. With the phone asleep an app window does not open: the desktop says
that the phone did not open a video stream.

Not tried: Shizuku (not on that phone), `enable-pro` over USB, pairing a new
phone, SMS and calls (no SIM), an Android emulator, Linux.

## Device test: PC control in 0.1.13, 2026-12-23

Redmi Note 10S (Android 17) and Windows 11, 1920x1080 at 125%, same Wi-Fi
network. A Chrome window with its own profile and a local test page was the
target. Two-finger gestures were written to the touch panel with `sendevent`.

| Check | Result |
|---|---|
| Picture | "Sharp" sends 1920x1080 (before: 1280x720 made from 1536x864), "Light" 1280x720. The change keeps the keyboard |
| Full screen | Turns the phone on its side, hides the bars and uses the place beside the camera. Back closes the keyboard, then the full screen |
| Bubble | Moves up and down; Shortcuts, Keyboard, move the view and leave the full screen |
| Tap on a text field | Zoom and keyboard in a page field, a text area, the Chrome address bar and the Windows search box |
| No zoom | On a button and on text that is only read. A double tap selects the word |
| Long text | The view follows the cursor to the right and back at a new line; all characters arrived |
| Closing the keyboard | The earlier view comes back |
| Shortcuts | "Select all", then typing, replaced the text; the zoom and the keyboard stay after a menu |
| Two fingers | Pinch, scroll and right click. A pinch while typing stops the automatic zoom |
| Leaving the app and coming back | The stream starts again; the Keyboard button zooms to the text (3 of 3) |
| Errors | No crash in logcat, no warning in the daemon log |

Defects found on the phone and fixed: no zoom in the Chrome address bar, which
puts the cursor at the start of the line and hides the text pointer; a black band
beside the camera; the first report of the cursor was lost when the screen
opened; a menu of the toolbar closed the keyboard.

A code review after this test found three more cases: "Send" beside a chat box
counted as a tap on text, a keyboard that came back after a menu moved a view
chosen by hand, and a stream that ended with a menu open kept the keyboard open.
They are fixed. The first has a unit test; none of the three was repeated on the
phone. With the final builds only opening the screen and full screen were
repeated.

Not tried: slow Wi-Fi, Word and Firefox, a PC with two monitors, turning the
phone by hand, other keyboards than the one of LineageOS.

## Device test: Shizuku in 0.1.13, 2026-12-23

Redmi Note 10S (Android 17, LineageOS) with Shizuku 13.6.0 from its GitHub
release, started as the shell user from ADB. Shizuku was removed after the test.

| Check | Result |
|---|---|
| Not installed, not running, permission, start | Right text each time; Pro Mode runs 3 s after "Always allow" |
| Shizuku restarted while LinkForge is open | Before: "not running" until the app was left and opened again. Now Pro Mode is back in 3 to 12 s and the PC gets the new token |
| Shizuku restarted while LinkForge is in the background | Back 2 s after the screen lock |
| LinkForge force stopped and opened again, APK updated | Pro Mode starts again by itself |
| Service ended as soon as it starts | The server starts directly after 8 to 10 s |
| Shizuku or LinkForge ended with the direct server | The server ends too (0.4 s after Shizuku) |
| Server ended soon after a start | "Did not start" and no endless restart; "Activate" works again |
| Phone screen on the PC | Opens without the screen-sharing request |

On Android 17, Shizuku offers its service only to an app that starts or comes to
the front. LinkForge always runs in the background, so it now asks for it with
the same request as Shizuku's `rish`: a few times after Shizuku stops or the app
opens, and once more at each screen lock and unlock.

The ended service was forced with a script. Reports about Shizuku describe it on
Xiaomi HyperOS (RikkaApps/Shizuku issues 2800 and 2871); no such phone was tried.
Also not tried: starting Shizuku with wireless debugging, a phone restart, root,
Sui and Shizuku forks.

The 0.1.13 installer was tried on 2026-12-24 in a folder of its own: a silent
install, the same installer over the running program, and the uninstall. Not
tried: "Update now" from 0.1.12, and the final APK on the phone, which was not
connected; the same code was tested there the day before as version 0.1.12.

## Missing before a public release

- Device verification on a Linux PC and on Android 11-16 phones.
- The update from GitHub in the phone app, which needs a newer release to run.
- Code signing for the Windows bundle and the APK.
- Store metadata and screenshots that match the current window.

Decided: the daemon starts with the desktop session through the window. The
Windows installer adds a per-user `Run` entry for `linkforge-desktop.exe
--background`, and the window starts the daemon next to it. There is no
service, so nothing needs administrator rights.
