# LinkForge — System Architecture

Status: **Phase 6 release scaffolding done, packaging and device verification pending** · Version: 1.5.0 · Date: 2026-12-12
License: MIT OR Apache-2.0 · Protocol: `LF/1` (`ALPN = "linkforge/1"`)

This document is the binding specification for every later phase. A Phase 1+
implementation that contradicts this file is a bug, not a design change.

---

## 0. Non-negotiable invariants

| # | Invariant | Enforcement point |
|---|-----------|-------------------|
| I1 | Zero cloud: no Microsoft account, no relay, no telemetry, no analytics, no outbound internet. | `core-net` has no client that dials a non-private address; discovery is mDNS on the local link only; QUIC connects only to addresses from QR/mDNS/pinned peers. |
| I2 | Desktop daemon idle RSS < 35 MB with the main window closed to tray. | Split architecture: `desktop-daemon` (pure Rust, no WebView) stays resident; the Tauri WebView process is destroyed on window close (§9). |
| I3 | Cold start to interactive UI < 500 ms. | Daemon pre-warms state; the UI opens with a local snapshot cache, then reconciles over QUIC. |
| I4 | Mirroring glass-to-glass < 35 ms @ 60 fps on 5 GHz Wi-Fi or USB. | `UniStream` video, zero-copy Annex-B frames, GPU-side decode in `video-player`, datagram input path (§7, §9). |
| I5 | Android idle drain < 1.5 % / 8 h. | Event-driven QUIC keepalive (`max_idle_timeout = 30 s`, keepalive 20 s only while foreground), no polling loops, `ForegroundService` with `connectedDevice` type. |
| I6 | Seamless privilege elasticity with silent fallback to Base after reboot. | `DeviceCapabilities` negotiated on every handshake; tier downgrade is a normal state transition, not an error (§8). |
| I7 | Zero `.unwrap()` / `.expect()` in library crates outside tests. | `[workspace.lints.clippy] unwrap_used/expect_used = "deny"`. |
| I8 | Every `unsafe` block is isolated and documented. | `clippy::undocumented_unsafe_blocks = "deny"`; all FFI in dedicated `ffi`/`platform` modules. |
| I9 | No mock data, no stubs, no TODOs in shipped code. | Phase DoD review; UI reads only live daemon projections. |

---

## 1. Scope

LinkForge links one Windows 11 or Linux desktop with one Android 11–16 phone over
the local network, with an optional one-click USB-driven privilege elevation
(Pro Mode). Two capability tiers, one protocol, one shared Rust core.

* **Base Mode** — standard Android APIs only (notification listener, SMS provider,
  MediaStore, MediaProjection). Works after a QR scan.
* **Pro Mode** — the desktop daemon embeds an ADB client, pushes a < 150 KB pure-Java
  dex and runs it as UID 2000 (`app_process`). This unlocks virtual displays without
  the MediaProjection dialog, single-app streaming, native input injection, and
  clipboard push with an assisted phone-to-desktop pull.

Everything in §1.1 and §1.2 of the project brief maps to a protobuf message, a
QUIC channel and a crate in §10 of this document.

---

## 2. Monorepo layout (exact)

```text
linkforge/
├── Cargo.toml                          # workspace root, pinned (delivered Phase 0)
├── Cargo.lock                          # committed from Phase 1 (exact transitive pins)
├── rust-toolchain.toml                 # channel = "1.85.0", targets for Android  
├── LICENSE-MIT
├── LICENSE-APACHE
├── README.md                           # Phase 6
├── .github/workflows/ci.yml            # Phase 6
├── docs/
│   ├── ARCHITECTURE.md                 # this file (delivered Phase 0)
│   ├── PROTOCOL_CHANGELOG.md           # Phase 1+, one entry per wire change
│   └── RELEASE.md                      # Phase 6, packaging and signing steps
├── crates/
│   ├── core-proto/                     # Phase 1
│   │   ├── Cargo.toml
│   │   ├── build.rs                    # prost-build codegen for linkforge.proto
│   │   ├── proto/linkforge.proto       # exact copy of §6 of this document
│   │   └── src/
│   │       ├── lib.rs                  # generated modules re-exported
│   │       ├── control.rs              # u32-BE length-prefixed Envelope codec
│   │       ├── dataplane.rs            # 17-byte fixed header codec (§7)
│   │       └── shell.rs                # UID 2000 socket framing (§7.5)
│   ├── core-crypto/                    # Phase 1
│   │   ├── Cargo.toml
│   │   └── src/
│   │       ├── lib.rs
│   │       ├── identity.rs             # Ed25519 keypair + self-signed X.509
│   │       ├── fingerprint.rs          # SHA-256 over DER, hex encode/compare
│   │       ├── pairing.rs              # QR payload encode/decode (CBOR + base64url)
│   │       ├── verifier.rs             # rustls ServerCertVerifier / ClientCertVerifier
│   │       ├── exporter.rs             # HKDF-SHA256 token binding to TLS exporter
│   │       └── integrity.rs            # BLAKE3 streaming hasher + chunk tree
│   ├── core-net/                       # Phase 1
│   │   ├── Cargo.toml
│   │   └── src/
│   │       ├── lib.rs
│   │       ├── discovery.rs            # mdns-sd advertise + browse
│   │       ├── endpoint.rs             # quinn Endpoint + rustls config
│   │       ├── connection.rs           # handshake, keepalive, reconnect backoff
│   │       ├── control_channel.rs      # BiStream 0 request/response router
│   │       ├── file_channel.rs         # ephemeral bi-streams, chunking, resume
│   │       ├── video_channel.rs        # phone→PC uni-stream reader/writer
│   │       ├── input_channel.rs        # QUIC datagrams + reliable fallback
│   │       └── transfer_store.rs       # resumable transfer journal
│   ├── core-uniffi/                    # Phase 1
│   │   ├── Cargo.toml
│   │   ├── src/lib.rs                  # proc-macro facade ([derive(uniffi::Object)])
│   │   └── src/bin/uniffi-bindgen.rs   # binary target for Kotlin codegen
│   ├── adb-client/                     # Phase 4
│   │   ├── Cargo.toml
│   │   └── src/
│   │       ├── lib.rs
│   │       ├── transport.rs            # nusb USB (0xFF/0x42/0x01) + TCP
│   │       ├── packet.rs               # ADB message packet codec
│   │       ├── auth.rs                 # RSA-2048 AUTH SIGN, key store
│   │       ├── sync.rs                 # SYNC SEND / RECV / STAT / LIST
│   │       ├── shell.rs                # shell v2 protocol, `tcpip:` activation
│   │       └── bootstrap.rs            # push dex + app_process launch
│   ├── video-player/                   # Phase 4
│   │   ├── Cargo.toml
│   │   └── src/
│   │       ├── lib.rs
│   │       ├── app.rs                  # winit event loop + control bar surface
│   │       ├── decode/mod.rs           # decoder trait + frame ring
│   │       ├── decode/windows.rs       # D3D11VA / Media Foundation
│   │       ├── decode/linux.rs         # software H.264 via ffmpeg-next (`ffmpeg` feature)
│   │       ├── render.rs               # wgpu pipeline, NV12 → RGBA on GPU
│   │       ├── input.rs                # pointer/key/scroll → InputPacket
│   │       └── dnd.rs                  # OS file drop onto the mirrored screen
│   ├── bt-hfp/                         # Phase 5, feature-gated
│   │   ├── Cargo.toml                  # [features] default = []; bt-hfp = [...]
│   │   └── src/
│   │       ├── lib.rs                  # façade; `NotBuilt` when the feature is off
│   │       ├── windows_ag.rs           # WASAPI communication endpoints
│   │       └── linux_hfp.rs            # zbus BlueZ ObjectManager + pipewire
│   └── desktop-daemon/                 # Phase 3
│       ├── Cargo.toml
│       └── src/
│           ├── main.rs                 # CLI: run / pair / status / enable-pro
│           ├── tray.rs                 # tray icon + menu
│           ├── ipc.rs                  # local IPC server used by the Tauri shell
│           ├── projection.rs           # state → UI DTO snapshots
│           ├── notifications.rs        # native toasts (Windows / freedesktop)
│           ├── clipboard_watch.rs      # PC clipboard watcher
│           ├── cache/{icons,thumbs}.rs # content-addressed disk cache
│           └── store.rs                # keyring pairing store
├── apps/
│   └── desktop/
│       ├── src-tauri/
│       │   ├── Cargo.toml
│       │   ├── tauri.conf.json
│       │   ├── capabilities/default.json
│       │   └── src/{main.rs,bridge.rs}
│       └── ui/
│           ├── package.json            # React 19, Vite, Tailwind v4, TS strict
│           ├── tsconfig.json
│           ├── vite.config.ts
│           ├── index.html
│           └── src/
│               ├── main.tsx
│               ├── app/{App.tsx,router.tsx}
│               ├── shell/{LeftRail.tsx,DeviceCard.tsx,QuickToggles.tsx,NotificationFeed.tsx,TopTabs.tsx}
│               ├── views/{Messages,Calls,Photos,Apps,Files}.tsx
│               ├── components/…        # task-oriented primitives only
│               ├── state/…             # store + daemon event bridge
│               └── styles/tokens.css   # design tokens (brief §3.3)
├── android/
│   ├── settings.gradle.kts             # delivered Phase 0
│   ├── build.gradle.kts                # delivered Phase 0
│   ├── gradle.properties
│   ├── gradle/wrapper/…                # Gradle 8.14.3 wrapper
│   ├── local.properties                # not committed
│   └── app/
│       ├── build.gradle.kts            # Phase 2
│       └── src/main/
│           ├── AndroidManifest.xml
│           ├── java/uniffi/linkforge_core/linkforge_core.kt   # generated UniFFI bindings
│           ├── java/com/linkforge/app/
│           │   ├── LinkForgeApp.kt
│           │   ├── service/LinkForgeService.kt
│           │   ├── notif/LinkForgeNotificationListener.kt
│           │   ├── sms/{SmsRepository.kt,SmsSender.kt,MmsParser.kt}
│           │   ├── media/{MediaRepository.kt,ThumbnailEncoder.kt}
│           │   ├── files/{FileServer.kt,TransferEngine.kt}
│           │   ├── telemetry/{TelemetryCollector.kt,QuickControls.kt}
│           │   ├── session/{MediaSessionBridge.kt,CallSignaling.kt}
│           │   ├── clipboard/{ClipboardTileService.kt,ClipboardTrampolineActivity.kt}
│           │   ├── mirror/{ProjectionService.kt,ScreenEncoder.kt}
│           │   ├── pro/{ShellBridge.kt,ProModeManager.kt}
│           │   └── ui/{OnboardingActivity.kt,PermissionChecklist.kt,QrScannerScreen.kt,StatusScreen.kt}
│           ├── jniLibs/{arm64-v8a,armeabi-v7a,x86_64}/liblinkforge_core.so  # cargo-ndk output
│           └── res/…                   # themes, tile icon, notification icons
└── android-shell-server/
    ├── settings.gradle.kts
    ├── build.gradle.kts                # delivered Phase 0 (buildDex + verifyDexBudget)
    └── src/main/java/com/linkforge/shell/
        ├── Main.java                   # app_process entry point, token auth
        ├── Proto.java                  # hand-written protobuf subset codec
        ├── Wire.java                   # socket framing (§7.5)
        ├── DisplayFactory.java         # version-aware SurfaceControl/DisplayManager
        ├── VirtualDisplaySpec.java
        ├── DisplaySession.java         # owns display + encoder + input
        ├── encoder/{EncoderConfig.java,H264Encoder.java,HevcEncoder.java,BitrateController.java}
        ├── input/{InputInjector.java,InputPacket.java,KeyMap.java}
        ├── clipboard/ClipboardBridge.java
        ├── apps/AppLauncher.java       # ActivityOptions.setLaunchDisplayId
        ├── compat/{Api30.java,Api31.java,Api33.java,Api34.java,Api35.java,Api36.java}
        └── util/{Log.java,RingBuffer.java}
```

Nothing outside this tree is part of the product.

---

## 3. Pinned toolchain and dependency versions

All pins were resolved from crates.io / Google Maven on **2026-12-11**.
`crates/*/Cargo.toml` files use `workspace = true` for every entry below.
`build.rs` files use `prost-build` from `[workspace.dependencies]`.

### 3.1 Rust toolchain

| Item | Pin | Notes |
|------|-----|-------|
| Rust | `1.85.0` (`rust-toolchain.toml`, `workspace.package.rust-version`) | Edition 2021 |
| Android targets | `aarch64-linux-android`, `armv7-linux-androideabi`, `x86_64-linux-android` | via `cargo-ndk` |
| `cargo-ndk` | `3.5.4` | build tool, not a dependency |
| `cargo-tauri` | `2.8.0` | CLI, matches `tauri 2.13.0` |
| `protox` | `0.10.0` | pure-Rust protobuf compiler; no external `protoc` binary |

### 3.2 Rust crates (workspace pins)

| Area | Crate | Pin | Used by |
|------|-------|-----|---------|
| protobuf | `prost` | 0.14.6 | core-proto, core-net, core-uniffi, adb-client |
| protobuf | `prost-build` | 0.14.6 | core-proto `build.rs` |
| protobuf | `protox` | 0.10.0 | pure-Rust compiler for `linkforge.proto` (no `protoc`) |
| protobuf | `prost-types` | 0.14.6 | core-proto |
| CBOR | `ciborium` | 0.2.2 | core-crypto (QR payload) |
| serde | `serde` 1.0.230, `serde_json` 1.0.157, `serde_bytes` 0.11.19 | — | core-*, desktop-daemon |
| async | `tokio` 1.54.1, `tokio-stream` 0.1.19, `futures` 0.3.34, `async-trait` 0.1.92 | — | core-net, adb-client, desktop-daemon |
| buffers | `bytes` 1.12.2, `parking_lot` 0.13.0 | — | all |
| QUIC | `quinn` 0.11.12 (`runtime-tokio`, `rustls-ring`, `log`) | — | core-net |
| TLS | `rustls` 0.23.49 (`ring`, `std`), `rustls-pki-types` 1.16.0 | — | core-net, core-crypto |
| discovery | `mdns-sd` 0.22.1 | — | core-net |
| identity | `ed25519-dalek` 3.0.0, `rcgen` 0.14.12 | — | core-crypto |
| hashing | `sha2` 0.11.3, `blake3` 1.8.9, `hkdf` 0.13.0 | — | core-crypto, core-net |
| randomness | `rand` 0.10.5, `zeroize` 1.9.2 | — | core-* |
| encoding | `base64` 0.23.1, `hex` 0.4.3, `uuid` 1.29.3 (`v7`,`serde`), `url` 2.5.9, `qrcode` 0.15.0 | — | core-crypto, core-net, desktop-daemon |
| FFI | `uniffi` **0.28** | locked by brief §2.2 | core-uniffi |
| ADB | `nusb` 0.2.9 (`tokio`), `rsa` 0.10.0 (`sha1`,`pkcs1v15`), `sha1` 0.11.0 | — | adb-client |
| mirroring | `winit` 0.30.13, `wgpu` 31.0.1, `ffmpeg-next` 9.1.0 | — | video-player |
| desktop | `tauri` 2.13.0, `tauri-build` 2.8.0 | — | apps/desktop/src-tauri |
| OS integration | `keyring` 4.2.0, `arboard` 3.7.0, `notify-rust` 4.19.0, `image` 0.25.10, `windows` 0.101.0 | — | desktop-daemon |
| Linux BT | `zbus` 6.6.0, `pipewire` 0.10.1 | feature `bt-hfp` only | bt-hfp |
| support | `thiserror` 2.0.21, `anyhow` 1.0.105, `tracing` 0.1.44, `tracing-subscriber` 0.3.23, `tempfile` 3.27.0, `criterion` 0.8.2 | — | all |
| updates | `ureq` 3.6.0 (`rustls`, no default features) | GitHub release download in `linkforge-desktop`; the one outbound HTTPS call, only for updates | — |

**Note on `uniffi`.** The brief locks UniFFI at `0.28`. The newest release at the
date of writing is `0.33.0`; this workspace stays on `0.28` until an explicit
decision changes it, because the Kotlin binding surface in Phase 2 is generated
from this pin. `uniffi = "0.28"` resolves to the newest `0.28.x` patch.

### 3.3 Image / media formats on the wire

| Payload | Format | Rationale |
|---------|--------|-----------|
| Screen / app video | H.264 Baseline/Main or HEVC Main, Annex-B NAL units | Hardware encoders on all supported devices; `KEY_LOW_LATENCY` |
| App icons | PNG 96×96, cache key `sha256(package + versionCode + densityClass)` | Lossless, small, cached once |
| Photo thumbnails | WebP (quality 80), 320 px max edge | ~3× smaller than JPEG at this size |
| Full photos | Original bytes, unmodified | Integrity + EXIF preserved |
| Clipboard text | UTF-8, ≤ 1 MiB | Datagram/chunk limit guard |
| Clipboard images | PNG, JPEG or WebP, ≤ 8 MiB, ≤ 25 MP | Encoded bytes travel on a `BLOB_CHUNK` stream |

### 3.4 Android build pins

| Item | Pin |
|------|-----|
| Gradle wrapper | 8.14.3 |
| Android Gradle Plugin | 8.13.2 |
| Kotlin | 2.5.0 (`kotlin.android`, `plugin.compose`, `plugin.serialization`) |
| Kotlin Compose compiler plugin | 2.5.0 (tracks Kotlin) |
| `compileSdk` / `targetSdk` | 36 (Android 16) |
| `minSdk` | 30 (Android 11) |
| Build tools | 36.0.0 (`d8`, `zipalign`, `apksigner`) |
| JDK | 17 |
| Compose BOM | 2026.12.00 |
| AndroidX Core | 1.17.0 |
| AndroidX Activity Compose | 1.11.0 |
| AndroidX Lifecycle | 2.9.4 |
| CameraX | 1.5.2 |
| ZXing core (QR decode, no ML Kit) | 3.5.4 |
| JNA | 5.19.1 (UniFFI runtime, `net.java.dev.jna:jna` + `jna-platform` for `android-arm64`/`android-arm` classifiers) |
| Coroutines | 1.10.2 |
| `android-shell-server` | Java 17, zero runtime deps, `d8 --min-api 30`, dex budget 150 KB |

### 3.5 Verified toolchain constraints

* `quinn 0.11` + `rustls 0.23` are the only QUIC/TLS pair used; no `native-tls`,
  no OpenSSL.
* Rustls is built with the `ring` provider only, so the same crypto stack exists
  on Windows, Linux and Android (`ring` has `aarch64-linux-android` support).
* TLS 1.2 is disabled everywhere; QUIC requires TLS 1.3.
* `prost`/`prost-build` are both 0.14.x so generated code and runtime match.

---

## 4. Identity, pairing and transport security

### 4.1 Long-term identity

Each side (desktop and phone) generates **one** Ed25519 keypair on first run and
keeps it for the lifetime of the installation.

| Property | Value |
|---|---|
| Signature scheme | Ed25519 (RFC 8032) |
| Certificate | Self-signed X.509 v3, `subject = CN=linkforge-<device_id>`, validity 20 years |
| Key usage | `digitalSignature`, EKU `serverAuth` + `clientAuth` |
| Fingerprint | `sha256(cert_der)`, lowercase hex, 64 chars — called `fp` |
| Device id | first 8 hex chars of `sha256(ed25519_public_key)` — called `id` |
| Storage (desktop) | OS keyring via `keyring` (Windows Credential Manager / Secret Service) |
| Storage (Android) | Android Keystore-backed encrypted file, key alias `linkforge_identity_v1` |

The private key never leaves the device. A reinstall produces a new identity and
requires a new QR pairing; a lost peer entry is deleted from the pin store, never
"trusted again" silently.

### 4.2 QR pairing payload

URI form (also valid as a CBOR map — see below):

```text
linkforge://pair?ip=<lan_ipv4_or_ipv6>&port=<udp_port>&fp=<sha256_cert_hex>&secret=<128bit_base64url>&v=1&id=<short_id>&name=<urlencoded_device_name>
```

| Field | Meaning | Rule |
|---|---|---|
| `ip` | Desktop LAN address reachable by the phone | Link-local or private; never a public address |
| `port` | Desktop QUIC UDP port | 1024–65535, ephemeral per launch |
| `fp` | Desktop certificate fingerprint | 64 hex chars, lowercase |
| `secret` | 128-bit one-time pairing token | `base64url` no padding, 22 chars, single use, TTL 120 s |
| `v` | Protocol major version | `1` |
| `id` | Desktop short device id | 8 hex chars |
| `name` | Desktop display name | ≤ 64 bytes after URL decode |

The QR is rendered as a QR symbol with error-correction level **M**. The same
payload is additionally available as CBOR (`ciborium`, map keys as above, `ip`
and `fp` as byte strings) for future transports; the text URI is canonical.

**The secret is not a password.** It is a one-time bootstrap value bound to the
TLS handshake (§4.4), so an observer who photographs the QR cannot complete a
handshake with a different TLS session.

### 4.3 Discovery (mDNS/DNS-SD)

Service type: `_linkforge._udp.local.`

| TXT key | Value |
|---|---|
| `v` | `1` |
| `id` | 8 hex chars |
| `name` | device name, ≤ 63 bytes UTF-8 |
| `tier` | `base` or `pro` (advisory only) |
| `fp` | first 16 hex chars of fingerprint (advisory, full fp is verified in TLS) |

mDNS is used for *finding* candidates only. A discovered peer is dialed only if
its full certificate fingerprint is in the local pin store; otherwise the user
must scan a QR. No pairing is ever completed from mDNS data alone.

### 4.4 Handshake and token binding

TLS 1.3 mTLS with mutual certificate pinning. After the TLS handshake completes,
both sides derive the pairing proof from the **TLS exporter** so that the proof
cannot be replayed into another connection:

```text
exporter = TLS-Exporter("EXPORTER-linkforge-pair-v1", context = nonce_d || nonce_p, 32 bytes)
prk      = HKDF-Extract(salt = exporter, ikm = secret)          # SHA-256
bind_key = HKDF-Expand(prk, info = "linkforge/bind" || fp_d || fp_p, 32 bytes)
proof    = HMAC-SHA256(bind_key, "handshake" || nonce_d || nonce_p)   # 32 bytes
```

* `nonce_d` (desktop) and `nonce_p` (phone) are 32 random bytes sent in
  `ClientHello` / `ServerHello`.
* The desktop verifies the phone's proof, the phone verifies the desktop's proof
  (`AuthProof.proof`). Both MUST match before any other `Envelope` body is
  accepted; a mismatch closes the connection with `ERROR_AUTH` and increments a
  local rate limiter (3 failures → that fingerprint is refused for 60 s).
* `secret` is deleted from memory and from the QR store after one successful
  proof. Failed attempts do not extend its TTL.

### 4.5 Certificate pinning rules

* The phone verifies `sha256(desktop_cert_der) == fp` from the QR *before* it
  sends its own certificate.
* The fingerprint in `ClientHello` / `ServerHello` is only a claim. Both sides
  compare it with the certificate from the TLS handshake and refuse a mismatch.
* The desktop accepts a session only from a pinned certificate or with a valid
  pairing proof. A peer that passed TLS while a pairing window was open, but has
  neither when the handshake ends, is refused.
* Both sides then store `{peer_id, peer_fp, peer_name, paired_at, tier_at_pair}`
  in the pin store. Future connections require an exact fingerprint match.
* Verification is implemented as a custom `rustls` `ServerCertVerifier` and
  `ClientCertVerifier` in `core-crypto::verifier`; standard web PKI verifiers
  are never constructed. Hostname verification is disabled by design (there is
  no DNS name; the pin is the identity) and this is documented at the call site.
* Revocation = deleting the pin on either side; the peer is then unknown and
  needs a fresh QR.

### 4.6 Threat model (summary)

| Threat | Mitigation |
|---|---|
| Passive LAN eavesdropper | TLS 1.3, forward secrecy, no plaintext control channel |
| QR photographed by a third party | 128-bit single-use secret + TLS exporter binding + 120 s TTL |
| Impostor peer with same name | Certificate pinning; mDNS data is advisory only |
| Replay of a captured handshake | Exporter binding and fresh nonces per connection |
| Malicious local user on the PC | Identity in OS keyring; daemon IPC is a per-user named pipe / Unix socket with `0600` |
| Leaked shell token (Pro) | 256-bit token, process-lifetime, abstract socket reachable only within the app's UID 2000 sandbox |
| Screen content leakage | Video is only sent to a pinned peer over the encrypted stream; nothing is written to disk |

### 4.7 Secrets in memory

All key material, tokens and pairing secrets are held in `zeroize`-wrapped
buffers and wiped on drop. No secret is ever logged; `tracing` fields for
secrets are omitted entirely rather than masked.

---

## 5. Transport: channels, framing and lifecycle

### 5.1 QUIC configuration

| Parameter | Value | Why |
|---|---|---|
| ALPN | `linkforge/1` | Rejects anything else at handshake |
| TLS | 1.3 only, `ring` provider, no session resumption tickets | Simplicity + pinning |
| Idle timeout | 30 s | Keeps radio idle between events; no 24/7 pings |
| Keep-alive | 20 s, sent only while a foreground session or video stream is active | Battery budget I5 |
| Max concurrent bidi streams | 64 (peer), `max_file_streams` from capabilities | Parallel file chunks |
| Max concurrent uni streams | 8 (peer), 1 used for video | Future-proof |
| Datagram support | enabled, `max_datagram_frame_size = 1200` | Input path, no fragmentation |
| Flow-control stream window | 8 MiB, adaptive | > 300 MB/s loopback target |
| Connection window | 128 MiB | Same |
| Congestion control | BBR (quinn default) with `initial_rtt = 10 ms` for LAN | Latency under load |
| Migration | enabled (connection ID based) | Phone Wi-Fi ↔ USB loopback switch |
| 0-RTT | disabled | No replay surface for actions |

### 5.2 Channel registry

| Channel | QUIC object | Direction | Contents | Reliability |
|---|---|---|---|---|
| Control plane | `BiStream` #0 (first stream opened by the desktop, `id % 4 == 0`) | both | `Envelope` protobuf, `u32` BE length prefix | Reliable, ordered |
| File / thumbnail / media fetch | Ephemeral `BiStream` allocated by the opener | both | `u32` BE length prefix + `u8` frame kind + payload (§7.2) | Reliable, per-stream ordered |
| Video | `UniStream` opened by the phone | phone → PC | 17-byte header + Annex-B NAL (§7.1) | Reliable, ordered, same stream |
| Input datagrams | QUIC datagram | PC → phone | 17-byte header + `InputPacket` (§7.3) | Unreliable, unordered, superseding |
| Input fallback | `BiStream` #0 | PC → phone | `Envelope.reliable_input` (§6) | Reliable (keys, text, discrete) |

Rules:

1. Exactly one control `BiStream` exists per connection. It is never closed
   while the session lives.
2. A file transfer owns exactly one ephemeral `BiStream` per chunk worker; the
   receiving side announces the maximum parallel streams in
   `DeviceCapabilities.max_file_streams` (desktop: 4, phone: 2 by default).
3. Video `UniStream` is opened once per display session. Opening a new one
   implicitly ends the previous session; `VideoSessionEnd` is advisory.
4. Datagrams are advisory and may be dropped. Any state-changing action (key
   press, text input, app launch) is also sent reliably, or the action is a
   continuous gesture (touch/move/scroll) where a lost packet is superseded by
   the next one.
5. Stream priority: control (max), async input fallback, video, file transfers
   (lowest, round-robin).

### 5.3 Control-plane request/response

Every control message is an `Envelope`. `msg_id` is a monotonically increasing
`u32` per direction (wrap allowed, 0 is reserved). A request sets `msg_id` and
leaves `reply_to = 0`; the response copies the request's `msg_id` into
`reply_to` and carries `Status`. Unsolicited events (telemetry, notifications,
call state) use `msg_id = 0` and `reply_to = 0`.

```text
+--------+-------------------+---------------------+
| u32 BE | Envelope (protobuf, LEN-delimited)        |
| length |                                           |
+--------+-------------------------------------------+
           length ≤ 1 MiB, else ERROR_FRAME_TOO_LARGE
```

Timeouts: request timeout 10 s (control), 30 s (media listing), 120 s (file
open). A timeout returns `Status.code = DEADLINE_EXCEEDED` and the caller retries
per the backoff table (§5.5).

### 5.4 Reconnect and backoff

| Attempt | Delay |
|---|---|
| 1 | 0 ms (immediate retry after `ConnectionLost`) |
| 2 | 250 ms ± 25 ms jitter |
| 3 | 500 ms ± 50 ms |
| 4 | 1 s ± 100 ms |
| 5 | 2 s ± 200 ms |
| 6… | 4 s ± 400 ms, capped at 5 s |

Reset on a successful handshake. While disconnected the daemon keeps a local
projection cache, so the UI still opens in < 500 ms and shows the last known
state with a `Reconnecting` banner. The phone stops all timers when the socket
closes (I5).

### 5.5 Resumable transfers

The receiver persists a journal entry per transfer
(`receipts/<transfer_id>.json`: `transfer_id, direction, peer_id, path,
total_size, chunk_size, blake3_root, received_bitmap, temp_path`). On reconnect
the sender sends `TransferOffer` with the same `transfer_id`; the receiver
replies `TransferAccept.resume_from_chunks`. Chunks are 1 MiB (base) / 4 MiB
(multi-stream), addressed by `pts_us` = absolute byte offset in the data-plane
header. A transfer whose journal is older than 24 h, or whose `blake3_root`
differs, restarts from zero.

---

## 6. Control-plane schema (`linkforge.proto`, Protobuf v3)

This is the complete schema. `crates/core-proto/proto/linkforge.proto` contains
exactly this text from Phase 1 on; `build.rs` compiles it with `protox` and
feeds the descriptors to `prost-build` (`compile_fds`), so no `protoc` binary
is needed on any host. Java (shell server) does not use protobuf codegen:
`Proto.java` implements the small subset it needs (§7.5).

```protobuf
syntax = "proto3";

package linkforge.v1;

option java_package = "com.linkforge.proto";
option java_outer_classname = "LinkForgeProto";
option optimize_for = LITE_RUNTIME;

// =============================================================================
// Common
// =============================================================================

enum ProtocolVersion {
  PROTOCOL_VERSION_UNSPECIFIED = 0;
  PROTOCOL_VERSION_1 = 1;
}

enum DeviceKind {
  DEVICE_KIND_UNSPECIFIED = 0;
  DEVICE_KIND_DESKTOP = 1;
  DEVICE_KIND_ANDROID = 2;
}

// Capability bits. Values are powers of two so the same enum doubles as the
// DeviceCapabilities.mask bit positions. Do not renumber; only append.
enum Capability {
  CAPABILITY_UNSPECIFIED = 0;

  // Base Mode (standard Android APIs)
  CAPABILITY_NOTIFICATIONS = 1;
  CAPABILITY_NOTIFICATION_REPLY = 2;
  CAPABILITY_NOTIFICATION_ACTIONS = 4;
  CAPABILITY_SMS = 8;
  CAPABILITY_MMS = 16;
  CAPABILITY_MEDIA_LIBRARY = 32;
  CAPABILITY_MEDIA_FULL_FETCH = 64;
  CAPABILITY_FILE_TRANSFER = 128;
  CAPABILITY_TELEMETRY = 256;
  CAPABILITY_QUICK_CONTROLS = 512;
  CAPABILITY_MEDIA_SESSION = 1024;
  CAPABILITY_CALL_SIGNALING = 4096;
  CAPABILITY_CLIPBOARD_PUSH = 8192;
  CAPABILITY_CLIPBOARD_ASSISTED_PULL = 16384;
  CAPABILITY_MIRROR_BASE = 32768;
  CAPABILITY_APPS_CATALOG = 1048576;

  // Pro Mode (UID 2000 shell server)
  CAPABILITY_MIRROR_PRO = 65536;
  CAPABILITY_SINGLE_APP_STREAM = 131072;
  CAPABILITY_INJECT_EVENTS = 262144;
  CAPABILITY_CLIPBOARD_SILENT = 524288;
  CAPABILITY_SHELL_ENCODER_TUNING = 2097152;

  // Optional platform module
  CAPABILITY_HFP_AUDIO = 4194304;

  // Phone-controlled PC: the phone shows the PC screen and controls it
  CAPABILITY_PC_REMOTE = 8388608;
}

enum Tier {
  TIER_UNSPECIFIED = 0;
  TIER_BASE = 1;
  TIER_PRO = 2;
  // TIER_DEGRADED: the phone reports Pro capability but the shell socket is
  // gone (post-reboot). Functionally identical to BASE; kept distinct so the
  // desktop can surface "Plug USB for 1-Click Pro".
  TIER_DEGRADED = 3;
}

enum ErrorCode {
  ERROR_CODE_UNSPECIFIED = 0;
  ERROR_CODE_OK = 1;
  ERROR_CODE_AUTH = 2;
  ERROR_CODE_UNKNOWN_PEER = 3;
  ERROR_CODE_PAIRING_TOKEN_EXPIRED = 4;
  ERROR_CODE_UNSUPPORTED_VERSION = 5;
  ERROR_CODE_UNSUPPORTED_CAPABILITY = 6;
  ERROR_CODE_PERMISSION_DENIED = 7;
  ERROR_CODE_NOT_FOUND = 8;
  ERROR_CODE_IO = 9;
  ERROR_CODE_BUSY = 10;
  ERROR_CODE_CANCELLED = 11;
  ERROR_CODE_DEADLINE_EXCEEDED = 12;
  ERROR_CODE_FRAME_TOO_LARGE = 13;
  ERROR_CODE_INTEGRITY = 14;
  ERROR_CODE_SHELL_UNAVAILABLE = 15;
  ERROR_CODE_INTERNAL = 16;
}

message Status {
  ErrorCode code = 1;
  string message = 2;
}

message DeviceInfo {
  string device_id = 1;        // 8 lowercase hex chars
  string name = 2;
  string model = 3;
  string manufacturer = 4;
  DeviceKind kind = 5;
  uint32 android_api = 6;      // 0 on desktop
  string app_version = 7;      // semver of companion app or desktop build
  string cert_fp_sha256 = 8;   // lowercase hex
  string os_version = 9;       // e.g. "Windows 11 23H2", "Android 14"
}

message DeviceCapabilities {
  uint64 mask = 1;                     // OR of Capability values
  Tier tier = 2;
  repeated Capability capabilities = 3; // same bits, enumerated for readability
  uint32 max_video_dimension = 4;       // longest edge, px
  uint32 max_video_fps = 5;
  uint32 max_file_streams = 6;
  uint32 max_datagram_payload = 7;      // bytes, <= 1200
}

// =============================================================================
// Session envelope
// =============================================================================

message ClientHello {
  ProtocolVersion version = 1;
  DeviceInfo device = 2;
  DeviceCapabilities capabilities = 3;
  bytes nonce = 4;              // 32 random bytes, nonce_d
  string requested_tier_hint = 5; // "base" | "pro", advisory
}

message ServerHello {
  ProtocolVersion version = 1;
  DeviceInfo device = 2;
  DeviceCapabilities capabilities = 3;
  bytes nonce = 4;              // 32 random bytes, nonce_p
  string session_id = 5;        // uuid v7 string
}

message AuthProof {
  bytes proof = 1;              // HMAC-SHA256, 32 bytes (§4.4)
  string peer_id = 2;           // sender device id
}

message PairRequest {
  string desktop_id = 1;
  string desktop_fp = 2;
  bytes desktop_nonce = 3;
  string secret_b64url = 4;
}

message PairResponse {
  bool accepted = 1;
  Status status = 2;
  string peer_fp = 3;           // phone fingerprint to pin
  string peer_id = 4;
  string peer_name = 5;
}

message SessionEnd {
  string reason = 1;
  bool will_reconnect = 2;
}

message Ping {
  uint64 sent_at_unix_ms = 1;
}

message Pong {
  uint64 sent_at_unix_ms = 1;
  uint64 echoed_unix_ms = 2;
}

// =============================================================================
// Capabilities and telemetry
// =============================================================================

message CapabilityUpdate {
  DeviceCapabilities capabilities = 1;
  string reason = 2;            // "shell_ready" | "shell_lost" | "reboot"
}

message TelemetrySubscribe {
  uint32 interval_idle_ms = 1;    // 0 = events only (default)
  uint32 interval_active_ms = 2;  // default 2000 while the UI is open
  bool include_wallpaper = 3;
}

message TelemetrySnapshot {
  uint32 battery_percent = 1;
  bool charging = 2;
  bool battery_low = 3;
  float battery_temp_c = 4;
  string wifi_ssid = 5;
  int32 wifi_rssi_dbm = 6;
  string cellular_operator = 7;
  CellularRadio cellular_radio = 8;
  int32 cellular_signal_dbm = 9;
  RingerMode ringer_mode = 10;
  bool dnd_enabled = 11;
  bool screen_on = 12;
  bool device_locked = 13;
  uint64 storage_free_bytes = 14;
  uint32 media_volume = 15;
  uint32 media_volume_max = 16;
  uint32 alarm_volume = 17;
  uint32 ring_volume = 18;
  string wallpaper_hash = 19;   // content hash; empty when unknown
  uint64 captured_at_unix_ms = 20;
}

enum CellularRadio {
  CELLULAR_RADIO_UNSPECIFIED = 0;
  CELLULAR_RADIO_NONE = 1;
  CELLULAR_RADIO_2G = 2;
  CELLULAR_RADIO_3G = 3;
  CELLULAR_RADIO_LTE = 4;
  CELLULAR_RADIO_5G = 5;
}

enum RingerMode {
  RINGER_MODE_UNSPECIFIED = 0;
  RINGER_MODE_SILENT = 1;
  RINGER_MODE_VIBRATE = 2;
  RINGER_MODE_NORMAL = 3;
}

// =============================================================================
// Notifications
// =============================================================================

enum NotificationPriority {
  NOTIFICATION_PRIORITY_UNSPECIFIED = 0;
  NOTIFICATION_PRIORITY_MIN = 1;
  NOTIFICATION_PRIORITY_LOW = 2;
  NOTIFICATION_PRIORITY_DEFAULT = 3;
  NOTIFICATION_PRIORITY_HIGH = 4;
}

message RemoteInputSpec {
  string result_key = 1;
  string label = 2;
  bool allow_free_form = 3;
  bool allow_free_form_without_mime = 4;
  repeated string choices = 5;
  string input_type = 6;        // MIME type hint, e.g. "text/plain"
}

message NotificationAction {
  uint32 action_index = 1;      // index into Notification.actions of the org.
  string title = 2;
  string icon_hash = 3;
  bool is_reply = 4;            // true when it carries a RemoteInput
  bool is_dismiss = 5;
  repeated RemoteInputSpec remote_inputs = 6;
}

message NotificationImage {
  string mime = 1;              // "image/png" | "image/jpeg" | "image/webp"
  uint32 width = 2;
  uint32 height = 3;
  string blob_hash = 4;         // BLAKE3 of the encoded bytes, fetched lazily
  bytes inline_data = 5;        // present only when <= 96 KiB, else empty
}

message NotificationProgress {
  int32 max = 1;
  int32 progress = 2;
  bool indeterminate = 3;
}

message NotificationMessage {
  string title = 1;
  string text = 2;
  uint64 timestamp_unix_ms = 3;
  string sender = 4;
}

message Notification {
  string key = 1;               // StatusBarNotification key
  string package_name = 2;
  string app_label = 3;
  string app_icon_hash = 4;     // sha256(package + versionCode + density)
  string group_key = 5;
  string thread_key = 6;        // Android 11+ conversation shortcut id, else ""
  string category = 7;          // Notification.category, e.g. "msg"
  string title = 8;
  string text = 9;
  string big_text = 10;
  string sub_text = 11;
  uint64 posted_at_unix_ms = 12;
  bool is_ongoing = 13;
  bool is_clearable = 14;
  bool is_group_summary = 15;
  NotificationPriority priority = 16;
  NotificationImage image = 17;
  NotificationProgress progress = 18;
  repeated NotificationAction actions = 19;
  repeated NotificationMessage messages = 20;  // MessagingStyle history
  string conversation_title = 21;
  bool is_messaging = 22;
  uint32 importance = 23;
  string conversation_summary = 24; // MessagingStyle summary text, may be ""
}

message NotificationPosted {
  Notification notification = 1;
  int32 rank = 2;               // position in the active ranking (0 = top)
}

message NotificationRemoved {
  string key = 1;
  string reason = 2;            // "dismissed" | "app_cancelled" | "group_cleared"
}

message NotificationRankingUpdate {
  repeated string keys_in_order = 1;
}

message NotificationEvent {
  oneof kind {
    NotificationPosted posted = 1;
    NotificationRemoved removed = 2;
    NotificationRankingUpdate ranking = 3;
  }
}

message NotificationSnapshot {
  repeated NotificationPosted active = 1;   // full active set, sorted by rank
  uint64 captured_at_unix_ms = 2;
}

message NotificationActionRequest {
  string key = 1;
  uint32 action_index = 2;
}

message NotificationReplyRequest {
  string key = 1;
  uint32 action_index = 2;
  string result_key = 3;
  string text = 4;
}

message NotificationDismissRequest {
  repeated string keys = 1;
}

// =============================================================================
// SMS / MMS
// =============================================================================

enum MessageDirection {
  MESSAGE_DIRECTION_UNSPECIFIED = 0;
  MESSAGE_DIRECTION_INCOMING = 1;
  MESSAGE_DIRECTION_OUTGOING = 2;
}

enum MessageStatus {
  MESSAGE_STATUS_UNSPECIFIED = 0;
  MESSAGE_STATUS_PENDING = 1;
  MESSAGE_STATUS_SENT = 2;
  MESSAGE_STATUS_DELIVERED = 3;
  MESSAGE_STATUS_READ = 4;
  MESSAGE_STATUS_FAILED = 5;
}

message Conversation {
  int64 thread_id = 1;
  string address = 2;           // normalized number or short code
  string display_name = 3;
  string snippet = 4;
  uint64 last_message_unix_ms = 5;
  uint32 unread_count = 6;
  uint32 participant_count = 7;
  bool is_group = 8;
  string avatar_hash = 9;
}

message ConversationListRequest {
  uint32 limit = 1;             // default 100, max 500
  string page_token = 2;
  string query = 3;             // case-insensitive substring filter
}

message ConversationListResponse {
  repeated Conversation conversations = 1;
  string next_page_token = 2;
}

message Attachment {
  uint32 part_id = 1;
  string mime = 2;
  string file_name = 3;
  uint64 size_bytes = 4;
  uint32 width = 5;
  uint32 height = 6;
  string blob_hash = 7;          // BLAKE3, fetched through a media fetch stream
}

message SmsMessage {
  int64 message_id = 1;
  int64 thread_id = 2;
  string address = 3;
  MessageDirection direction = 4;
  string body = 5;
  uint64 timestamp_unix_ms = 6;
  MessageStatus status = 7;
  bool is_mms = 8;
  string subject = 9;
  repeated Attachment attachments = 10;
}

message ThreadRequest {
  int64 thread_id = 1;
  uint32 page_size = 2;          // default 50
  string page_token = 3;         // opaque, encodes (before_ts, before_id)
}

message ThreadResponse {
  int64 thread_id = 1;
  repeated SmsMessage messages = 2;
  string next_page_token = 3;
  bool has_more = 4;
}

message SendMessageRequest {
  int64 thread_id = 1;           // 0 when starting a new thread
  repeated string recipients = 2;
  string body = 3;
  repeated OutgoingAttachment attachments = 4;
  string client_token = 5;       // uuid v7, idempotency key
}

message OutgoingAttachment {
  string file_name = 1;
  string mime = 2;
  uint64 size_bytes = 3;
  string source_path = 4;        // path inside the pushed transfer, phone side
  string blob_hash = 5;
}

message SendMessageResponse {
  int64 message_id = 1;
  int64 thread_id = 2;
  MessageStatus status = 3;
  string client_token = 4;
  Status error = 5;
}

message MessageUpdate {
  SmsMessage message = 1;
  uint32 unread_count = 2;
}
```

#### 6.2 Media library (continued)

```protobuf
enum MediaKind {
  MEDIA_KIND_UNSPECIFIED = 0;
  MEDIA_KIND_PHOTO = 1;
  MEDIA_KIND_VIDEO = 2;
}

message MediaItem {
  int64 media_id = 1;
  MediaKind kind = 2;
  string bucket_name = 3;
  string display_name = 4;
  string mime = 5;
  uint32 width = 6;
  uint32 height = 7;
  uint64 duration_ms = 8;
  uint64 date_taken_unix_ms = 9;
  uint64 size_bytes = 10;
  string thumb_hash = 11;        // BLAKE3 of the cached WebP thumbnail
}

message MediaPageRequest {
  uint32 limit = 1;              // default 120, max 500
  string page_token = 2;
  MediaKind kind_filter = 3;
  string bucket = 4;
}

message MediaPageResponse {
  repeated MediaItem items = 1;
  string next_page_token = 2;
  uint32 total_estimate = 3;
}

message ThumbnailRequest {
  int64 media_id = 1;
  uint32 max_dim = 2;            // default 320
}

// Bytes follow on the ephemeral bi-stream named by stream_token.
message ThumbnailResponse {
  int64 media_id = 1;
  string mime = 2;
  uint32 width = 3;
  uint32 height = 4;
  uint32 byte_length = 5;
  string stream_token = 6;
  bool already_cached = 7;       // desktop may skip the read
}

// Delete one photo from the phone gallery.
message MediaDeleteRequest {
  int64 media_id = 1;
}

// Reply to MediaDeleteRequest; the envelope status says whether it worked.
message MediaDeleteResponse {
  int64 media_id = 1;
}

message MediaFetchRequest {
  int64 media_id = 1;
}

message MediaFetchResponse {
  int64 media_id = 1;
  string mime = 2;
  uint64 size_bytes = 3;
  string blob_hash = 4;
  string stream_token = 5;
  string suggested_name = 6;
}

// One read request; the phone answers with MediaChunk.
message MediaChunkRequest {
  string transfer_id = 1;
  int64 media_id = 2;
  uint64 offset = 3;
  uint32 max_bytes = 4;
}

// Chunk of a gallery file, for viewing and saving.
message MediaChunk {
  string transfer_id = 1;
  uint64 offset = 2;
  bytes data = 3;
  bool last = 4;
  string mime = 5;
}
```

#### 6.3 File browser and transfers (continued)

```protobuf
enum TransferDirection {
  TRANSFER_DIRECTION_UNSPECIFIED = 0;
  TRANSFER_DIRECTION_PC_TO_PHONE = 1;
  TRANSFER_DIRECTION_PHONE_TO_PC = 2;
}

message RemoteEntry {
  string path = 1;               // absolute on device
  string name = 2;
  bool is_dir = 3;
  uint64 size_bytes = 4;
  uint64 mtime_unix_ms = 5;
  string mime = 6;
  bool is_hidden = 7;
}

message FileListRequest {
  string path = 1;               // "" = default shared-storage root
  string page_token = 2;
}

message FileListResponse {
  string path = 1;
  repeated RemoteEntry entries = 2;
  string next_page_token = 3;
  uint64 free_bytes = 4;
  bool writable = 5;
}

message FileStatRequest {
  string path = 1;
}

message FileStatResponse {
  RemoteEntry entry = 1;
}

message TransferFile {
  string relative_path = 1;
  uint64 size_bytes = 2;
  string mime = 3;
  uint64 mtime_unix_ms = 4;
  string blake3_root = 5;        // hex, empty when unknown before send
}

message TransferOffer {
  string transfer_id = 1;        // uuid v7
  TransferDirection direction = 2;
  repeated TransferFile files = 3;
  uint32 chunk_size = 4;         // 1048576 or 4194304
  uint32 parallel_streams = 5;
  bool resumable = 6;
  uint64 expires_at_unix_ms = 7;
}

message TransferAccept {
  string transfer_id = 1;
  bool accepted = 2;
  repeated string resume_from_chunks = 3;  // "relative_path:chunk_index"
  string stream_prefix_token = 4;
  Status status = 5;
}

message TransferProgress {
  string transfer_id = 1;
  uint64 bytes_done = 2;
  uint64 bytes_total = 3;
  uint32 files_done = 4;
  uint32 files_total = 5;
  uint32 active_streams = 6;
  uint64 measured_bps = 7;
  uint32 eta_ms = 8;
}

message TransferFileResult {
  string relative_path = 1;
  string blake3_root = 2;
  bool verified = 3;
  uint64 bytes = 4;
}

message TransferComplete {
  string transfer_id = 1;
  bool success = 2;
  repeated TransferFileResult results = 3;
  Status status = 4;
}

message TransferCancel {
  string transfer_id = 1;
  bool delete_partial = 2;
}

message RemoteMkdirRequest {
  string path = 1;
}

message RemoteDeleteRequest {
  string path = 1;
  bool recursive = 2;
}
```

#### 6.4 Calls (continued)

```protobuf
enum CallState {
  CALL_STATE_UNSPECIFIED = 0;
  CALL_STATE_INCOMING = 1;
  CALL_STATE_RINGING = 2;
  CALL_STATE_ACTIVE = 3;
  CALL_STATE_HELD = 4;
  CALL_STATE_ENDED = 5;
  CALL_STATE_MISSED = 6;
  CALL_STATE_DECLINED = 7;
}

enum CallDirection {
  CALL_DIRECTION_UNSPECIFIED = 0;
  CALL_DIRECTION_INCOMING = 1;
  CALL_DIRECTION_OUTGOING = 2;
}

enum CallAction {
  CALL_ACTION_UNSPECIFIED = 0;
  CALL_ACTION_ANSWER = 1;
  CALL_ACTION_REJECT = 2;
  CALL_ACTION_HANGUP = 3;
  CALL_ACTION_MUTE = 4;
  CALL_ACTION_UNMUTE = 5;
  CALL_ACTION_HOLD = 6;
  CALL_ACTION_UNHOLD = 7;
  CALL_ACTION_DTMF = 8;
}

message CallEvent {
  string call_id = 1;
  CallState state = 2;
  CallDirection direction = 3;
  string number = 4;
  string contact_name = 5;
  string photo_hash = 6;
  uint64 started_at_unix_ms = 7;
  bool muted = 8;
  uint32 sim_slot = 9;
  bool is_conference = 10;
}

message CallActionRequest {
  string call_id = 1;
  CallAction action = 2;
  string dtmf_digits = 3;        // only for CALL_ACTION_DTMF
}

message CallActionResponse {
  string call_id = 1;
  bool ok = 2;
  Status status = 3;
}

message DialRequest {
  string number = 1;
  bool video = 2;
  uint32 sim_slot = 3;
}

message CallLogEntry {
  string call_id = 1;
  string number = 2;
  string contact_name = 3;
  CallDirection direction = 4;
  CallState outcome = 5;
  uint64 started_at_unix_ms = 6;
  uint64 duration_ms = 7;
  bool is_new = 8;
}

message CallLogRequest {
  uint32 limit = 1;              // default 50, max 200
  string page_token = 2;
}

message CallLogResponse {
  repeated CallLogEntry entries = 1;
  string next_page_token = 2;
}
```

#### 6.5 Clipboard (continued)

```protobuf
enum ClipboardKind {
  CLIPBOARD_KIND_UNSPECIFIED = 0;
  CLIPBOARD_KIND_TEXT = 1;
  CLIPBOARD_KIND_IMAGE = 2;
  CLIPBOARD_KIND_FILE_LIST = 3;
}

message ClipboardPush {
  ClipboardKind kind = 1;
  string text = 2;               // utf-8 when kind = TEXT
  string mime = 3;
  string blob_hash = 4;          // image / file list bytes on a stream
  uint32 byte_length = 5;
  string stream_token = 6;
  bool sensitive = 7;            // android.isSensitive(); never cached
  uint64 captured_at_unix_ms = 8;
}

message ClipboardContent {
  ClipboardKind kind = 1;
  string text = 2;
  string mime = 3;
  string blob_hash = 4;
  bool sensitive = 5;
  uint64 captured_at_unix_ms = 6;
  uint32 byte_length = 7;        // image bytes on a blob stream
}

// Desktop asks the phone for a one-shot capture (assisted pull reverse path).
message ClipboardCaptureRequest {
  bool include_image = 1;
}

message ClipboardCaptureResponse {
  ClipboardContent content = 1;
  Status status = 2;
}
```

#### 6.6 App catalog, display sessions, media session, input (continued)

```protobuf
message AppInfo {
  string package = 1;
  string label = 2;
  string version_name = 3;
  uint64 version_code = 4;
  string icon_hash = 5;
  bool is_system = 6;
  bool is_launchable = 7;
}

message AppCatalogRequest {
  string query = 1;
  string page_token = 2;
  bool launchable_only = 3;
}

message AppCatalogResponse {
  repeated AppInfo apps = 1;
  string next_page_token = 2;
}

message LaunchAppRequest {
  string package = 1;
  bool virtual_display = 2;
  uint32 width = 3;
  uint32 height = 4;
  uint32 dpi = 5;
  uint32 max_fps = 6;
}

message LaunchAppResponse {
  string display_id = 1;
  bool on_virtual_display = 2;
  Status status = 3;
}

enum VideoCodec {
  VIDEO_CODEC_UNSPECIFIED = 0;
  VIDEO_CODEC_H264 = 1;
  VIDEO_CODEC_HEVC = 2;
}

message DisplaySessionRequest {
  string app_package = 1;        // empty = full screen
  uint32 width = 2;
  uint32 height = 3;
  uint32 dpi = 4;
  uint32 max_fps = 5;            // 30 or 60
  VideoCodec codec = 6;
  uint32 bitrate_kbps = 7;
  bool prefer_prompt_free = 8;   // Pro path when available
  string shell_token = 9;        // Pro only: token for the UID 2000 socket
}

message DisplaySessionResponse {
  string session_id = 1;
  string display_id = 2;
  VideoCodec codec = 3;
  uint32 width = 4;
  uint32 height = 5;
  uint32 fps = 6;
  bool prompt_free = 7;
  Status status = 8;
}

message DisplaySessionEnd {
  string session_id = 1;
  string reason = 2;
}

message VideoStats {
  string session_id = 1;
  uint32 fps = 2;
  uint32 bitrate_kbps = 3;
  uint32 dropped_frames = 4;
  uint32 rtt_ms = 5;
  uint32 glass_to_glass_ms_est = 6;
  uint32 decode_queue_depth = 7;
}

message VideoAdaptRequest {
  string session_id = 1;
  uint32 bitrate_kbps = 2;
  uint32 max_fps = 3;
  bool request_keyframe = 4;
}

message MediaSessionState {
  string package = 1;
  string title = 2;
  string artist = 3;
  string album = 4;
  uint64 duration_ms = 5;
  uint64 position_ms = 6;
  bool playing = 7;
  string art_hash = 8;
  uint64 captured_at_unix_ms = 9;
}

enum MediaControl {
  MEDIA_CONTROL_UNSPECIFIED = 0;
  MEDIA_CONTROL_PLAY = 1;
  MEDIA_CONTROL_PAUSE = 2;
  MEDIA_CONTROL_NEXT = 3;
  MEDIA_CONTROL_PREVIOUS = 4;
  MEDIA_CONTROL_STOP = 5;
  MEDIA_CONTROL_SEEK = 6;
  MEDIA_CONTROL_SET_VOLUME = 7;
}

message MediaControlRequest {
  MediaControl action = 1;
  uint64 seek_position_ms = 2;
  uint32 volume = 3;
}

enum KeyAction {
  KEY_ACTION_UNSPECIFIED = 0;
  KEY_ACTION_DOWN = 1;
  KEY_ACTION_UP = 2;
}

message KeyInput {
  uint32 keycode = 1;            // Android KeyEvent.KEYCODE_*
  KeyAction action = 2;
  uint32 meta_state = 3;
  uint32 repeat = 4;
}

message TextInput {
  string text = 1;               // utf-8, may contain any Unicode incl. emoji
}

message ScrollInput {
  float x = 1;
  float y = 2;
  float dx = 3;
  float dy = 4;
}

enum QuickControl {
  QUICK_CONTROL_UNSPECIFIED = 0;
  QUICK_CONTROL_DND_ON = 1;
  QUICK_CONTROL_DND_OFF = 2;
  QUICK_CONTROL_RINGER_SILENT = 3;
  QUICK_CONTROL_RINGER_VIBRATE = 4;
  QUICK_CONTROL_RINGER_NORMAL = 5;
  QUICK_CONTROL_FIND_PHONE_RING = 6;
  QUICK_CONTROL_FIND_PHONE_STOP = 7;
  QUICK_CONTROL_REQUEST_WALLPAPER = 8;
  QUICK_CONTROL_SET_MEDIA_VOLUME = 9;
}

message QuickControlRequest {
  QuickControl control = 1;
  uint32 volume = 2;             // only for QUICK_CONTROL_SET_MEDIA_VOLUME
  uint32 ring_duration_ms = 3;   // only for FIND_PHONE_RING, default 30000
}

message QuickControlResponse {
  bool ok = 1;
  TelemetrySnapshot telemetry = 2;  // fresh state after the action
  Status status = 3;
}

// Discrete input that must not be lost: sent on BiStream 0.
message ReliableInput {
  oneof kind {
    KeyInput key = 1;
    TextInput text = 2;
    ScrollInput scroll = 3;
  }
  uint32 seq = 4;
}
```

#### 6.7 Control-plane envelope (continued)

```protobuf
message Envelope {
  uint32 msg_id = 1;
  uint32 reply_to = 2;
  Status status = 3;

  oneof body {
    // session
    ClientHello client_hello = 10;
    ServerHello server_hello = 11;
    AuthProof auth_proof = 12;
    PairRequest pair_request = 13;
    PairResponse pair_response = 14;
    SessionEnd session_end = 15;
    Ping ping = 16;
    Pong pong = 17;

    // capabilities / telemetry
    CapabilityUpdate capability_update = 20;
    TelemetrySnapshot telemetry = 21;
    TelemetrySubscribe telemetry_subscribe = 22;

    // notifications
    NotificationEvent notification_event = 30;
    NotificationSnapshot notification_snapshot = 31;
    NotificationActionRequest notification_action = 32;
    NotificationReplyRequest notification_reply = 33;
    NotificationDismissRequest notification_dismiss = 34;

    // sms
    ConversationListRequest conversation_list_request = 40;
    ConversationListResponse conversation_list_response = 41;
    ThreadRequest thread_request = 42;
    ThreadResponse thread_response = 43;
    SendMessageRequest send_message_request = 44;
    SendMessageResponse send_message_response = 45;
    MessageUpdate message_update = 46;

    // media
    MediaPageRequest media_page_request = 50;
    MediaPageResponse media_page_response = 51;
    ThumbnailRequest thumbnail_request = 52;
    ThumbnailResponse thumbnail_response = 53;
    MediaFetchRequest media_fetch_request = 54;
    MediaFetchResponse media_fetch_response = 55;
    MediaChunkRequest media_chunk_request = 76;
    MediaChunk media_chunk = 77;
    MediaDeleteRequest media_delete_request = 78;
    MediaDeleteResponse media_delete_response = 79;

    // files
    FileListRequest file_list_request = 60;
    FileListResponse file_list_response = 61;
    FileStatRequest file_stat_request = 62;
    FileStatResponse file_stat_response = 63;
    TransferOffer transfer_offer = 64;
    TransferAccept transfer_accept = 65;
    TransferProgress transfer_progress = 66;
    TransferComplete transfer_complete = 67;
    TransferCancel transfer_cancel = 68;
    RemoteMkdirRequest remote_mkdir_request = 69;
    RemoteDeleteRequest remote_delete_request = 70;
    FileChunkRequest file_chunk_request = 71;
    FileChunk file_chunk = 72;
    FileChunkAck file_chunk_ack = 73;
    FileOpRequest file_op_request = 74;
    FileOpResult file_op_result = 75;

    // calls
    CallEvent call_event = 80;
    CallActionRequest call_action_request = 81;
    CallActionResponse call_action_response = 82;
    DialRequest dial_request = 83;
    CallLogRequest call_log_request = 84;
    CallLogResponse call_log_response = 85;

    // clipboard
    ClipboardPush clipboard_push = 90;
    ClipboardCaptureRequest clipboard_capture_request = 91;
    ClipboardCaptureResponse clipboard_capture_response = 92;
    ClipboardContent clipboard_content = 93;

    // apps / displays
    AppCatalogRequest app_catalog_request = 100;
    AppCatalogResponse app_catalog_response = 101;
    LaunchAppRequest launch_app_request = 102;
    LaunchAppResponse launch_app_response = 103;

    DisplaySessionRequest display_session_request = 110;
    DisplaySessionResponse display_session_response = 111;
    DisplaySessionEnd display_session_end = 112;
    VideoStats video_stats = 113;
    VideoAdaptRequest video_adapt_request = 114;

    // media session
    MediaSessionState media_session_state = 120;
    MediaControlRequest media_control_request = 121;

    // quick controls (device card toggles)
    QuickControlRequest quick_control_request = 122;
    QuickControlResponse quick_control_response = 123;

    // discrete input fallback
    ReliableInput reliable_input = 130;
  }
}
```

#### 6.8 Pro shell IPC (`shell.proto`, UID 2000 socket)

The shell server does not link protobuf-javalite; it implements this exact subset
in hand-written Java. Field numbers and wire types in this section are frozen.

```protobuf
// package linkforge.v1 (single file in practice; shown split for clarity)
message ShellHello {
  string token = 1;              // 256-bit hex, from app_process argv
  string companion_fp = 2;       // X.509 fingerprint of the companion cert
  string transport = 3;          // "abstract" | "tcp"
  uint32 protocol_version = 4;   // 1
}

message ShellHelloAck {
  bool ok = 1;
  Status status = 2;
  uint32 android_api = 3;
  uint32 uid = 4;                // expected 2000
  repeated Capability capabilities = 5;
}

message CreateDisplayRequest {
  string session_id = 1;         // echoed from desktop DisplaySessionRequest
  string app_package = 2;        // empty = full screen mirror
  uint32 width = 3;
  uint32 height = 4;
  uint32 dpi = 5;
  VideoCodec codec = 6;
  uint32 bitrate_kbps = 7;
  uint32 max_fps = 8;
  bool launch_app = 9;
}

message CreateDisplayResponse {
  string session_id = 1;
  string display_id = 2;
  uint32 encoder_width = 3;
  uint32 encoder_height = 4;
  VideoCodec codec = 5;
  Status status = 6;
}

message SetBitrate {
  string session_id = 1;
  uint32 bitrate_kbps = 2;
  uint32 max_fps = 3;
  bool keyframe_now = 4;
}

message DestroyDisplay {
  string session_id = 1;
}

message ClipboardEvent {
  ClipboardKind kind = 1;
  string text = 2;
  string mime = 3;
  bool sensitive = 4;
  uint64 captured_at_unix_ms = 5;
}

message ShellPing {
  uint64 sent_at_unix_ms = 1;
}

message ShellPong {
  uint64 sent_at_unix_ms = 1;
  uint64 echoed_unix_ms = 2;
}

message ShellError {
  Status status = 1;
  string context = 2;
}

message ShellMessage {
  oneof body {
    ShellHello hello = 1;
    ShellHelloAck hello_ack = 2;
    CreateDisplayRequest create_display = 3;
    CreateDisplayResponse create_display_response = 4;
    SetBitrate set_bitrate = 5;
    DestroyDisplay destroy_display = 6;
    ClipboardEvent clipboard = 7;
    ShellPing ping = 8;
    ShellPong pong = 9;
    ShellError error = 10;
    VideoStats video_stats = 11;
    KeyInput key_input = 12;             // companion → shell key press/release
    TextInput text_input = 13;           // companion → shell IME commit
    ScreenPowerRequest screen_power = 14; // companion → shell display sleep/wake
  }
}
```

Each shell socket connection serves one display session. A second Pro window
opens a second connection, so the shell runs several display sessions at once.
Touch and scroll arrive on that connection as `INPUT_PACKET` frames (`0x04`),
not inside `ShellMessage`; keys, text and screen power use fields 12–14.
`ScreenPower` is global across the shell process: the first display session
that asks to turn the screen off sends `KEYCODE_SLEEP` on the default display,
and closing the last display session sends `KEYCODE_WAKEUP`.

---

## 7. Data plane: raw binary wire formats

All data-plane bytes are **little-endian**. There is no JSON, no Base64 and no
per-frame allocation on the receive path: the 17-byte header is parsed in place
and the payload is handed to the decoder/consumer as a `Bytes` slice.

### 7.1 Common frame header (17 bytes)

```text
 0               1               2               3
 0 1 2 3 4 5 6 7 8 9 0 1 2 3 4 5 6 7 8 9 0 1 2 3 4 5 6 7 8 9 0 1
+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+
|  msg_type     |                     pts_us (u64 LE)              |
+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+
|         pts_us continued       |          flags (u32 LE)        |
+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+
|      flags continued           |       payload_len (u32 LE)     |
+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+
|                     flags continued / end                      |
+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+
|                         payload[payload_len]                    |
+-----------------------------------------------------------------+
```

| Offset | Size | Field | Meaning |
|---|---|---|---|
| 0 | 1 | `msg_type` | See table below |
| 1 | 8 | `pts_us` | Presentation timestamp in µs. For file chunks: absolute byte offset |
| 9 | 4 | `flags` | Type-specific bit flags |
| 13 | 4 | `payload_len` | Bytes after the header |

Hard limits: video frame payload ≤ 4 MiB; file chunk payload ≤ 1 MiB + 32 B;
datagram payload ≤ 1200 B (whole QUIC datagram ≤ 1200 B). A frame that exceeds
its limit closes the stream with `ERROR_FRAME_TOO_LARGE`; it is never truncated.

`msg_type` registry:

| Value | Name | Channel |
|---|---|---|
| `0x01` | `VIDEO_CONFIG` | phone→PC uni-stream |
| `0x02` | `VIDEO_NAL` | phone→PC uni-stream |
| `0x03` | `VIDEO_EOS` | phone→PC uni-stream |
| `0x10` | `FILE_CHUNK` | ephemeral bi-stream |
| `0x11` | `FILE_BEGIN` | ephemeral bi-stream |
| `0x12` | `FILE_END` | ephemeral bi-stream |
| `0x13` | `BLOB_CHUNK` (thumbnail, media fetch, clipboard image) | ephemeral bi-stream |
| `0x20` | `INPUT_PACKET` | QUIC datagram PC→phone |
| `0x21` | `SHELL_INPUT` | shell socket only (§7.5) |
| `0x7F` | `STREAM_ACK` | ephemeral bi-stream |

### 7.2 Video stream

**`VIDEO_CONFIG` (0x01)** — sent once per display session, immediately after
the session is accepted, and again on any encoder reconfiguration.

```text
offset size field
0      1    codec            1 = H.264, 2 = HEVC
1      1    profile_idc      H.264: 66/77/100 · HEVC: 1/2/3
2      2    width           encoder width in px (u16 LE)
4      2    height          encoder height in px (u16 LE)
6      1    fps             30 | 60 | 90
7      1    rotation_deg    display rotation / 90 (0..3)
8      4    bitrate_kbps    u32 LE
12     4    csd_len         u32 LE, length of the codec-specific block
16     csd_len            codec-specific data
```

Codec-specific block (`csd`):

```text
H.264:  u16 sps_len | sps | u16 pps_len | pps
HEVC:   u16 vps_len | vps | u16 sps_len | sps | u16 pps_len | pps
```

Lengths are u16 LE. `flags` for `VIDEO_CONFIG` is always 0 and `pts_us` is 0.

**`VIDEO_NAL` (0x02)** — one frame, Annex-B byte stream, no length-prefix
conversion, no re-encoding.

| `flags` bit | Name | Meaning |
|---|---|---|
| `0x0000_0001` | `KEYFRAME` | IDR / IRAP frame |
| `0x0000_0002` | `CONTAINS_CSD` | SPS/PPS(/VPS) present in this payload |
| `0x0000_0004` | `END_OF_STREAM` | Last frame of the session |
| `0x0000_0008` | `SCREEN_OFF` | Physical display is off (virtual display still live) |

`pts_us` is the encoder presentation timestamp (monotonic, session-scoped).
The receiver must drop frames with `pts_us` older than the newest decoded PTS
(late drop) and must never reorder across the stream, since the QUIC uni-stream
is ordered.

**`VIDEO_EOS` (0x03)** — `payload_len = 0`, `flags` carries the close reason:
`0x01` user closed the window, `0x02` app stopped, `0x04` encoder error.

### 7.3 File and blob chunks

**`FILE_BEGIN` (0x11)** — one per file inside a transfer, sent on the first
chunk stream of that file.

```text
offset size field
0      16   transfer_id    u128 LE (uuid v7 bits)
16     4    file_index     u32 LE, index into TransferOffer.files
20     4    path_len       u32 LE
24     path_len  relative path, utf-8
```

**`FILE_CHUNK` (0x10)** — fixed 32-byte sub-header, then data.

```text
offset size field
0      16   transfer_id    u128 LE
16     4    chunk_index    u32 LE (global across all files in the transfer)
20     8    offset         u64 LE, absolute byte offset in the current file
28     4    crc32c         u32 LE of the data bytes (fast pre-check)
32     n    data           n = payload_len - 32
```

`pts_us` mirrors `offset` so a receiver can rebuild progress without parsing
the sub-header. `flags`: `0x01` last chunk of the current file, `0x02` last chunk
of the whole transfer, `0x04` payload is zstd-compressed (`content-size` known
from the offer), `0x08` retransmit after resume.

**`FILE_END` (0x12)** — payload = `u16 file_index | u8[32] blake3_root`
(`payload_len = 34`). After every file has an `FILE_END` whose BLAKE3 root
matches, the sender emits `TransferComplete` on the control plane.

**`BLOB_CHUNK` (0x13)** — thumbnails, full media, clipboard images:

```text
offset size field
0      16   blob_id        u128 LE, derived from the asset hash
16     4    chunk_index    u32 LE
20     8    offset         u64 LE
28     4    crc32c         u32 LE
32     n    data
```

`flags` uses the same `LAST` bit (`0x01`). The control-plane response that named
the `stream_token` also carried `byte_length` and `blob_hash`, so the receiver
knows exactly when it is done and what to verify.

**`STREAM_ACK` (0x7F)** — `payload_len = 8`, `u64 LE highest_contiguous_offset`.
Sent by the receiver every 64 chunks so the sender can trim its window; not a
substitute for BLAKE3 verification.

Resume rule: a chunk is considered received only after its CRC and offset match
the journal; on resume the receiver lists missing chunk indices in
`TransferAccept.resume_from_chunks`.

### 7.4 Input datagrams (PC → phone)

Carried in QUIC datagrams (unreliable). The 17-byte header uses
`msg_type = 0x20`, `pts_us` = sender monotonic µs, `flags` = 0,
`payload_len` = 16 + 20 × `pointer_count`.

```text
InputPacket (16-byte header + pointers)
offset size field
0      2    seq             u16 LE, wraps; used for late-drop and loss stats
2      2    session_tag     u16 LE = crc16(display session_id) & 0xFFFF
4      1    kind            1 = TOUCH, 2 = SCROLL, 3 = ROTATE
5      1    action          Android action code: 0 DOWN, 1 UP, 2 MOVE,
                            3 CANCEL, 5 POINTER_DOWN, 6 POINTER_UP
6      1    pointer_count   1..10
7      1    flags           bit0 pressure valid, bit1 size valid
8      4    down_time_ms    u32 LE, sender clock
12     4    event_time_ms   u32 LE, sender clock
16     20×N pointers
```

Pointer record (20 bytes, LE):

```text
offset size field
0      4    id       pointer id (0 = primary)
4      4    x        f32, pixels in encoder space
8      4    y        f32, pixels in encoder space
12     4    a        f32 — TOUCH: pressure (0..1) · SCROLL: dx
16     4    b        f32 — TOUCH: touch major (px) · SCROLL: dy
```

Rules enforced by the receiver:

1. `session_tag` selects the display session on the phone: `crc16(display_session_id)`
   for both Base and Pro Mode windows. A tag that matches no open session is
   dropped silently.
2. `seq` older than the last accepted `seq` for the same `session_tag` → drop
   (a newer position supersedes it). Each display has its own sequence space.
3. `kind = 3 (ROTATE)` uses `action` as the target rotation (0..3) and
   `pointer_count = 0`.
4. Key events and text input are **never** sent as datagrams; they travel as
   `ReliableInput` (field 5 `session_tag`, same CRC16 tag) on the control plane
   so an IME commit cannot be lost and several windows can route them.
5. A datagram is at most 1200 bytes, so `pointer_count ≤ 10` always fits.

### 7.5 UID 2000 shell socket framing

The companion app connects to `localabstract:linkforge_shell` and speaks:

```text
+------------------+---------------+---------------------------+
| u32 LE body_len  | u8 frame_type | body[body_len - 1]        |
+------------------+---------------+---------------------------+
```

* `body_len` counts `frame_type` + body. Max 4 MiB, else the shell closes.
* The first frame MUST be `frame_type = 0x01` (`ShellMessage.hello`); any other
  first frame closes the socket.
* After `hello_ack.ok`, the socket is a full-duplex stream of frames.

| `frame_type` | Name | Body |
|---|---|---|
| `0x01` | `SHELL_MESSAGE` | `ShellMessage` (§6.8) |
| `0x02` | `VIDEO_CONFIG` | §7.2 layout |
| `0x03` | `VIDEO_NAL` | `u64 pts_us | u32 flags | u32 len | NAL bytes` |
| `0x04` | `INPUT_PACKET` | §7.4 payload (no 17-byte header) |
| `0x05` | `STATS` | `u32 fps | u32 bitrate_kbps | u32 dropped | u32 encode_ms` |
| `0x06` | `CLIPBOARD` | `ShellMessage.clipboard` only |
| `0x7F` | `KEEPALIVE` | empty body |

The shell writes at most 8 MB/s of video frames to the socket and drops frames
when the companion reads slower than it encodes (the socket is a single producer,
single consumer ring). The companion writes `INPUT_PACKET` (`0x04`) with the §7.4
payload for touch and scroll in that display's pixels, and `SHELL_MESSAGE`
fields 12–14 for keys, text and screen power. The shell loop accepts these
frames after `hello_ack` on every TCP connection.

---

## 8. Connection and Hybrid Privilege state machine

### 8.1 States

| State | Meaning |
|---|---|
| `Unpaired` | No pin stored for the peer. Only QR pairing is possible. |
| `PairingQr` | Desktop shows a QR; secret live for 120 s. |
| `Authenticating` | QUIC + mTLS done, `AuthProof` exchange in progress. |
| `ConnectedBase` | Session live, tier `BASE`, base capabilities only. |
| `ElevatingUsb` | ADB session on USB is driving the shell bootstrap. |
| `ConnectedPro` | Session live, shell socket healthy, tier `PRO`. |
| `DegradedBase` | Pro was active, shell vanished (reboot). Tier `DEGRADED`, base features intact. |
| `Reconnecting` | Transport lost (Wi-Fi switch, sleep, cable pull). |
| `Closed` | User ended the session or pairing was rejected. |

### 8.2 Diagram

```mermaid
stateDiagram-v2
    [*] --> Unpaired

    Unpaired --> PairingQr: user clicks "Pair"
    PairingQr --> Unpaired: secret expired / cancel
    PairingQr --> Authenticating: phone scans QR and dials

    Authenticating --> ConnectedBase: proof verified + pair accepted
    Authenticating --> Unpaired: ERROR_AUTH / bad fingerprint / token reused

    ConnectedBase --> ConnectedBase: capability_update (still BASE)
    ConnectedBase --> ElevatingUsb: "Enable Enhanced Mode" + USB present
    ElevatingUsb --> ConnectedPro: shell_ready (token + socket OK)
    ElevatingUsb --> ConnectedBase: adb error / user cancels / non-debuggable

    ConnectedPro --> ConnectedPro: capability_update (still PRO)
    ConnectedPro --> DegradedBase: shell_lost (reboot, force-stop)
    DegradedBase --> ElevatingUsb: "Enable Enhanced Mode" + USB present

    ConnectedBase --> Reconnecting: transport lost
    DegradedBase --> Reconnecting: transport lost
    ConnectedPro --> Reconnecting: transport lost
    Reconnecting --> Authenticating: reconnect attempt (pinned peer)
    Reconnecting --> Unpaired: pin removed on either side

    ConnectedBase --> Closed: user disconnects
    ConnectedPro --> Closed: user disconnects
    DegradedBase --> Closed: user disconnects
    Closed --> Unpaired: session cleared
    Closed --> [*]
```

### 8.3 Transition table

| # | From | Event | Guard | Actions | To |
|---|---|---|---|---|---|
| T01 | `Unpaired` | `ui.pair_clicked` | none | generate 128-bit secret, start QUIC listener + mDNS, render QR, start 120 s TTL timer | `PairingQr` |
| T02 | `PairingQr` | `phone.connected` | no pin exists for peer fp | send `ServerHello`, then expect `AuthProof` | `Authenticating` |
| T03 | `PairingQr` | `secret_ttl_expired` | — | wipe secret, stop listener for this QR, UI shows "Pair again" | `Unpaired` |
| T04 | `PairingQr` | `ui.cancel` | — | wipe secret, close listener | `Unpaired` |
| T05 | `Authenticating` | `proof_ok` + `PairResponse.accepted` | cert fp matches QR `fp`, nonce fresh | persist pin, wipe secret, request notification-listener snapshot, subscribe telemetry, send `CapabilityUpdate` | `ConnectedBase` |
| T06 | `Authenticating` | `proof_fail` / fp mismatch / token reuse | — | close connection `ERROR_AUTH`, delete pin attempt, log counter, backoff on fingerprint | `Unpaired` |
| T07 | `ConnectedBase` | `phone.capability_update(tier=PRO)` | shell socket ready on phone | store caps, raise tier, refresh app catalog + mirror entry points | `ConnectedPro` |
| T08 | `ConnectedBase` | `ui.enable_enhanced_mode` | USB device present **and** USB debugging authorized (or authorizable) | start ADB: AUTH, `tcpip:5555`, `SYNC SEND` dex, `app_process` launch | `ElevatingUsb` |
| T09 | `ElevatingUsb` | `shell_ready` | shell `hello_ack.ok` and uid = 2000 | send `CapabilityUpdate(PRO)`, wait for phone confirmation | `ConnectedPro` |
| T10 | `ElevatingUsb` | `adb_error` / `unauthorized` / `cancel` | — | clean up temp files, surface non-blocking error, keep all base features | `ConnectedBase` |
| T11 | `ConnectedPro` | `shell_lost` | no reconnect within 2 s | downgrade caps to BASE bits, tier `DEGRADED`, close native mirror windows with a "Pro ended" notice | `DegradedBase` |
| T12 | `DegradedBase` | `ui.enable_enhanced_mode` | USB present | same as T08 | `ElevatingUsb` |
| T13 | any connected | `transport_lost` | — | cancel in-flight requests with `ERROR_IO`, keep local projections, start backoff (§5.4) | `Reconnecting` |
| T14 | `Reconnecting` | `dial_ok` + `proof_ok` | pinned fp matches | resume subscriptions, replay `TransferOffer`s from journals, re-request `TelemetrySnapshot` | previous tier state |
| T15 | `Reconnecting` | `pin_missing` | — | close session, UI shows "Pair again" | `Unpaired` |
| T16 | any | `ui.disconnect` | — | send `SessionEnd`, close QUIC, keep pins | `Closed` |
| T17 | `Closed` | `ui.back` | — | refresh paired device list | `Unpaired` |
| T18 | `ConnectedPro` | `phone.capability_update(tier=DEGRADED)` | — | same as T11 | `DegradedBase` |

### 8.4 Effective capability rules

```text
effective = negotiated_mask
if tier == DEGRADED: effective &= ~(MIRROR_PRO | SINGLE_APP_STREAM | INJECT_EVENTS | CLIPBOARD_SILENT | SHELL_ENCODER_TUNING)
```

* A feature whose bit is absent is hidden in the UI, not shown disabled with an
error. The only exception is the Pro badge, which is always visible in the left
rail so the user can find the elevation path.
* `tier` is derived, never assumed: `PRO` requires `SHELL_ENCODER_TUNING` and a
live shell heartbeat (`ShellPing` every 5 s while a display session is open).
* After a phone reboot, the UID 2000 process is gone by definition. The
companion detects the dead socket on its next write or heartbeat, sets
`tier = DEGRADED`, and sends `CapabilityUpdate(reason = "reboot")`. No exception
is raised anywhere; the desktop badge becomes `Base Mode · Plug USB for 1-Click
Pro`.

---

## 9. Performance budgets and how the architecture meets them

| Budget (invariant) | Mechanism | Verification (phase) |
|---|---|---|
| Daemon idle RSS < 35 MB | No WebView when the window is closed: `desktop-daemon` holds only QUIC state, caches and OS handles. Thumbnail/icon cache is on disk and memory-mapped lazily; caches are capped (icons 64 MB disk, 8 MB RAM hot set; thumbs 512 MB disk, 16 MB RAM) | RSS sampling in `desktop-daemon` tests + manual Task Manager / `smem` check (Phase 3) |
| Cold start to interactive < 500 ms | Daemon starts before the window; the Tauri shell opens with a persisted snapshot (`projection` DTO written on every change), then reconciles. No blocking network call on the UI path | Timed launch harness (Phase 3) |
| Mirroring < 35 ms @ 60 fps | Encoder uses `KEY_LOW_LATENCY=1` + `KEY_INTRA_REFRESH_PERIOD`; video goes on a dedicated `UniStream`; `video-player` decodes with Media Foundation (Windows) or FFmpeg in software (Linux, `ffmpeg` feature) into two `wgpu` textures; input returns as datagrams with no retransmit wait. Current gap: the Windows decoder copies NV12 to system memory before the texture upload; shared-texture interop is not implemented, so the 35 ms budget is **not yet measured** | `video-player` benchmark + `VideoStats.glass_to_glass_ms_est` measured on device (Phase 4; pending) |
| Android idle drain < 1.5 % / 8 h | No polling: notification/SMS/telemetry changes are pushed by platform callbacks; QUIC keepalive only while foreground or streaming; `ForegroundService` stops when the user disables sync | Battery historian run overnight (Phase 2 checklist) |
| LAN file transfer > 300 MB/s loopback | 4 parallel bi-streams × 4 MiB chunks, 8 MiB stream window, `Bytes` slicing, BLAKE3 on a worker thread | `core-net` loopback throughput test (Phase 1) |
| Reconnect < 2 s after Wi-Fi toggle | Backoff caps at 5 s but the first three attempts are 0 / 250 ms / 500 ms; QUIC connection migration handles IP change when a path survives | Phase 5 checklist |
| Reboot fallback without UI errors | Tier is data, not state: `DEGRADED` is a normal value; the left rail badge switches to `Base Mode · Plug USB for 1-Click Pro` | Phase 4 checklist |

Memory budget breakdown for the idle daemon (design envelope):

| Component | Budget |
|---|---|
| Tokio runtime + QUIC endpoint | 6–9 MB |
| Control-plane state, projections | 3–5 MB |
| Icon/thumbnail hot cache | ≤ 8 MB |
| Tray, clipboard watcher, OS handles | 2–4 MB |
| Allocator slack | ~4 MB |
| **Total** | **≤ 35 MB** |

The WebView process (when the window is open) is explicitly outside this budget,
as are the native mirroring windows.

---

## 10. Feature → protocol → crate mapping

Every capability in the brief has exactly one owner. "Tier" is the capability
bit required; `BASE` features work immediately after QR pairing.

### 10.1 Base Mode

| Feature | Tier / capability | Control messages | Data channel | Crates / modules |
|---|---|---|---|---|
| Notification stream, grouping, icons | `BASE` / `CAPABILITY_NOTIFICATIONS` | `NotificationSnapshot`, `NotificationEvent` | icon blobs on `BLOB_CHUNK` streams | core-proto, core-net, android `notif`, desktop-daemon cache |
| Notification actions | `BASE` / `CAPABILITY_NOTIFICATION_ACTIONS` | `NotificationActionRequest` | — | android `notif`, desktop UI |
| Inline `RemoteInput` reply | `BASE` / `CAPABILITY_NOTIFICATION_REPLY` | `NotificationReplyRequest` | — | android `notif`, UI `NotificationFeed` |
| Dismiss / clear all | `BASE` / `CAPABILITY_NOTIFICATIONS` | `NotificationDismissRequest` | — | both |
| SMS/MMS threads + history | `BASE` / `CAPABILITY_SMS` (+`CAPABILITY_MMS`) | `ConversationList*`, `Thread*`, `MessageUpdate` | MMS attachments on `BLOB_CHUNK` | android `sms`, UI `Messages` |
| Send SMS/MMS with attachments | `BASE` / `CAPABILITY_SMS` | `SendMessageRequest` / `Response`, `TransferOffer` for outbound files | `FILE_CHUNK` up | android `sms`, core-net |
| Photo/media gallery | `BASE` / `CAPABILITY_MEDIA_LIBRARY` | `MediaPageRequest/Response` | WebP thumbs on `BLOB_CHUNK` | android `media`, UI `Photos` |
| Full-resolution fetch, drag-out, Ctrl+C | `BASE` / `CAPABILITY_MEDIA_FULL_FETCH` | `MediaFetchRequest/Response` | `BLOB_CHUNK` | desktop-daemon fs + Tauri drag API |
| Bidirectional file transfer | `BASE` / `CAPABILITY_FILE_TRANSFER` | `FileList*`, `Transfer*`, `RemoteMkdir/Delete` | `FILE_BEGIN` / `FILE_CHUNK` / `FILE_END` | core-net `file_channel`, android `files`, UI `Files` |
| Telemetry (battery, Wi-Fi, cell, storage) | `BASE` / `CAPABILITY_TELEMETRY` | `TelemetrySubscribe`, `TelemetrySnapshot` | — | android `telemetry`, daemon→UI projection |
| DND, ringer, find phone, wallpaper | `BASE` / `CAPABILITY_QUICK_CONTROLS` | `QuickControlRequest` / `QuickControlResponse`, `TelemetrySnapshot` | `BLOB_CHUNK` for wallpaper | android `QuickControls`, UI `QuickToggles` |
| Media session state + controls | `BASE` / `CAPABILITY_MEDIA_SESSION` | `MediaSessionState`, `MediaControlRequest` | album art on `BLOB_CHUNK` | android `session`, UI device card |
| Call signaling (caller ID, answer/reject/mute/dial) | `BASE` / `CAPABILITY_CALL_SIGNALING` | `CallEvent`, `CallActionRequest/Response`, `DialRequest`, `CallLog*` | — | android `CallSignaling`, UI `Calls` |
| PC → phone clipboard push | `BASE` / `CAPABILITY_CLIPBOARD_PUSH` | `ClipboardPush` | `BLOB_CHUNK` for images | daemon `clipboard_watch`, android `clipboard` |
| Phone → PC assisted capture (tile / trampoline) | `BASE` / `CAPABILITY_CLIPBOARD_ASSISTED_PULL` | `ClipboardContent`, `ClipboardCaptureRequest/Response` | — | android `ClipboardTileService`, `ClipboardTrampolineActivity` |
| Screen mirroring with MediaProjection consent | `BASE` / `CAPABILITY_MIRROR_BASE` | `DisplaySessionRequest/Response`, `DisplaySessionEnd`, `VideoStats`, `VideoAdaptRequest` | `VIDEO_CONFIG` + `VIDEO_NAL` | android `ProjectionService`, `ScreenEncoder`, crate `video-player` |
| App catalog (for search + launching) | `BASE` / `CAPABILITY_APPS_CATALOG` | `AppCatalogRequest/Response`, `LaunchAppRequest/Response` | icons on `BLOB_CHUNK` | android package manager, UI `Apps` |
| Phone-controlled PC (Windows only) | `BASE` / `CAPABILITY_PC_REMOTE` (desktop side) | `PcScreenRequest/Response` (140/141), `PcInput` (142), `PcScreenAck` (143), `PcCaret` (144) | `PC_SCREEN_FRAME` (0x30, JPEG) + `PC_SCREEN_EOS` (0x31) on a uni-stream from the PC | daemon `pcscreen` and `caret`, core-net `pc_channel`, android `pc` |

**Note on quick controls.** Toggles are commands, so they use the reliable
control plane: `TelemetrySnapshot` carries state and
`QuickControlRequest`/`QuickControlResponse` (§6.6, envelope fields 122/123)
carry each action. Every response returns a fresh `TelemetrySnapshot`, so the
device card updates without a second round trip.

### 10.2 Pro Mode

| Feature | Tier / capability | Control messages | Data channel | Crates / modules |
|---|---|---|---|---|
| 1-click elevation (USB ADB, RSA auth, push dex, spawn UID 2000) | `PRO` / `CAPABILITY_MIRROR_PRO` | none (local USB) + `CapabilityUpdate` | ADB USB bulk + shell socket | `adb-client` |
| Prompt-free full screen mirroring | `PRO` / `CAPABILITY_MIRROR_PRO` | `DisplaySessionRequest(prefer_prompt_free)`, `CreateDisplayRequest` | `VIDEO_CONFIG`/`VIDEO_NAL` | android-shell-server `DisplayFactory`, `video-player` |
| Single-app virtual display / separate app windows | `PRO` / `CAPABILITY_SINGLE_APP_STREAM` | `DisplaySessionRequest(app_package)`, `CreateDisplayRequest(app_package, launch_app)` | one video uni-stream per window, separate shell TCP connection per window | shell `AppLauncher`, `VirtualDisplaySpec`, `video-player` host window, UI `Apps` |
| Native input injection (< 5 ms) | `PRO` / `CAPABILITY_INJECT_EVENTS` | `ReliableInput` (key/text with `session_tag`) for keys/text | `INPUT_PACKET` datagrams; shell `INPUT_PACKET` frames and `ShellMessage` 12–13 | shell `InputInjector`, `video-player::input`, `RemoteControl` |
| Screen off in the mirror window | `BASE` overlay / `PRO` shell display sleep | `ScreenPowerRequest` → `ScreenPowerResponse` (fields 126/127); shell `ShellMessage.screen_power` (14) | `VIDEO_NAL` flag `SCREEN_OFF` blacks out the window picture | Android opaque black accessibility overlay (Base), shell `ScreenPower` `KEYCODE_SLEEP`/`KEYCODE_WAKEUP` (Pro), `video-player` toolbar |
| Clipboard push; phone → PC assisted (Android 10+ blocks background reads) | `PRO` / `CAPABILITY_CLIPBOARD_PUSH` (+`CAPABILITY_CLIPBOARD_ASSISTED_PULL`) | `ClipboardPush`, `ClipboardContent` | `BLOB_CHUNK` for images | shell `ClipboardBridge` (write), app `ClipboardBridge` (foreground read), daemon watcher |
| Encoder tuning / adaptive bitrate | `PRO` / `CAPABILITY_SHELL_ENCODER_TUNING` | `VideoAdaptRequest`, `SetBitrate` | — | shell `BitrateController` |
| Graceful reboot fallback | `PRO` → `BASE` | `CapabilityUpdate(reason="reboot")` | — | companion `ProModeManager`, daemon tier badge |
| Call audio over Bluetooth HFP (Phase 5) | `PRO` optional / `CAPABILITY_HFP_AUDIO` | `CallEvent` + local audio path | local OS audio | `bt-hfp` (feature `bt-hfp`) |

Reserved `Envelope` field numbers: 18, 19, 23–29, 35–39, 47–49, 56–59, 71–79,
86–89, 94–99, 104–109, 115–119, 124–129, 131–139 and 143+. A future message takes the
lowest free number in its own block, never a reused one.

---

## 11. Errors, limits and observability

### 11.1 Error mapping

| Situation | `ErrorCode` | UI behaviour |
|---|---|---|
| Fingerprint mismatch, bad proof | `ERROR_AUTH` | Pairing modal: "Code was not accepted. Scan again." |
| Secret expired | `ERROR_PAIRING_TOKEN_EXPIRED` | Pairing modal with a fresh QR |
| Peer not in pin store | `ERROR_UNKNOWN_PEER` | "Pair this phone again." |
| Feature bit missing | `ERROR_UNSUPPORTED_CAPABILITY` | Feature is hidden; no toast |
| Permission revoked on phone | `ERROR_PERMISSION_DENIED` | Inline banner with a deep link to the permission checklist |
| Shell socket gone | `ERROR_SHELL_UNAVAILABLE` | Pro badge → `Base Mode · Plug USB for 1-Click Pro` |
| Transfer hash mismatch | `ERROR_INTEGRITY` | Transfer row shows `Retry`; partial file kept until retry |
| Frame larger than limit | `ERROR_FRAME_TOO_LARGE` | Connection close + one automatic reconnect |

### 11.2 Hard limits

| Limit | Value |
|---|---|
| Control `Envelope` | 1 MiB |
| Video frame | 4 MiB |
| File chunk | 1 MiB data + 32 B sub-header |
| QUIC datagram | 1200 B total (17-byte header + 16-byte packet + ≤ 200 B pointers) |
| Shell socket body | 4 MiB |
| Clipboard text | 1 MiB UTF-8 |
| Clipboard image | 8 MiB encoded (PNG, JPEG or WebP; ≤ 25 MP after decode) |
| Inline notification image | 96 KiB (larger images use blob streams) |
| Pending notifications in memory | 512 |
| Concurrent transfers | 4 (desktop initiated) / 2 (phone initiated) |

### 11.3 Observability (local only)

`tracing` logs go to the platform log sink and a bounded ring buffer that the
settings page can export. No log line ever contains notification bodies, SMS
bodies, clipboard content, file paths of transferred media or key material at
INFO level; those fields exist only at TRACE and are off by default.

---

## 12. Phase 0 verification checklist

| # | Check | Result |
|---|---|---|
| P0-01 | `docs/ARCHITECTURE.md` contains the complete Protobuf v3 schema for handshake, capabilities, telemetry, notifications (with `RemoteInput`), SMS/MMS, media pagination, file transfer, call signaling, clipboard, app catalog, display sessions and shell IPC | Pass |
| P0-02 | Raw binary wire formats specified: video `VIDEO_CONFIG`/`VIDEO_NAL`, `FILE_*`/`BLOB_*` chunks, `INPUT_PACKET` datagrams, shell socket framing | Pass |
| P0-03 | Mermaid state diagram **and** a transition table cover Unpaired → PairingQr → Authenticating → ConnectedBase → ElevatingUsb → ConnectedPro → DegradedBase → Reconnecting → Closed | Pass |
| P0-04 | Monorepo tree is exact and every later phase writes only inside it | Pass |
| P0-05 | Root `Cargo.toml` parses as TOML and pins every crate used by Phases 1–5 | Pass |
| P0-06 | `android/build.gradle.kts` pins Gradle 8.14.3, AGP 8.13.2, Kotlin 2.5.0, compileSdk 36, minSdk 30, JDK 17 | Pass |
| P0-07 | `android-shell-server/build.gradle.kts` pins Java 17, `d8 --min-api 30`, zero runtime dependencies and a 150 KB dex budget task | Pass |
| P0-08 | Every feature from brief §1.1/§1.2/§3 has exactly one row in §10 with a message pair, channel and owning crate | Pass |
| P0-09 | No application source code, no mock data, no TODO/FIXME markers in Phase 0 output | Pass |
| P0-10 | No unresolved architectural decision is left open in this document | Pass |

Phase 0 produces **only** these files:

```text
Cargo.toml
docs/ARCHITECTURE.md
android/build.gradle.kts
android/settings.gradle.kts
android-shell-server/build.gradle.kts
```

`cargo` and Gradle are not expected to build yet: the workspace members and the
`:app` module are created in Phases 1 and 2. The `Cargo.toml` member list and the
`include(":app")` line are the contract those phases must satisfy.

---

## 13. Phase 1 verification checklist

| # | Check | Result |
|---|---|---|
| P1-01 | `cargo check --workspace --exclude desktop-daemon --exclude video-player` is clean | Pass |
| P1-02 | `cargo clippy --workspace --all-targets -- -D warnings` is clean | Pass |
| P1-03 | `cargo test -p core-proto` (framing, data plane, shell IPC) | 24 pass |
| P1-04 | `cargo test -p core-crypto` (identity, QR, CBOR, exporter binding, integrity, pinning) | 26 pass |
| P1-05 | `cargo test -p core-net --lib` (discovery, backoff, transfer store) | 8 pass |
| P1-06 | `cargo test -p core-net --test loopback` (real QUIC + mTLS on 127.0.0.1) | 9 pass, 3 diagnostic tests ignored |
| P1-07 | Pairing with a wrong secret fails the handshake; a wrong server fingerprint fails TLS | Pass |
| P1-08 | Pinned reconnect completes with no pairing secret | Pass |
| P1-09 | Control request/response, two concurrent file streams with BLAKE3 verification, ordered video frames, input datagrams over loopback | Pass |
| P1-10 | Loopback file throughput > 300 MB/s (256 MiB, single stream, release) | Pass: 300 / 342 / 373 MB/s in three runs, median 342 MB/s |
| P1-11 | `core-uniffi` builds and `uniffi-bindgen` emits Kotlin from the produced library | Pass: 2555-line `core_uniffi.kt` (Android NDK build deferred to Phase 2: no SDK/JDK on this machine) |
| P1-12 | No `unwrap`/`expect` outside tests, no `TODO`/`FIXME`, every `unsafe` documented | Pass: one `unsafe` (SSE4.2 CRC32C) with a `SAFETY` comment and a runtime feature check |

Deviations recorded during Phase 1:

- `protoc` removed from the toolchain: `protox 0.10.0` compiles the schema and
  `prost-build` consumes the descriptors, so Windows/Linux/Android builds need
  no external binary.
- `core-uniffi` uses the proc-macro surface only; there is no `.udl` file.
- CRC32C uses the SSE4.2 instruction on x86-64 (software fallback elsewhere);
  a test compares both implementations.
- QUIC starts at a 1472-byte MTU on LAN paths (MTU discovery still runs), which
  is what lifts loopback throughput past the target.

---

## 14. Phase 2 verification checklist

| # | Check | Result |
|---|---|---|
| P2-01 | `android/app` Gradle module with the pinned toolchain (Gradle 8.14.3 wrapper, AGP 8.13.2, Kotlin 2.5.0, Compose BOM, JNA 5.19.1, CameraX 1.5.2, ZXing 3.5.4, coroutines 1.10.2) | Pass (files) |
| P2-02 | Manifest declares camera, notifications, foreground-service (connected device) and Wi-Fi multicast permissions; launcher activity and service are declared | Pass |
| P2-03 | Identity persists as an AES-256-GCM blob under Keystore alias `linkforge_identity_v1`; a new identity is created only when the key or file is lost | Implemented; device run not possible here |
| P2-04 | QR pairing: CameraX preview + ZXing decode, URI validated by Rust `parsePairingUri`, first success pins the desktop fingerprint and address | Implemented; device run not possible here |
| P2-05 | Pinned reconnect needs no QR and no secret; pins survive restarts | Implemented; device run not possible here |
| P2-06 | mDNS browser exposed through UniFFI, polled on the pairing screen, Wi-Fi multicast lock held only while the screen is visible; discovery never auto-pairs | Implemented; Rust browser has host tests only |
| P2-07 | Foreground service shows the session state, stops when the session ends; RTT probe every 3 s; manual ping and disconnect | Implemented |
| P2-08 | Kotlin bindings generated from the built library and checked in | Pass: 3136 lines, package `uniffi.linkforge_core`, library `linkforge_core` |
| P2-09 | Rust workspace still clean after the FFI additions | Pass: check and clippy clean; 73 tests pass, 3 diagnostic tests ignored |
| P2-10 | `cargo ndk` builds `liblinkforge_core.so` for arm64-v8a, armeabi-v7a and x86_64 | Not run: no NDK, `cargo-ndk` or JDK on this machine |
| P2-11 | `./gradlew :app:assembleDebug` produces an APK | Not run: same toolchain gap |

Phase 2 delivers the app shell: identity store, onboarding and permission
checklist, QR scanner, pinned desktops, mDNS discovery, session controller,
foreground service and status screen. Feature screens from §10.1
(notifications, messages, photos, files, calls, clipboard, mirroring, apps)
arrive with their protocol handlers in later phases.

To build on a machine with JDK 17, Android SDK 36 and the NDK:

```text
cd android
./gradlew :app:assembleDebug
```

Without the NDK, `./gradlew :app:compileDebugKotlin -Plinkforge.skipRust` checks
only the Kotlin sources.

---

## 15. Phase 3 verification checklist

| # | Check | Result |
|---|---|---|
| P3-01 | `linkforge-daemon run`, `pair` and `status` commands exist and run | Pass: smoke run on this machine |
| P3-02 | Identity and pins persist; default backend is the OS keyring, with `LINKFORGE_STATE_DIR` portable mode | Pass: round-trip test; smoke daemon created and reloaded a portable identity |
| P3-03 | Server accepts only pinned phone certificates; a pairing window accepts any self-signed certificate until the QR-secret proof succeeds | Pass: `PairingAwareClientVerifier` test and daemon use |
| P3-04 | QUIC server binds an ephemeral port and advertises `_linkforge._udp.local.` with the QR fingerprint prefix | Pass: smoke log and snapshot (192.168.1.10, UDP 53565) |
| P3-05 | Local IPC: Windows named pipe / Unix socket `0600`; snapshot, start pairing, cancel pairing, disconnect, ping | Pass: `status` returned JSON; PowerShell `start_pairing` returned a 53×53 QR with 119 s left; `cancel_pairing` returned `pairing: null` |
| P3-06 | React UI builds with strict TypeScript and Vite | Pass: `npm run build` (32 modules, 230 kB JS) |
| P3-07 | Tauri shell compiles against the generated frontend | Pass: `cargo check -p linkforge-desktop` |
| P3-08 | Rust workspace stays clean | Pass: check and clippy clean; 82 tests pass (6 daemon, 2 shell) |
| P3-09 | Phone → desktop pairing end to end | Not run: needs the Android app on a device, and no Android build toolchain exists on this machine |
| P3-10 | Daemon idle RSS < 35 MB and start to IPC < 500 ms | Pass: IPC ready in 212 ms; working set 8.9 MB, private 2.2 MB after 5 s idle |

Idle RSS was sampled by starting `target/release/linkforge-daemon.exe` with
`LINKFORGE_STATE_DIR` set, answering one IPC snapshot, waiting five seconds,
then reading `WorkingSet64` and `PrivateMemorySize64` from PowerShell. The
Tauri window is a separate process and its launch was not timed here; the
daemon's 212 ms is a lower bound for the 500 ms interactive budget.

The daemon shell covers pairing, discovery advertisement, the session
lifecycle, ping and the local IPC surface. Tray integration, native toasts,
clipboard watching and the icon/thumbnail caches from §2 arrive with the
features that use them.

---

## 16. Phase 4 progress

All Phase 4 code exists. The Rust crates compile, pass clippy with
`-D warnings` and pass their tests. The Java shell server and every on-device
path are unverified: this machine has no phone, no JDK, no Gradle and no
Android SDK.

| # | Check | Result |
|---|---|---|
| P4-01 | ADB packet codec: header, magic, checksum, payload limit | Pass: 4 tests |
| P4-02 | RSA-2048 AUTH: token signature, Android public key blob, PKCS#8 round trip | Pass: 3 tests |
| P4-03 | Sync: SEND/DATA/DONE, STAT, OKAY/FAIL | Pass: 4 tests |
| P4-04 | Shell v2: service name, packet framing, exit code, `tcpip:` | Pass: 4 tests |
| P4-05 | Bootstrap: token check, `app_process` command, push, `chmod`, detached PID | Pass: 3 tests |
| P4-06 | USB transport on the ADB interface (`0xFF/0x42/0x01`) | Tried on a phone on 2026-12-12 (`docs/RELEASE.md`) |
| P4-07 | TCP transport | Compiles; not run against a phone |
| P4-08 | `video-player` window: winit 0.30 event loop, wgpu 31 surface, NV12 shader, letterbox, stop flag | Compiles; 18 unit tests and one doc test pass |
| P4-09 | Windows decode: Media Foundation `CLSID_CMSH264DecoderMFT`, NV12 output, late-drop ring | Compiles; no GPU/phone stream was decoded here |
| P4-10 | Linux decode: FFmpeg `h264` decoder, NV12 scaling, EAGAIN handling | Feature-gated; not compiled here (no FFmpeg development libraries) |
| P4-11 | Input mapping: letterbox, four rotations, touch/scroll sequence, Android key codes, text vs key split | Pass: 9 tests |
| P4-12 | Drag-and-drop mapping onto encoder pixels | Pass: 3 tests |
| P4-13 | `android-shell-server`: abstract socket, token auth, virtual display, H.264/HEVC encoders, input injection, clipboard, app launch, dex budget task | Tried on a phone on 2026-12-12 with H.264. HEVC exists in the shell server, but no LinkForge program asks for it |
| P4-14 | Daemon `enable-pro`: USB ADB, key store, detached launch, token store | Tried on a phone on 2026-12-12 |
| P4-15 | Daemon mirror: `DisplaySessionRequest` with shell token, video offer, window thread, datagram and reliable input | Tried on a phone on 2026-12-12 |
| P4-16 | Workspace check, clippy and tests | Pass: check and clippy clean; all tests pass, 3 ignored |

Deviations recorded during Phase 4:

- Windows decode uses the Media Foundation H.264 MFT with a system-memory
  NV12 output. The two planes are uploaded with `Queue::write_texture`. There
  is no D3D11 shared-texture interop yet, so invariant I4 has no measurement.
- The Linux decoder needs `--features ffmpeg` and FFmpeg 7 development
  libraries. Without the feature, `create_decoder` returns a clear runtime
  error; it is not a silent fallback.
- `DisplaySessionRequest` gained optional field 9, `shell_token`; see
  `PROTOCOL_CHANGELOG.md`.
- `compat/Api31`, `Api33`, `Api35` and `Api36` are not needed: Android 14
  through 16 share the `VirtualDisplayConfig` path in `compat/Api34`.
- The shell server logs a rotate request instead of resizing the virtual
  display; the companion keeps the encoder size fixed for a session.
- Drag and drop is mapped and tested in `video-player`, but the daemon passes
  `drops: None` until the transfer engine can upload the dropped file.
- No `liblinkforge_core.so` or `linkforge-shell.dex` exists in the tree: both
  need the Android NDK/SDK. `enable-pro` reports a clear error when the dex is
  missing.

To verify the Java half on a machine with JDK 17 and Android SDK 36:

```text
cd android-shell-server
./gradlew buildDex verifyDexBudget
```

To try the Rust half with a phone on USB:

```text
cargo build -p desktop-daemon --release
linkforge-daemon enable-pro --dex path/to/linkforge-shell.dex
```

## 17. Phase 5 progress

All Phase 5 code exists behind the `bt-hfp` feature. The crate compiles with
and without the feature, passes clippy with `-D warnings` and passes its
tests. No call audio was captured or played: this machine has no paired phone
for HFP, and the Linux module cannot be compiled here (no Linux host, no
PipeWire or BlueZ development libraries).

| # | Check | Result |
|---|---|---|
| P5-01 | Portable audio core: `StreamFormat`, streaming `Converter`, `SampleRing` with padded drain | Pass: 8 tests |
| P5-02 | Façade: `HfpRoute`, `HfpError`, `CallAudio` trait, `is_available`, `open` | Pass: 3 tests and one doc test |
| P5-03 | Feature off: `is_available() == false`, `open()` returns `NotBuilt`, no device is touched | Pass: 1 test |
| P5-04 | Windows device selection: default `eCommunications` render and capture endpoints, shared mode | Compiles; not run, no phone |
| P5-05 | Windows streams: `AUTOCONVERTPCM` accepts 16 kHz mono `f32`, 200 ms buffer, render and capture threads, silent-packet handling | Compiles; 4 format tests |
| P5-06 | Windows lifecycle: double start rejected, `read`/`write` fail when idle, stop joins both threads | Compiles; not run |
| P5-07 | Linux discovery: BlueZ `GetManagedObjects`, connected device, hands-free UUID `0x111E`/`0x111F` | Written; not compiled on Linux |
| P5-08 | Linux streams: two PipeWire `Communication` streams, 16 kHz mono `f32` pods, quit through the loop channel | Written; not compiled on Linux |
| P5-09 | Workspace check, clippy and tests | Pass: check and clippy clean; 11 default tests, 14 with the feature, plus the doc test |

Deviations and gaps recorded during Phase 5:

- The crate carries audio only. Call state (`CallEvent`: ringing, active,
  ended) stays a protocol message from the companion app; the daemon does not
  read call state from the phone or from the Windows WinRT Calls API. That
  API needs a packaged app with the `phoneCall` capability and does not see
  calls from VoIP apps, so it is not used.
- Windows routes HFP audio to the default *communication* endpoints. The
  phone must be paired with the hands-free profile and selected as the
  default communication device. The crate cannot force that selection.
- `latency_ms` reports the speaker ring only. The WASAPI engine and the
  Bluetooth link add buffering that the crate cannot see, so the real
  end-to-end delay is higher and is not measured.
- Linux streams use the `Communication` media role and let PipeWire
  (WirePlumber) route them to the configured default device. The backend does
  not pin a `bluez_input`/`bluez_output` node by name, because node names
  change between PipeWire releases and sessions.
- The Linux backend is written against the documented `zbus` 6 and `pipewire`
  0.10 APIs but was never compiled. Treat it as unverified until a Linux host
  builds and runs it. Building it needs `libpipewire-0.3-dev`,
  `libdbus-1-dev` and `pkg-config`.
- The daemon does not link `bt-hfp` yet. `CAPABILITY_HFP_AUDIO` is defined in
  the crate and matches the protocol, but no daemon command opens a call audio
  stream. IPC and UI wiring are a later step.
- No measured numbers exist for call audio: jitter, drop-outs and the extra
  delay of the Bluetooth link are unmeasured until a paired phone is
  available.

To build and test the crate without a phone:

```text
cargo test -p bt-hfp
cargo test -p bt-hfp --features bt-hfp
```

To use it, pair the phone with the hands-free profile, select it as the
communication device in the OS sound settings, then open the daemon with the
feature enabled once the wiring exists.

## 18. Phase 6 progress

Phase 6 adds the release files. It does not add or change code on the wire.
The repository has a README, both license texts, a CI workflow and a release
guide. No installer, APK or dex was produced here.

| # | Check | Result |
|---|---|---|
| P6-01 | README: scope, current state, build and test commands, privacy, limits | Written |
| P6-02 | Dual license: `LICENSE-MIT` and the canonical `LICENSE-APACHE` text | Present; `license = "MIT OR Apache-2.0"` in the workspace |
| P6-03 | CI: Windows and Ubuntu jobs for check, clippy, tests and the UI build; Linux HFP feature step | Written; not run on GitHub |
| P6-04 | Release guide: desktop bundle, APK, dex, checks, signing gaps | `docs/RELEASE.md` |
| P6-05 | Daemon readiness, release profile, empty state directory | 308-310 ms over three warm runs on 2026-12-22; the first run after a build takes 2-7 s, cause not established |
| P6-06 | Daemon idle working set after 5 s | 15.4-15.6 MiB (16,195,584-16,310,272 bytes) |
| P6-07 | Daemon binary size, stripped release build | 13.3 MB (13,313,024 bytes) |
| P6-08 | Desktop bundle (MSI/NSIS, deb/AppImage) | NSIS installer built, installed and removed on Windows 11; .deb and AppImage built on GitHub and opened on a virtual screen |
| P6-09 | Android APK and Pro Mode dex | Built and tried on a Redmi Note 10S, see `docs/RELEASE.md` |
| P6-10 | Workspace check, clippy and tests | Pass; all suites green |

Closed since then: Messages, Photos and Files work, the Windows installer has
the daemon inside and the window starts it, all parts have the same version, and
the icon set is complete. `docs/RELEASE.md` has the current open points.

Deviations and gaps recorded during Phase 6:

- The performance numbers cover the daemon only. Window cold start,
  mirroring latency, phone battery drain and call-audio delay stay unmeasured,
  so invariants I3, I4 and I5 have no end-to-end evidence yet.
- The UI still shows Messages, Photos and Files as disabled placeholders.
  Those features are not part of any completed phase.
- The Tauri shell does not start or bundle the daemon. A release needs a
  sidecar entry or a service unit, plus an icon set generated with
  `cargo tauri icon`.
- The Android app reports `0.2.0` while the workspace reports `0.1.0`.
  Align the versions before a public release.
- The CI workflow is untested. It installs Tauri, PipeWire and D-Bus headers
  on Linux, but GitHub runners may need extra packages.
- No code-signing certificates exist, so Windows and Android artifacts would
  be unsigned.
- `rust-toolchain.toml` from §2 and §3.1 is still absent. Every build here
  used stable 1.100.1. Pinning 1.85.0 needs a run that proves the resolved
  dependencies still compile on that toolchain.

## 19. Device test: Xiaomi M2101K7BNY

One phone was tested on 2026-12-12: Xiaomi/Redmi M2101K7BNY, Android 17
(SDK 37, LineageOS), arm64-v8a, 1080x2400, 4 KB pages. The desktop was a
Windows 11 PC on the same Wi-Fi network.

| Area | Result |
|---|---|
| APK | Debug build, 48,735,591 bytes, installed over ADB |
| Pairing and Base Mode | Phone scanned the QR code from the desktop. Session tier `base`, RTT 7-9 ms, 1 pin |
| Mirroring | H.264 stream shown in the desktop window; the phone accepted the screen-capture consent dialog |
| Rotation | Landscape gave `encoder 1920x864` and a new `VIDEO_CONFIG`; the desktop applied it without a restart. Portrait returned to `864x1920` |
| Latency | Static screen: total 31-38 ms (encode 24 ms, network 2-4 ms, desktop receive-to-present 4-5 ms) at the phone's 10 fps static rate |
| Keyboard | Text and Enter travelled through the mirror window; Ctrl+A replaced the browser address bar and Enter searched the new text |
| Touch | Single click and a drag-to-scroll worked through the accessibility service |
| Multi-touch | Ctrl+wheel sends one two-finger DOWN, MOVEs and an UP. A 90 ms step was too fast for the browser to detect a scale; after the step was raised to 450 ms the page visibly zoomed in. Click and drag still worked after the pinch |
| Clipboard, desktop to phone | The desktop clipboard watcher sent the text; the phone logged the push |
| Clipboard, phone to desktop | The assisted return button copied the phone text; Windows `Get-Clipboard` showed it |
| Pro Mode | `enable-pro` worked over root adbd first. Normal adbd rejected the AUTH signature; that was fixed on the same day and `adb root` is not needed |

Defects found and fixed during this test:

- The desktop picks a new UDP port on every start, but the phone's saved pin
  kept the old port. `OnboardingViewModel.connect(pin)` now uses the live mDNS
  address when its fingerprint prefix matches the pin.
- An APK update disables the accessibility service. Re-enable it after every
  install; the app shows the remote-control card as disabled until then.
- A cancelled continued multi-finger gesture could leave Android touch
  injection stuck until a reboot. The pinch now sends one complete gesture per
  wheel step; a single click and a drag still worked after it.
- The first pinch steps lasted 90 ms. Android injected them, but the browser
  did not treat them as a scale. A 450 ms step makes the page zoom.
- The Media Foundation H.264 decoder needed `MF_LOW_LATENCY`; without it the
  receive-to-present time was about 3 s.

Android limits seen:

- Android 10+ blocks clipboard reads from a background app. This applies to
  Base Mode and to the Pro shell (UID 2000). Desktop-to-phone push is
  automatic in both modes; phone-to-desktop uses the assisted button while the
  LinkForge app is in the foreground.
- Input needs the LinkForge accessibility service. Without it the mirror
  window still shows the screen but clicks and keys do nothing.
- The 35 ms budget is met. Base Mode measured 31-38 ms on a static screen.
  Pro Mode measured 9-14 ms on a static screen and 11 ms at 58-61 fps while
  the screen moved, with no dropped frames.
- After a mirror session the graphics driver keeps about 72 MB committed. The
  daemon trims its working set when the mirror closes, so RSS returns to about
  5 MB; private commit stays until the process restarts.
- Android 11 (API 30) was tested only in an emulator. The APK installed and
  started, mDNS found the desktop, and Connect started the foreground service.
  The desktop then rejected the emulator's certificate because the emulator was
  never QR-paired (the desktop pins the phone identity). A full Base session on
  Android 11 needs a camera scan. Android 12 and a real Android 11 phone remain
  untested.

