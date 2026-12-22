//! LinkForge wire protocol.
//!
//! Two layers live here and nowhere else:
//!
//! * **Control plane** — prost-generated protobuf messages (`linkforge.v1`),
//!   carried over the control bi-stream as `u32` big-endian length-prefixed
//!   frames ([`control`]).
//! * **Data plane** — fixed 17-byte binary headers for video, file/blob chunks
//!   and input datagrams ([`dataplane`]), plus the UID 2000 shell socket framing
//!   ([`shell`]).
//!
//! The schema itself is `proto/linkforge.proto`, a byte-for-byte copy of §6 of
//! `docs/ARCHITECTURE.md`.

#![cfg_attr(test, allow(clippy::unwrap_used, clippy::expect_used))]

/// Generated protobuf types. Generated code is exempt from our lint gates
/// because it is not hand-written and is regenerated on every build.
#[allow(clippy::all, clippy::pedantic)]
pub mod v1 {
    include!(concat!(env!("OUT_DIR"), "/linkforge.v1.rs"));
}

pub mod control;
pub mod dataplane;
pub mod shell;

pub use v1::*;

/// Capabilities every build advertises in Base Mode.
///
/// Pro-only capabilities (mirroring without consent, silent clipboard,
/// injection) are added after elevation.
#[must_use]
pub fn default_base_capabilities() -> DeviceCapabilities {
    let capabilities = [
        Capability::Notifications,
        Capability::NotificationReply,
        Capability::NotificationActions,
        Capability::Sms,
        Capability::Mms,
        Capability::MediaLibrary,
        Capability::MediaFullFetch,
        Capability::FileTransfer,
        Capability::Telemetry,
        Capability::QuickControls,
        Capability::MediaSession,
        Capability::CallSignaling,
        Capability::ClipboardPush,
        Capability::ClipboardAssistedPull,
        Capability::MirrorBase,
        Capability::AppsCatalog,
    ];
    let mut mask = 0u64;
    for capability in capabilities {
        mask |= capability as u64;
    }
    DeviceCapabilities {
        mask,
        tier: Tier::Base as i32,
        capabilities: capabilities.iter().map(|cap| *cap as i32).collect(),
        max_video_dimension: 1920,
        max_video_fps: 60,
        max_file_streams: 4,
        max_datagram_payload: MAX_DATAGRAM as u32,
    }
}

/// Size of a message on the wire, for callers that must stay below a limit.
pub fn encoded_len(message: &impl prost::Message) -> usize {
    message.encoded_len()
}

/// ALPN identifier for the LinkForge protocol.
pub const ALPN: &[u8] = b"linkforge/1";

/// Protocol version carried in `ClientHello`/`ServerHello`.
pub const PROTOCOL_VERSION: i32 = v1::ProtocolVersion::ProtocolVersion1 as i32;

/// Hard limit for a single control-plane message (1 MiB).
pub const MAX_CONTROL_MESSAGE: usize = 1024 * 1024;

/// Hard limit for a single video frame payload (4 MiB).
pub const MAX_VIDEO_PAYLOAD: usize = 4 * 1024 * 1024;

/// Hard limit for a clipboard image, in encoded bytes (8 MiB).
pub const MAX_CLIPBOARD_IMAGE_BYTES: usize = 8 * 1024 * 1024;

/// Hard limit for a single file-chunk payload: 1 MiB of data plus the 32-byte
/// sub-header (ARCHITECTURE §11.2).
pub const MAX_FILE_PAYLOAD: usize = 1024 * 1024 + 32;

/// Maximum shell socket body (4 MiB).
pub const MAX_SHELL_BODY: usize = 4 * 1024 * 1024;

/// Maximum size of one QUIC input datagram, including the 17-byte header.
pub const MAX_DATAGRAM: usize = 1200;

/// Maximum pointer records in one touch packet.
pub const MAX_POINTERS: usize = 10;
