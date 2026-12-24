# LinkForge

Your phone on your desk, without the cloud.

LinkForge links one Windows 11 or Linux desktop with one Android phone over the
local network. There is no account, no relay and no telemetry. A daemon on the
desktop owns the identity and the network session; a thin desktop window shows
the state; the Android app pairs with a QR code and keeps the link alive.

It runs on a Windows 11 PC with a Redmi Note 10S. "Not tried yet" in the table
below marks what compiles and passes its tests but has not run on the phone.

## Install

Download the files from the
[0.1.13 release](https://github.com/shadyMUI/linkforge/releases/tag/v0.1.13):

| File | For |
|---|---|
| `LinkForge_0.1.13_x64-setup.exe` | Windows |
| `LinkForge_0.1.13_android.apk` | Android phone |
| `linkforge-shell.dex` | Pro Mode shell server (`enable-pro --dex`) |

The 0.1.13 release has the Windows installer, the Android APK and the Pro
Mode dex. Linux packages are built separately by the Linux packages workflow
(see `docs/RELEASE.md`).

1. Install LinkForge on the PC and on the phone, both on the same Wi-Fi.
2. On the PC choose "Show the QR code", then scan it with the phone app.
3. In the phone app turn on the permissions you want. "Stay connected" lifts
   Android's battery limits, so the link holds while the screen is off.

Windows may show a SmartScreen warning because the installer is unsigned.

## What works today

| Area | State |
|---|---|
| Pairing | QR code, single-use secret, Ed25519 identity, fingerprint pinning |
| Session | QUIC over TLS 1.3 with mutual certificates, local network only |
| Discovery | mDNS advertisement and browsing on the local link |
| Desktop daemon | `run`, `pair`, `status`, `enable-pro`; JSON over a local IPC pipe |
| Desktop window | Phone and its state on the left, one section at a time on the right. Light and dark, keyboard shortcuts `Ctrl+1` to `Ctrl+7` |
| Languages | English, Italian, German, Spanish and French in the window, the phone app, the mirror window and the Windows installer. Everything follows the system; the PC has a choice in Settings, and Android 13 and later have one in the app's system settings |
| Beside the clock | Closing the window keeps LinkForge running as an icon. On Windows its right button opens a card with the battery, the latest notifications, the music, quick controls and the button for the phone screen; Linux has a menu. "Quit" ends everything |
| Reconnection | The phone keeps the link while its screen is off and returns by itself when it breaks, with no time limit. "Disconnect" stays disconnected. After a phone reboot it starts the link again by itself when the last desktop was connected |
| Phone state | Battery, Wi-Fi, Do not disturb, ring mode and volume. "Find phone" rings it for up to 120 seconds (30 by default) |
| Wallpapers | The small phone shows the lock screen picture and the left side the home screen picture, darkened for readability. Needs All files access on the phone |
| Apps | The phone's apps with their icons; a click opens one on the phone and in the mirror window. In Pro Mode a click opens the app in its own live window, so several apps work at the same time; the "Open app windows" list closes each one |
| PC control | From the phone: the Windows PC screen as JPEG pictures, tap, drag, two-finger scroll, right click, the Android keyboard, a shortcuts menu with Ctrl, Shift, Alt and Win combinations, pinch zoom and pan. The picture has all the pixels of the PC ("Sharp") or 1280 px for slow Wi-Fi ("Light"). Full screen turns the phone on its side and leaves only a bubble for the shortcuts and the keyboard. A tap on a text field zooms to it, opens the keyboard and follows the text while you type. Windows PCs only. Tried on the Redmi Note 10S, two-finger gestures included |
| Updates | Until the Play Store signs the app: the desktop window and the phone app check GitHub at start and every 60 minutes, verify the SHA-256 and install the new release. On the PC click "Update now"; on the phone confirm in Android's installer (allow installs from LinkForge once) |
| Calls | Recent calls, dial, answer and decline. Audio stays on the phone; call audio over Bluetooth HFP is not connected to the app. Tried on the emulator with simulated calls; calls over a real SIM are not tried yet |
| Media | Play, pause and skip the phone's player, and move in the track. Play and pause were tried with the LineageOS player; some players ignore the move in the track |
| Clipboard | Shared text and images with a switch. On Windows, content that a password manager marks as secret is not sent; Linux does not read that mark yet. Images up to 8 MiB |
| Pro Mode | ADB client, UID 2000 Java shell server, virtual display with an H.264 encoder, single-app windows, input and screen off. The clipboard uses the normal session. The phone can also start it with Shizuku, without a PC, and starts the shell server again by itself when Shizuku comes back if Pro Mode was already on. On phones that end the Shizuku service at once, it starts the server directly. Both apps have an in-app guide page; the same guide is on the site in `site/pro-mode.html` |
| Mirroring | `video-player` window with winit + wgpu, Media Foundation decoding on Windows, FFmpeg software decoding on Linux when built with the `ffmpeg` feature, input mapping, drag and drop, and a bar with Back, Home, Recents, Keep on top, Screen off and Full screen. Several Pro Mode windows can stay open together, each with its own app, and each closes its own phone session |
| Notifications | Phone listener service, snapshot over the session, live list, reply and dismiss in the desktop window |
| Messages | SMS conversation list, thread view and send from the desktop window, to a contact or to a typed number. Long SMS are sent as multiple parts and the composer shows the part count. MMS is not supported |
| Photos | Gallery grid in the desktop window, with 320 px WebP thumbnails, a full-size viewer, and save or copy of the original to the PC |
| Files | Browse phone folders and upload files, or drag them from the PC into the LinkForge or mirror window. Several files can be selected and saved to `Downloads` together, and several PC files can be sent in one queue. Each file has a menu to rename, delete, download to a folder you choose, or copy to `Downloads\LinkForge`. A failed download keeps its `.part` file and the next try resumes from it |
| Call audio | `bt-hfp` crate, feature-gated: WASAPI on Windows, BlueZ + PipeWire on Linux. Not connected to the daemon or the window yet |

The phone screen opens from the window, but it is a separate window with its
own decoder, not a view inside the Tauri page. Embedding it in the main window
needs a different renderer and is not done yet.

## Privacy

- No cloud service, no account and no analytics.
- Discovery uses mDNS on the local link only.
- QUIC connects only to addresses from the QR code, from mDNS or from pinned
  peers. `core-net` refuses every address outside the local network.
- The only connection outside the local network is the update check: both apps
  ask GitHub for new releases at start and every 60 minutes, and download one
  when you choose to update. GitHub sees your IP address; no personal data is
  sent.
- The pairing secret exists only in the QR code and in memory. The desktop
  stores the fingerprint of the phone's key, not the secret.
- `LINKFORGE_STATE_DIR` selects portable mode: identity and pins go to files
  in that directory instead of the OS keyring.

## Repository

```text
crates/core-proto      Protobuf schema, framing, limits
crates/core-crypto     Ed25519 identity, pairing, certificates, BLAKE3
crates/core-net        QUIC endpoint, discovery, sessions, channels
crates/core-uniffi     Kotlin bindings for the Android app
crates/adb-client      ADB over USB/TCP for Pro Mode
crates/video-player    Mirroring window and decoders
crates/bt-hfp          Optional Bluetooth HFP call audio
crates/desktop-daemon  Resident daemon, IPC, Pro Mode, mirroring
apps/desktop           Tauri v2 shell and React UI
android                Kotlin companion app
android-shell-server   Java dex that runs as UID 2000
docs                   Architecture and protocol changelog
```

## Build the desktop side

Requirements: Rust (stable, 1.85 or newer), Node 20 or newer, and the Tauri v2
system packages for your OS.

```bash
cargo build --release -p desktop-daemon
cd apps/desktop/ui && npm ci && npm run build
cd ../src-tauri && cargo tauri build     # needs: cargo install tauri-cli --version "^2"
```

Without the Tauri CLI you can still run the two processes separately:

```bash
cargo run -p desktop-daemon -- run
cd apps/desktop/ui && npm run dev        # then start the Tauri shell in dev mode
```

The UIs read the daemon over `\\.\pipe\linkforge-daemon-v1` on Windows or
`$XDG_RUNTIME_DIR/linkforge-daemon-<user>.sock` on Linux. Start the daemon
first when you run the two separately; the packaged window starts it for you.

## Build the Android side

Requirements: JDK 17, Android SDK 36, Android NDK, `cargo-ndk`, and the
generated Kotlin bindings. Gradle builds the Rust core for three ABIs before
packaging:

```bash
cd android
./gradlew :app:assembleDebug
# Kotlin only, no NDK:
./gradlew :app:compileDebugKotlin -Plinkforge.skipRust
```

The Pro Mode dex is a separate Gradle project:

```bash
cd android
./gradlew -p ../android-shell-server buildDex verifyDexBudget
```

The Pro Mode dex was verified with JDK 17 and the Android SDK: `buildDex`
succeeds and stays under the 150 KB budget.

## Check the source

```bash
cargo check --workspace --all-targets
cargo clippy --workspace --all-targets -- -D warnings
cargo test -p core-proto -p core-crypto -p core-net -p core-uniffi \
  -p desktop-daemon -p linkforge-desktop -p adb-client -p video-player \
  -p bt-hfp -- --test-threads=1
cargo test -p bt-hfp --features bt-hfp
```

## Measured on this machine

Windows 11, release profile, empty state directory, daemon only:

| Metric | Value |
|---|---|
| Daemon ready (first `status` answer) | 308-310 ms over three runs |
| Idle working set after 5 s | 15.4-15.6 MiB (16,195,584-16,310,272 bytes) |
| Binary size | 13.3 MB (13,313,024 bytes) |

These cover the daemon, not the desktop window. The first run
after a build is slower (2.0 s and 6.6 s); the cause was not established. Cold start to an
interactive window, mirroring latency and phone battery drain are not measured.

## Troubleshooting

### Notifications or remote control stop after a while

Symptom: the phone app asks again for notification access or for the
accessibility service, even though both were on. Turning them off and on
fixes it until the next time.

Cause: Android, and Xiaomi's HyperOS/MIUI above all, ends apps in the
background. A force-stop removes LinkForge from the accessibility services
and leaves the notification listener unbound. A plain process death leaves
the accessibility service marked as crashed ("Not working"). Android binds
neither again by itself. Other apps that use accessibility, such as auto
clickers, have the same problem.

Fix, in 0.1.1 and later: when the app starts it checks both services. It
binds the notification listener again without any extra permission. It turns
the accessibility service back on only if you had it on, and only with a
permission that you grant once over ADB, with USB debugging on:

```powershell
adb shell pm grant com.linkforge.app android.permission.WRITE_SECURE_SETTINGS
```

If you turn the service off yourself in Settings, LinkForge leaves it off.
Tried on a Xiaomi 12 with HyperOS 3 (Android 15): force-stop and process
death, then the app opened again.

The repair runs when LinkForge starts, and HyperOS does not restart it by
itself. To keep it running:

- Settings > Apps > LinkForge: turn on **Autostart** and set **Battery saver**
  to **No restrictions**.
- Lock LinkForge in the recent apps (long press, padlock).
- Leave LinkForge out of the Security app's cleanup.

In 0.1.0 and earlier the repair is not there: open LinkForge and turn the
switches off and on again.
[dontkillmyapp.com](https://dontkillmyapp.com/xiaomi) lists the settings for
other phone makers.

## Known limits

- PC control needs a Windows PC; the Linux daemon answers "Screen control is only available on a Windows PC." The phone shows the picture as JPEG frames (up to 2560 px longest edge, about 8-10 a second, unchanged screens are not resent) and sends input over the control channel. The zoom to the text needs a program that tells Windows where its text cursor is: Chrome, Edge, the Windows search box and classic text boxes do. In other programs the Keyboard button zooms to the last tap. Slow Wi-Fi and a PC with two monitors are still untested.
- The HFP backend has not run on a device.
- The Linux packages were only tried on a virtual screen, without a phone.
  They need a keyring service such as GNOME Keyring or KWallet.
- The Windows installers under `target/release/bundle/` are unsigned, so
  SmartScreen warns on first run. The Android APK is a release build
  signed with a debug key.
- Photos shows the original in the viewer when it is up to 16 MiB, otherwise
  a 1024 px preview. Save to PC writes the original file, up to 64 MiB.
- Clipboard images are sent as PNG from the PC, or JPEG when a large photo
  does not fit (up to 8 MiB and 25 MP; larger photos are scaled down). Photo
  files copied in Explorer are sent as images too. The phone sends PNG, JPEG or
  WebP up to 8 MiB. Android 10 and later only lets the phone read its
  clipboard while the app is in the foreground, so phone-to-PC stays a button
  in the app.
- Screen off in Base Mode blacks out the phone with a full-screen overlay and
  blocks touches; the display itself stays awake so Android keeps the screen
  capture alive. The mirror window shows black. Pro Mode also puts the real
  display to sleep.
- Files needs All files access on the phone. Without it the panel shows a
  hint. Copies run one file at a time. A folder shows its first 2000 entries,
  and the panel says so when there are more. Uploads go to
  the folder shown in the panel. Rename and delete change the phone directly;
  a deleted folder also loses its content.
- Pro Mode windows type only what an Android key layout can type: emoji and
  non-Latin letters are skipped. At most 32 Pro sessions can be open together.
- Contacts and Calls each need their own permission on the phone. Every
  permission is optional and has its own button in the phone app.
- Messages needs SMS access on the phone. LinkForge is not the default SMS
  app; Android itself adds the texts to the phone's message history. That was
  not checked on a phone.

See `docs/ARCHITECTURE.md` for the binding specification and
`docs/RELEASE.md` for packaging steps.

## License

MIT OR Apache-2.0. See `LICENSE-MIT` and `LICENSE-APACHE`.
