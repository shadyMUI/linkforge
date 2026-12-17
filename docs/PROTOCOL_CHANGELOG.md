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

## v1 — Desktop update (2026-12-17)

- New `MediaDeleteRequest` (envelope tag 78) and `MediaDeleteResponse` (tag
  79). The desktop asks the phone to remove one gallery photo by MediaStore
  id; the envelope status carries the error when the phone cannot delete it.
  Deleting photos that belong to other apps needs All files access on the
  phone.
- FFI-only additions in `core-uniffi`: `SessionEvent::MediaDeleteRequested`
  and `SessionHandle::send_media_delete`.
- Local UI IPC only: `save_photo`, `download_file` and `upload_file` now queue
  a transfer and answer with a snapshot; new requests `cancel_transfer`,
  `retry_transfer`, `clear_transfers`, `fetch_photo_full` and `delete_photo`.
  The Tauri shell also exposes `fetch_photo_full`, `delete_photo`, `pick_folder`
  and `show_in_folder`. No data-plane frame changed.

## v1 — Desktop update 2 (2026-12-17)

- `ClipboardContent` gains field 7, `uint32 byte_length`: encoded image bytes on
  a `BLOB_CHUNK` bi-stream for phone → PC clipboard images. Older peers ignore
  the field.
- Clipboard images use the existing `CLIPBOARD_KIND_IMAGE` kind. The
  announcement (`ClipboardPush` or `ClipboardContent`) carries `mime`,
  `byte_length` and the BLAKE3 `blob_hash`; the encoded bytes (PNG, JPEG or
  WebP, ≤ 8 MiB) follow on a `BLOB_CHUNK` bi-stream whose `blob_id` is the
  first 16 bytes of the hash. No new envelope tags or data-plane frames.
- FFI-only additions in `core-uniffi`: `SessionEvent::ClipboardImage`,
  `SessionHandle::send_clipboard_image` and
  `SessionHandle::accept_clipboard_image`.

## v1 — Desktop update 3 (2026-12-17)

- New `ScreenPowerRequest` (envelope tag 126) with `bool off = 1`, and
  `ScreenPowerResponse` (tag 127) with `Status status = 1`. The desktop's
  mirror window asks the phone to turn the display off or back on.
- `ReliableInput` gains field 5, `uint32 session_tag = crc16(display_session_id)`,
  so keys and text from several Pro windows reach the right display session.
  A `session_tag` of 0 means "not tied to a window" (phone pane navigation keys).
- `DisplaySessionRequest.app_package` is now used: an empty value is the
  full-screen mirror, a package name creates a single-app Pro Mode display.
- `ShellMessage` gains fields 12 `KeyInput key_input`, 13 `TextInput text_input`
  and 14 `ScreenPowerRequest screen_power`. `INPUT_PACKET` frames from the
  companion to the shell carry touch and scroll for that connection's display.
- `VideoStream::set_screen_off` sets the existing `VIDEO_NAL` flag
  `SCREEN_OFF` (bit 3) on every later frame, so the desktop dims the picture
  while the window controls stay usable.
- FFI-only additions in `core-uniffi`: `session_tag` on `SessionEvent` touch,
  scroll, key and text events; `SessionEvent::VideoAdapt.session_id`;
  `SessionEvent::ScreenPowerRequested` and `SessionHandle::reply_screen_power`;
  `VideoStream::set_screen_off`.
- Local desktop IPC only: `start_app_window { package, label }` opens one app in
  its own Pro Mode window; the Tauri shell exposes `start_app_window`; the Apps
  section shows a per-app window button when the session is Pro. `mirror` in the
  snapshot remains the full-screen window only.
- No new data-plane frame type. Android shell dex size stays below the 150 KB
  budget.
