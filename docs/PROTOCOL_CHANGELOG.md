# Protocol changelog

One entry per wire-visible change. FFI-only additions are listed separately
because they do not change what peers send.

## v1 — Phase 1 (2026-12-11)

- Initial `linkforge.proto` schema (`linkforge.v1`), 121 definitions.
- Control frames: 17-byte header (`kind` u8, `flags` u16, `msg_id` u32,
  `reply_to` u32, `payload_len` u32, `crc32c` u32), little-endian.
- Data frames: `VIDEO_CONFIG`, `VIDEO_NAL`, `FILE_BEGIN`, `FILE_CHUNK`,
  `FILE_END`, `BLOB_BEGIN`, `BLOB_CHUNK`, `BLOB_END`.
- Input datagrams (max 1200 bytes) and UDP-lite fallback via reliable input.
- Shell socket framing for the UID 2000 helper.
- mDNS service `_linkforge._udp.local.` with TXT keys `v`, `id`, `name`,
  `tier`, `fp`.
- Limits: control message 16 MiB, video payload 8 MiB, file payload 1 MiB +
  32 B, chunk 1 MiB, datagram 1200 B.
- QUIC: TLS 1.3 only, ALPN `linkforge/1`, 8 MiB stream window, 128 MiB
  connection window, initial MTU 1472.

## v1 — Phase 2 (2026-12-12)

- No wire change. The Android app uses the same protocol as Phase 1.
- FFI-only additions in `core-uniffi`:
  - `StoredIdentity { pkcs8, cert }` and `LinkForgeCore.export_identity` /
    `LinkForgeCore.from_stored_identity` for the Keystore-backed store.
  - `DiscoveredPeerInfo` and `Discovery` (`start`, `stop`, `peers`) wrapping the
    existing mDNS browser.
  - `PairingInfo` now returns the desktop `ip` and `port` directly. These are
    the same values already present in the QR URI; they are not sent again.

## v1 — Phase 3 (2026-12-12)

- No wire change. The desktop daemon implements the server side of the Phase 1
  handshake and control channel.
- Local UI IPC (not part of the peer protocol): one JSON request line and one
  JSON response line over a per-user named pipe on Windows or a `0600` Unix
  socket on Linux. Commands: `snapshot`, `start_pairing`, `cancel_pairing`,
  `disconnect`, `ping`.
- Pairing QR matrices travel to the UI as a flat `size × size` boolean array;
  the URI itself never enters the UI process, so the one-time secret stays in
  the daemon.

## v1 — Phase 4 (in progress, 2026-12-12)

- `DisplaySessionRequest` gains optional field 9, `shell_token` (string). It
  carries the 64 hex character token of the running UID 2000 shell server to
  the companion app. Empty means "Base Mode session". Older peers ignore the
  field, so the change is backward compatible on the same protocol version.
- No new data-plane frames: Pro Mode reuses `VIDEO_CONFIG`/`VIDEO_NAL`,
  `INPUT_PACKET` and `ReliableInput` exactly as defined in Phase 1.
- The UID 2000 shell socket uses the Phase 1 framing and the `ShellMessage`
  subset in ARCHITECTURE §6.8. `ShellHello.token` is new for Phase 4; it was
  always part of the frozen field numbers and did not need a schema edit.
- The `adb-client` crate speaks Google's ADB protocol to the phone over USB or
  TCP; ADB is not part of the LinkForge protocol and never carries LinkForge
  session keys. The RSA key that ADB uses is separate from the Ed25519
  identity.

## v1 — Phase 5 (2026-12-12)

- No wire change. Call audio stays on the operating system's Bluetooth HFP
  link; no audio sample ever enters the LinkForge protocol.
- `CAPABILITY_HFP_AUDIO` (`1 << 22`) is defined in the `bt-hfp` crate and
  matches the existing capability bit. The daemon does not advertise it yet.
- The crate's public surface is local Rust only (`HfpRoute`, `CallAudio`,
  `HfpError`, `is_available`, `open`). There is no FFI or IPC change.

## v1 — Phase 6 (2026-12-12)

- No wire change. Phase 6 adds release files only: README, dual license,
  CI workflow and `docs/RELEASE.md`.
- No protocol, FFI or IPC definition changed.

## v1 — Phase 7 (2026-12-13)

- New `MediaChunkRequest` (envelope tag 76) and `MediaChunk` (tag 77). The
  desktop asks for one chunk of a gallery photo by MediaStore id, and the phone
  answers with raw file bytes, the MIME type and a last-chunk flag. The viewer
  uses the existing `ThumbnailRequest` with a larger `max_dim` for its preview;
  save and copy use the original bytes from this chunk pair.
- The desktop daemon accepts `fetch_photo_preview` and `save_photo` over the
  local IPC pipe, and the Tauri shell exposes `save_photo`.

## v1 — Phase 8 (2026-12-14)

- New `ContactSearchRequest` (envelope tag 47) and `ContactSearchResponse`
  (tag 48): the desktop searches the phone's address book by name or number.
- `AppInfo.icon` (field 8): small WebP icon of the app. Older peers ignore it.
- When a peer ends a session, the QUIC close frame now carries the reason. The
  `SessionEnd` envelope can get lost when the connection closes, and the phone
  took a wanted disconnect for a broken link. Desktops that still send
  "control channel closed" are treated as a broken link, as before.
- New `WallpaperRequest` (tag 124) and `WallpaperResponse` (tag 125): home and
  lock screen pictures as WebP. `TelemetrySnapshot.wallpaper_hash` (field 19,
  already defined) is now filled and tells the desktop when to ask again.
- Scroll packets keep their layout, but `dx`/`dy` are now real encoder pixels,
  turned with the picture. Before, they were fixed wheel units and the phone
  multiplied them by two. Update both sides together.
- A desktop that was killed and starts again now answers packets of the old
  connection with a QUIC stateless reset. The phone reconnects at once and no
  longer waits for a timeout. No message changed.
