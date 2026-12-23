# Protocol changelog

One entry per wire-visible change. FFI-only additions are listed separately
because they do not change what peers send.

## v1 — Phase 1 (2026-12-11)

- Initial `linkforge.proto` schema (`linkforge.v1`), 121 definitions.
- Control frames: 4-byte big-endian length, then one protobuf `Envelope`.
- Data frames: 17-byte little-endian header (`msg_type` u8, `pts_us` u64,
  `flags` u32, `payload_len` u32), then the payload. Types:
  `VIDEO_CONFIG`, `VIDEO_NAL`, `VIDEO_EOS`, `FILE_BEGIN`, `FILE_CHUNK`,
  `FILE_END`, `BLOB_CHUNK`, `STREAM_ACK`.
- Input datagrams (max 1200 bytes) and UDP-lite fallback via reliable input.
- Shell socket framing for the UID 2000 helper.
- mDNS service `_linkforge._udp.local.` with TXT keys `v`, `id`, `name`,
  `tier`, `fp`.
- Limits: control message 1 MiB, video payload 4 MiB, file payload 1 MiB +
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

## v1 — Pro Mode from the phone, 0.1.6 (2026-12-18)

- New `ProShellToken` (envelope tag 131): the phone sends the token of the
  shell server that it started with Shizuku. Empty means that none is running.

## v1 — PC control, 0.1.9 (2026-12-18)

- New `CAPABILITY_PC_REMOTE` (`1 << 23`), `PcScreenRequest` (tag 140),
  `PcScreenResponse` (tag 141) and `PcInput` (tag 142).
- New data frames `PC_SCREEN_FRAME` (`0x30`, one JPEG picture, at most 4 MiB)
  and `PC_SCREEN_EOS` (`0x31`, end of the stream), on a stream that the PC
  opens.

## v1 — 0.1.12 (2026-12-22)

All fields are new and optional: an older peer ignores them and sends 0.

- `MediaChunk` gains fields 6 `total_bytes` and 7 `mtime_unix_ms`; `FileChunk`
  gains the same as fields 8 and 9. They describe the original on the phone. A
  copy that resumes starts again when one of them changed, so a file never
  joins two versions. Without a size the desktop stops at 16 GiB.
- `PcScreenResponse` gains field 7 `stream_id`. The PC writes the same number
  in the `pts_us` field of every `PC_SCREEN_FRAME` header, and the phone skips
  a stream with another number. 0 turns the check off.
- `FileListResponse.next_page_token` is now `"more"` when the phone left entries
  out (over 2000 entries, or a list that does not fit in one message). There is
  still no request for the next page.
- A message above the 1 MiB control limit is refused by the sender. Before, it
  ended the session.
- FFI only: `send_media_chunk` and `send_file_chunk` take `total_bytes` and
  `mtime_unix_ms`.
- Local desktop IPC only: photo thumbnails travel as base64, `filesMore` is new
  in the snapshot, and the daemon refuses a request line above 64 KiB.

## v1 — PC control: sharp picture and text cursor (after 0.1.12, 2026-12-23)

All fields are new and optional. An older peer ignores them and sends 0, so an
old phone with a new PC, or the reverse, works as before.

- `PcScreenRequest` gains fields 5 `ack_frames` and 6 `caret`;
  `PcScreenResponse` gains 8 `ack_frames` and 9 `caret`. Each side uses the new
  messages only when both said yes.
- New `PcScreenAck` (tag 143): the phone confirms every picture. The PC keeps at
  most two pictures on the way, so a slow link shows fewer pictures and not old
  ones.
- New `PcCaret` (tag 144): the place of the text cursor of the PC, 0..1. Only a
  rectangle travels, never text, a window title or a field name.
- `PcInput` gains field 11 `tap`, the number of a finished left click.
  `PcCaret.tap` repeats it only when that click hit a text field.
- `max_width` may now go up to 2560. The PC never enlarges the picture, and it
  captures the real pixels of a scaled screen. Before, a 1920x1080 screen at
  125% was captured as 1536x864.
- FFI only: `start_pc_control` takes `caret`, `send_pc_pointer_button` takes
  `tap`, `PcScreenInfo` gains `stream_id` and `caret`, and `SessionEvent` gains
  `PcCaret`.
