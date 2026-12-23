//! UniFFI facade for the LinkForge core.
//!
//! The Kotlin companion app talks to the Rust core through these objects. The
//! facade is intentionally thin: every operation maps to one `core-net` or
//! `core-crypto` call, and errors cross the FFI boundary as [`LinkError`].
//!
//! Scope: identity persistence, QR pairing, mDNS discovery, connection
//! lifecycle, session description, latency, event forwarding and the phone
//! side of Base Mode mirroring ([`video`]). Other feature RPCs (notifications,
//! SMS, media, files) build on the same session.

#![cfg_attr(test, allow(clippy::unwrap_used, clippy::expect_used))]

uniffi::setup_scaffolding!();

mod input;
mod pc;
pub mod phone;
pub mod video;

use core_crypto::verifier::PinnedServerVerifier;
use core_crypto::{DeviceIdentity, Fingerprint, IntegrityHasher, PairSecret, PairingPayload};
use core_net::discovery::Browser;
use core_net::endpoint::client_endpoint;
use core_net::session::{HandshakeOptions, PeerProfile, Session};
use core_net::NetError;
use std::collections::BTreeMap;
use std::future::Future;
use std::net::SocketAddr;
use std::pin::Pin;
use std::sync::{Arc, Mutex, OnceLock};
use std::task::{Context, Poll};
use tokio::task::JoinHandle;

/// Notifications accepted in one snapshot from the phone.
const MAX_NOTIFICATIONS: usize = 100;

/// Conversations accepted in one list from the phone.
const MAX_CONVERSATIONS: usize = 500;

/// Messages accepted in one page from the phone.
const MAX_THREAD_MESSAGES: usize = 200;

/// Photos accepted in one page from the phone.
const MAX_MEDIA_PAGE: usize = 500;

/// Largest thumbnail accepted in one control message.
const MAX_THUMBNAIL_BYTES: usize = 512 * 1024;

/// Entries accepted in one folder listing.
const MAX_FILE_ENTRIES: usize = 2000;

/// Bytes the entries of one folder may take, below the control message limit.
const MAX_FILE_LIST_BYTES: usize = core_proto::MAX_CONTROL_MESSAGE - 16 * 1024;

/// Page token of a folder that has more entries than one reply holds.
const FILES_LEFT_OUT: &str = "more";

/// Largest file chunk accepted in one message.
const MAX_FILE_CHUNK: usize = 512 * 1024;

/// Largest photo chunk accepted in one control message.
const MAX_MEDIA_CHUNK: usize = 512 * 1024;

/// The runtime that owns quinn sockets and timers for the mobile app.
///
/// UniFFI polls an `async fn` from the caller's thread, which has no Tokio
/// context. quinn looks the current handle up when it creates an endpoint and
/// fails with "no async runtime found", so every async export runs inside this
/// runtime instead.
fn runtime() -> Result<&'static tokio::runtime::Runtime, String> {
    static RUNTIME: OnceLock<Result<tokio::runtime::Runtime, String>> = OnceLock::new();
    RUNTIME
        .get_or_init(|| {
            tokio::runtime::Builder::new_multi_thread()
                .worker_threads(2)
                .enable_all()
                .thread_name("linkforge-core")
                .build()
                .map_err(|error| error.to_string())
        })
        .as_ref()
        .map_err(Clone::clone)
}

fn runtime_handle() -> Option<tokio::runtime::Handle> {
    runtime().ok().map(|runtime| runtime.handle().clone())
}

/// Future that enters the shared runtime on every poll.
struct RuntimePoll<F> {
    future: Pin<Box<F>>,
    handle: tokio::runtime::Handle,
}

impl<F: Future> Future for RuntimePoll<F> {
    type Output = F::Output;

    fn poll(self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<Self::Output> {
        let this = self.get_mut();
        let _enter = this.handle.enter();
        this.future.as_mut().poll(cx)
    }
}

/// Run `future` with the runtime entered, falling back to a plain poll when the
/// runtime cannot start.
async fn on_runtime<F: Future>(future: F) -> F::Output {
    match runtime_handle() {
        Some(handle) => {
            RuntimePoll {
                future: Box::pin(future),
                handle,
            }
            .await
        }
        None => future.await,
    }
}

/// Errors crossing the FFI boundary.
#[derive(Debug, thiserror::Error, uniffi::Error)]
#[uniffi(flat_error)]
pub enum LinkError {
    /// Invalid IP address, port, fingerprint or QR payload.
    #[error("invalid argument: {0}")]
    InvalidArgument(String),
    /// Transport or crypto failure.
    #[error("{0}")]
    Transport(String),
    /// The operation timed out.
    #[error("operation timed out")]
    Timeout,
    /// The session is already closed.
    #[error("session is closed")]
    Closed,
}

impl From<NetError> for LinkError {
    fn from(value: NetError) -> Self {
        match value {
            NetError::Timeout(_) => LinkError::Timeout,
            NetError::ChannelClosed => LinkError::Closed,
            other => LinkError::Transport(other.to_string()),
        }
    }
}

impl From<core_crypto::CryptoError> for LinkError {
    fn from(value: core_crypto::CryptoError) -> Self {
        LinkError::InvalidArgument(value.to_string())
    }
}

/// The pairing QR content, in both encodings used by the apps.
#[derive(Debug, Clone, uniffi::Record)]
pub struct PairingInfo {
    /// Canonical `linkforge://pair?...` URI (what the QR shows).
    pub uri: String,
    /// Same payload as CBOR bytes (future transports).
    pub cbor: Vec<u8>,
    /// Desktop certificate fingerprint, lowercase hex.
    pub fingerprint: String,
    /// Desktop device id.
    pub device_id: String,
    /// Desktop display name.
    pub device_name: String,
    /// Desktop LAN address to dial.
    pub ip: String,
    /// Desktop QUIC UDP port.
    pub port: u16,
    /// One-time secret, base64url. Never displayed in a UI.
    pub secret_b64url: String,
    /// Seconds the secret stays valid.
    pub ttl_seconds: u64,
}

/// Public description of a live session.
#[derive(Debug, Clone, uniffi::Record)]
pub struct SessionInfo {
    /// Session id (uuid v7 string).
    pub session_id: String,
    /// Peer device id.
    pub peer_device_id: String,
    /// Peer display name.
    pub peer_name: String,
    /// Peer certificate fingerprint, lowercase hex.
    pub peer_fingerprint: String,
    /// `base`, `pro` or `unknown`.
    pub tier: String,
    /// Capability bitmask.
    pub capabilities_mask: u64,
    /// Whether the peer advertised Pro Mode.
    pub pro_available: bool,
    /// Whether the peer can stream its screen for control from this phone.
    pub pc_remote_available: bool,
}

/// One finger in a touch event.
#[derive(Debug, Clone, Copy, PartialEq, uniffi::Record)]
pub struct TouchPoint {
    /// Pointer id; 0 is the primary finger.
    pub id: u32,
    /// X in encoder pixels.
    pub x: f32,
    /// Y in encoder pixels.
    pub y: f32,
}

/// One notification as the phone reports it to the desktop.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct RemoteNotification {
    /// Stable key from the phone; a replacement keeps the key.
    pub key: String,
    /// Package name of the app that posted it.
    pub package: String,
    /// Human readable app name.
    pub app_label: String,
    /// First line, usually the sender or the app name.
    pub title: String,
    /// Body text, already trimmed by the phone.
    pub text: String,
    /// Post time, Unix milliseconds.
    pub posted_at_unix_ms: u64,
    /// True while the notification cannot be dismissed.
    pub ongoing: bool,
    /// True when the user can dismiss it.
    pub clearable: bool,
    /// Index of the reply action, or -1 when the app offers no reply.
    pub reply_action_index: i32,
}

/// One conversation in the phone's Messages list.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct RemoteConversation {
    /// Provider thread id.
    pub thread_id: i64,
    /// Phone number or short code.
    pub address: String,
    /// Contact name when the phone has one; otherwise empty.
    pub display_name: String,
    /// Text of the newest message, trimmed by the phone.
    pub snippet: String,
    /// Send or receive time of the newest message, Unix milliseconds.
    pub last_message_unix_ms: u64,
    /// Messages the user has not read.
    pub unread_count: u32,
}

/// One SMS message in a conversation.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct RemoteSms {
    /// Provider message id.
    pub message_id: i64,
    /// Provider thread id.
    pub thread_id: i64,
    /// Phone number or short code.
    pub address: String,
    /// True when the phone received the message.
    pub incoming: bool,
    /// Message text, UTF-8.
    pub body: String,
    /// Send or receive time, Unix milliseconds.
    pub timestamp_unix_ms: u64,
}

/// One photo in the phone's gallery.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct RemotePhoto {
    /// MediaStore id.
    pub media_id: i64,
    /// File name shown in the grid.
    pub display_name: String,
    /// MIME type, for example `image/jpeg`.
    pub mime: String,
    /// Width in pixels.
    pub width: u32,
    /// Height in pixels.
    pub height: u32,
    /// File size in bytes.
    pub size_bytes: u64,
    /// Capture or add time, Unix milliseconds.
    pub date_taken_unix_ms: u64,
    /// Gallery folder name.
    pub bucket_name: String,
}

/// One file or folder in the phone's storage.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct RemoteFileEntry {
    /// Absolute path on the phone.
    pub path: String,
    /// Name shown in the list.
    pub name: String,
    /// True for a folder.
    pub is_dir: bool,
    /// Size in bytes; 0 for folders.
    pub size_bytes: u64,
    /// Last change time, Unix milliseconds.
    pub mtime_unix_ms: u64,
    /// True for a hidden entry.
    pub hidden: bool,
}

/// Session events forwarded to Kotlin.
#[derive(Debug, Clone, uniffi::Enum)]
pub enum SessionEvent {
    /// The connection is up and the fields describe the peer.
    Connected {
        /// Peer description.
        info: SessionInfo,
    },
    /// The control channel closed.
    Disconnected {
        /// Human readable reason.
        reason: String,
    },
    /// The desktop asks for a display session. Answer it with
    /// [`SessionHandle::reply_display`] and the same `msg_id`.
    DisplayRequested {
        /// `msg_id` of the request envelope.
        msg_id: u32,
        /// What the desktop asked for.
        request: video::DisplayRequest,
    },
    /// The desktop closed the display session.
    DisplayEnded {
        /// Display session id.
        session_id: String,
        /// Human readable reason.
        reason: String,
    },
    /// The desktop asks the encoder to change its rate or send a keyframe.
    VideoAdapt {
        /// Display session the request is for.
        session_id: String,
        /// New target bitrate in kbit/s; 0 keeps the current one.
        bitrate_kbps: u32,
        /// New frame-rate ceiling; 0 keeps the current one.
        max_fps: u32,
        /// Send a sync frame now.
        request_keyframe: bool,
    },
    /// The desktop turned the phone display off or on. Answer with
    /// [`SessionHandle::reply_screen_power`].
    ScreenPowerRequested {
        /// `msg_id` of the request envelope.
        msg_id: u32,
        /// True to turn the display off, false to turn it back on.
        off: bool,
    },
    /// The text cursor of the PC moved, appeared or went away. Positions are
    /// 0..1 across the picture.
    PcCaret {
        /// Stream that the message belongs to, see `PcScreenInfo`.
        stream_id: u32,
        /// False when no text field has the focus.
        visible: bool,
        /// Left edge.
        x: f32,
        /// Top edge.
        y: f32,
        /// Width; 0 is normal.
        width: f32,
        /// Height of the line of text.
        height: f32,
        /// Number of the click that hit this text field, or 0.
        tap: u32,
    },
    /// A touch from the mirror window, in encoder pixels.
    Touch {
        /// `crc16(display_session_id)`, to pick the right window.
        session_tag: u16,
        /// Android `MotionEvent` action: 0 down, 1 up, 2 move, 3 cancel.
        action: u8,
        /// One entry per finger. Pointer 0 is the primary finger.
        pointers: Vec<TouchPoint>,
        /// Desktop event time in milliseconds, for gesture timing.
        event_time_ms: u32,
    },
    /// A wheel step from the mirror window, in encoder pixels.
    Scroll {
        /// `crc16(display_session_id)`, to pick the right window.
        session_tag: u16,
        /// Cursor X in encoder pixels.
        x: f32,
        /// Cursor Y in encoder pixels.
        y: f32,
        /// Horizontal content movement.
        dx: f32,
        /// Vertical content movement; negative means scroll down.
        dy: f32,
    },
    /// A key press or release that must not be lost.
    Key {
        /// `crc16(display_session_id)`, to pick the right window.
        session_tag: u16,
        /// Android key code.
        keycode: u32,
        /// True for press, false for release.
        down: bool,
        /// Android meta state bits.
        meta_state: u32,
    },
    /// Text typed in the mirror window.
    Text {
        /// `crc16(display_session_id)`, to pick the right window.
        session_tag: u16,
        /// Committed text.
        text: String,
    },
    /// The desktop put text on its clipboard.
    Clipboard {
        /// Clipboard text, UTF-8.
        text: String,
        /// Android marked the clip sensitive; do not cache it.
        sensitive: bool,
    },
    /// The desktop put an image on its clipboard. Fetch its bytes once with
    /// [`SessionHandle::accept_clipboard_image`].
    ClipboardImage {
        /// Image MIME type: `image/png`, `image/jpeg` or `image/webp`.
        mime: String,
        /// Encoded image length in bytes.
        byte_length: u32,
        /// BLAKE3 root of the encoded bytes, lowercase hex.
        blob_hash: String,
        /// Android marked the clip sensitive; do not cache it.
        sensitive: bool,
    },
    /// The desktop asks to dismiss these notifications.
    NotificationDismiss {
        /// Notification keys from the last snapshot.
        keys: Vec<String>,
    },
    /// The desktop answered a notification with text.
    NotificationReply {
        /// Notification key from the last snapshot.
        key: String,
        /// Index of the reply action in the notification.
        action_index: u32,
        /// Text the user typed on the desktop.
        text: String,
    },
    /// The desktop opened the Messages panel and wants the conversation list.
    SmsListRequest {
        /// Maximum number of conversations to return.
        limit: u32,
    },
    /// The desktop opened one conversation.
    SmsThreadRequest {
        /// Provider thread id.
        thread_id: i64,
        /// Maximum number of messages to return.
        page_size: u32,
    },
    /// The desktop opened the Photos panel and wants one page of photos.
    MediaPageRequested {
        /// `msg_id` of the request envelope.
        msg_id: u32,
        /// Maximum number of photos to return.
        limit: u32,
        /// Opaque page token; empty for the first page.
        page_token: String,
    },
    /// The desktop asks for one chunk of a gallery photo.
    MediaChunkRequested {
        /// `msg_id` of the request envelope.
        msg_id: u32,
        /// Transfer id chosen by the desktop.
        transfer_id: String,
        /// MediaStore id.
        media_id: i64,
        /// Byte offset of the chunk.
        offset: u64,
        /// Largest accepted chunk.
        max_bytes: u32,
    },
    /// The desktop wants to delete one photo from the gallery.
    MediaDeleteRequested {
        /// `msg_id` of the request envelope.
        msg_id: u32,
        /// MediaStore id.
        media_id: i64,
    },
    /// The desktop needs one thumbnail.
    ThumbnailRequested {
        /// `msg_id` of the request envelope.
        msg_id: u32,
        /// MediaStore id.
        media_id: i64,
        /// Longest edge in pixels.
        max_dim: u32,
    },
    /// The desktop opened the Files panel and wants one folder.
    FileListRequested {
        /// `msg_id` of the request envelope.
        msg_id: u32,
        /// Absolute folder path; empty for the phone storage root.
        path: String,
    },
    /// The desktop asks for one chunk of a file.
    FileChunkRequested {
        /// `msg_id` of the request envelope.
        msg_id: u32,
        /// Transfer id chosen by the desktop.
        transfer_id: String,
        /// Absolute path on the phone.
        path: String,
        /// Byte offset of the chunk.
        offset: u64,
        /// Largest accepted chunk.
        max_bytes: u32,
    },
    /// The desktop wants to rename one file or folder on the phone.
    FileRenameRequested {
        /// `msg_id` of the request envelope.
        msg_id: u32,
        /// Operation id chosen by the desktop.
        op_id: String,
        /// Absolute path on the phone.
        path: String,
        /// New name only, without a folder.
        new_name: String,
    },
    /// The desktop wants to delete one file or folder on the phone.
    FileDeleteRequested {
        /// `msg_id` of the request envelope.
        msg_id: u32,
        /// Operation id chosen by the desktop.
        op_id: String,
        /// Absolute path on the phone.
        path: String,
        /// True to remove a folder with all its content.
        recursive: bool,
    },
    /// The desktop sends one chunk of a file to the phone.
    FileChunkReceived {
        /// `msg_id` of the request envelope.
        msg_id: u32,
        /// Transfer id chosen by the desktop.
        transfer_id: String,
        /// Sequence number of the chunk.
        seq: u32,
        /// Byte offset of this chunk in the file.
        offset: u64,
        /// File name to create in the target folder.
        file_name: String,
        /// Folder on the phone.
        target_dir: String,
        /// Bytes of this chunk.
        data: Vec<u8>,
        /// True for the last chunk.
        last: bool,
    },
    /// The desktop sent a message from the phone.
    SmsSendRequest {
        /// Idempotency key chosen by the desktop.
        client_token: String,
        /// Provider thread id, or 0 for a conversation that does not exist yet.
        thread_id: i64,
        /// Numbers that receive the message.
        recipients: Vec<String>,
        /// Message text; never empty.
        body: String,
    },
    /// The desktop changed a phone setting or wants it to ring. Answer with
    /// [`SessionHandle::reply_quick_control`].
    QuickControlRequested {
        /// `msg_id` of the request envelope.
        msg_id: u32,
        /// What to change.
        action: phone::QuickAction,
        /// New media volume; only for `SetMediaVolume`.
        volume: u32,
        /// How long the phone rings; only for `RingStart`. 0 is the default.
        ring_duration_ms: u32,
    },
    /// The desktop pressed a music button.
    MediaControlRequested {
        /// What to do.
        action: phone::MediaAction,
        /// New position; only for `Seek`.
        seek_position_ms: u64,
    },
    /// The desktop wants the list of apps. Answer with
    /// [`SessionHandle::reply_apps`].
    AppListRequested {
        /// `msg_id` of the request envelope.
        msg_id: u32,
    },
    /// The desktop wants the home and lock screen pictures. Answer with
    /// [`SessionHandle::reply_wallpaper`].
    WallpaperRequested {
        /// `msg_id` of the request envelope.
        msg_id: u32,
    },
    /// The desktop wants to open one app. Answer with
    /// [`SessionHandle::reply_launch_app`].
    AppLaunchRequested {
        /// `msg_id` of the request envelope.
        msg_id: u32,
        /// Package name.
        package: String,
    },
    /// The desktop opened the Calls panel. Answer with
    /// [`SessionHandle::reply_call_log`].
    CallLogRequested {
        /// `msg_id` of the request envelope.
        msg_id: u32,
        /// Maximum number of calls to return.
        limit: u32,
    },
    /// The desktop wants to start a call. Answer with
    /// [`SessionHandle::reply_call_action`].
    DialRequested {
        /// `msg_id` of the request envelope.
        msg_id: u32,
        /// Number to call.
        number: String,
    },
    /// The desktop answered, refused or ended a call. Answer with
    /// [`SessionHandle::reply_call_action`].
    CallActionRequested {
        /// `msg_id` of the request envelope.
        msg_id: u32,
        /// Call id from the last call event.
        call_id: String,
        /// What to do.
        action: phone::CallCommand,
    },
    /// The desktop searches the address book. Answer with
    /// [`SessionHandle::reply_contacts`].
    ContactSearchRequested {
        /// `msg_id` of the request envelope.
        msg_id: u32,
        /// Part of a name or number; empty for the first contacts.
        query: String,
        /// Maximum number of contacts to return.
        limit: u32,
    },
    /// The desktop closed the session on purpose; do not reconnect.
    PeerClosed {
        /// Human readable reason.
        reason: String,
    },
    /// A control message arrived; `kind` is the protobuf body variant name.
    ControlMessage {
        /// `msg_id` of the incoming envelope.
        msg_id: u32,
        /// Protobuf `Envelope.body` variant name, e.g. `NotificationEvent`.
        kind: String,
    },
}

/// Callback implemented in Kotlin to receive session events.
#[uniffi::export(callback_interface)]
pub trait SessionListener: Send + Sync {
    /// One event from the session.
    fn on_event(&self, event: SessionEvent);
}

/// Identity bytes for the Android Keystore-backed file store.
#[derive(Debug, Clone, uniffi::Record)]
pub struct StoredIdentity {
    /// PKCS#8 DER of the Ed25519 private key.
    pub pkcs8: Vec<u8>,
    /// Self-signed certificate DER.
    pub cert: Vec<u8>,
}

/// A peer found with mDNS on the local link.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct DiscoveredPeerInfo {
    /// Short device id (8 hex characters).
    pub device_id: String,
    /// Display name.
    pub name: String,
    /// Advisory tier (`base` or `pro`).
    pub tier: String,
    /// First 16 hex characters of the certificate fingerprint.
    pub fingerprint_prefix: String,
    /// Reachable addresses, IPv4 first.
    pub addresses: Vec<String>,
    /// QUIC UDP port.
    pub port: u16,
}

/// The core object owned by the Kotlin app for its whole lifetime.
#[derive(uniffi::Object)]
pub struct LinkForgeCore {
    profile: Arc<PeerProfile>,
    capabilities_mask: u64,
}

impl std::fmt::Debug for LinkForgeCore {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("LinkForgeCore")
            .field("device_id", &self.profile.info.device_id)
            .finish_non_exhaustive()
    }
}

#[uniffi::export]
impl LinkForgeCore {
    /// Create a fresh identity.
    ///
    /// `device_kind` is `desktop` or `android`; `android_api` is 0 on desktop.
    #[uniffi::constructor]
    pub fn new(
        device_name: String,
        device_kind: String,
        android_api: u32,
        app_version: String,
    ) -> Result<Arc<Self>, LinkError> {
        let identity = DeviceIdentity::generate(&device_name)?;
        core_with_identity(identity, device_name, device_kind, android_api, app_version)
    }

    /// Reload an identity persisted with [`Self::export_identity`].
    #[uniffi::constructor]
    pub fn from_stored_identity(
        pkcs8: Vec<u8>,
        cert: Vec<u8>,
        device_name: String,
        device_kind: String,
        android_api: u32,
        app_version: String,
    ) -> Result<Arc<Self>, LinkError> {
        let identity = DeviceIdentity::from_stored(&pkcs8, &cert)?;
        core_with_identity(identity, device_name, device_kind, android_api, app_version)
    }

    /// Identity bytes, to encrypt with the Android Keystore and persist.
    #[must_use]
    pub fn export_identity(&self) -> StoredIdentity {
        StoredIdentity {
            pkcs8: self.profile.identity.pkcs8_der(),
            cert: self.profile.identity.cert_der().as_ref().to_vec(),
        }
    }

    /// Short device id (8 hex characters).
    #[must_use]
    pub fn device_id(&self) -> String {
        self.profile.info.device_id.clone()
    }

    /// Certificate fingerprint (64 hex characters).
    #[must_use]
    pub fn fingerprint(&self) -> String {
        self.profile.info.cert_fp_sha256.clone()
    }

    /// Capability bitmask this build advertises.
    #[must_use]
    pub fn capabilities_mask(&self) -> u64 {
        self.capabilities_mask
    }

    /// Build a pairing QR payload for the given LAN address and port.
    pub fn build_pairing(
        &self,
        ip: String,
        port: u16,
        secret_b64url: Option<String>,
    ) -> Result<PairingInfo, LinkError> {
        let ip: std::net::IpAddr = ip
            .parse()
            .map_err(|_| LinkError::InvalidArgument("invalid ip address".into()))?;
        let secret = match secret_b64url {
            Some(value) => PairSecret::from_base64url(&value)?,
            None => PairSecret::generate(),
        };
        let payload = PairingPayload::new(
            ip,
            port,
            self.profile.identity.fingerprint(),
            secret,
            self.profile.info.device_id.clone(),
            self.profile.info.name.clone(),
        )?;
        Ok(PairingInfo {
            uri: payload.encode_uri()?,
            cbor: payload.to_cbor()?,
            fingerprint: payload.fingerprint.to_hex(),
            device_id: payload.device_id.clone(),
            device_name: payload.device_name.clone(),
            ip: payload.ip.to_string(),
            port: payload.port,
            secret_b64url: payload.secret.to_base64url(),
            ttl_seconds: core_crypto::QR_TTL.as_secs(),
        })
    }

    /// Connect to a desktop as the phone.
    ///
    /// Pass `pairing_uri` on the first connection, or `peer_fingerprint` for a
    /// pinned reconnect.
    pub async fn connect(
        &self,
        ip: String,
        port: u16,
        peer_fingerprint: Option<String>,
        pairing_uri: Option<String>,
    ) -> Result<Arc<SessionHandle>, LinkError> {
        on_runtime(async move {
            let ip: std::net::IpAddr = ip
                .parse()
                .map_err(|_| LinkError::InvalidArgument("invalid address".into()))?;
            let address = SocketAddr::new(ip, port);

            let (fingerprint, options) = match (pairing_uri, peer_fingerprint) {
                (Some(uri), _) => {
                    let payload = PairingPayload::parse_uri(&uri)?;
                    let fingerprint = payload.fingerprint;
                    let options = HandshakeOptions::pairing(fingerprint, payload.secret.clone());
                    (fingerprint, options)
                }
                (None, Some(fp)) => {
                    let fingerprint = Fingerprint::from_hex(&fp)?;
                    (fingerprint, HandshakeOptions::pinned(fingerprint))
                }
                (None, None) => {
                    return Err(LinkError::InvalidArgument(
                        "either pairing_uri or peer_fingerprint is required".into(),
                    ))
                }
            };

            let verifier = Arc::new(PinnedServerVerifier::new(fingerprint));
            let bind = "0.0.0.0:0"
                .parse()
                .map_err(|_| LinkError::InvalidArgument("invalid bind address".into()))?;
            let endpoint = client_endpoint(&self.profile.identity, verifier, bind)?;

            let session = Session::connect(&endpoint, address, Arc::clone(&self.profile), options)
                .await
                .map_err(LinkError::from)?;

            Ok(Arc::new(SessionHandle {
                session: Arc::new(session),
                _endpoint: endpoint,
                pc: Mutex::new(None),
            }))
        })
        .await
    }
}

/// Parse a QR URI on the phone.
#[uniffi::export]
pub fn parse_pairing_uri(uri: String) -> Result<PairingInfo, LinkError> {
    let payload = PairingPayload::parse_uri(&uri)?;
    Ok(PairingInfo {
        uri: payload.encode_uri()?,
        cbor: payload.to_cbor()?,
        fingerprint: payload.fingerprint.to_hex(),
        device_id: payload.device_id.clone(),
        device_name: payload.device_name.clone(),
        ip: payload.ip.to_string(),
        port: payload.port,
        secret_b64url: payload.secret.to_base64url(),
        ttl_seconds: core_crypto::QR_TTL.as_secs(),
    })
}

/// Live mDNS discovery. Start it while the pairing screen is open.
#[derive(uniffi::Object)]
pub struct Discovery {
    peers: Arc<Mutex<BTreeMap<String, DiscoveredPeerInfo>>>,
    task: Mutex<Option<JoinHandle<()>>>,
}

impl std::fmt::Debug for Discovery {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Discovery { .. }")
    }
}

#[uniffi::export(async_runtime = "tokio")]
impl Discovery {
    /// Create a stopped browser.
    #[uniffi::constructor]
    #[must_use]
    pub fn new() -> Arc<Self> {
        Arc::new(Self {
            peers: Arc::new(Mutex::new(BTreeMap::new())),
            task: Mutex::new(None),
        })
    }

    /// Start browsing `_linkforge._udp.local.` on the local link.
    pub async fn start(&self) -> Result<(), LinkError> {
        on_runtime(async move {
            self.stop();
            let mut browser = Browser::start().map_err(LinkError::from)?;
            let peers = Arc::clone(&self.peers);
            let handle = tokio::spawn(async move {
                while let Some(peer) = browser.next_peer().await {
                    let mut addresses: Vec<String> =
                        peer.addresses.iter().map(ToString::to_string).collect();
                    addresses.sort();
                    let info = DiscoveredPeerInfo {
                        device_id: peer.device_id,
                        name: peer.name,
                        tier: peer.tier,
                        fingerprint_prefix: peer.fingerprint_prefix,
                        addresses,
                        port: peer.port,
                    };
                    if let Ok(mut map) = peers.lock() {
                        map.insert(info.device_id.clone(), info);
                    }
                }
            });
            let mut slot = self
                .task
                .lock()
                .map_err(|_| LinkError::Transport("discovery lock poisoned".into()))?;
            *slot = Some(handle);
            Ok(())
        })
        .await
    }

    /// Stop browsing and clear the peer list.
    pub fn stop(&self) {
        if let Ok(mut slot) = self.task.lock() {
            if let Some(handle) = slot.take() {
                handle.abort();
            }
        }
        if let Ok(mut peers) = self.peers.lock() {
            peers.clear();
        }
    }

    /// Peers seen since [`Self::start`], sorted by device id.
    #[must_use]
    pub fn peers(&self) -> Vec<DiscoveredPeerInfo> {
        self.peers
            .lock()
            .map(|map| map.values().cloned().collect())
            .unwrap_or_default()
    }
}

/// A live session, owned by Kotlin.
#[derive(uniffi::Object)]
pub struct SessionHandle {
    session: Arc<Session>,
    // Holding the endpoint keeps the UDP socket and driver alive for as long
    // as the session object exists.
    _endpoint: quinn::Endpoint,
    // Running PC screen stream, when the phone is controlling the PC.
    pc: Mutex<Option<pc::PcReceiver>>,
}

#[uniffi::export(async_runtime = "tokio")]
impl SessionHandle {
    /// Session description.
    #[must_use]
    pub fn info(&self) -> SessionInfo {
        let session = &self.session;
        SessionInfo {
            session_id: session.session_id.clone(),
            peer_device_id: session.peer.device_id.clone(),
            peer_name: session.peer.name.clone(),
            peer_fingerprint: session.peer.cert_fp_sha256.clone(),
            tier: tier_name(session.tier),
            capabilities_mask: session.capabilities.mask,
            pro_available: session.capabilities.mask & (core_proto::Capability::MirrorPro as u64)
                != 0,
            pc_remote_available: session.capabilities.mask
                & (core_proto::Capability::PcRemote as u64)
                != 0,
        }
    }

    /// Round-trip estimate in milliseconds.
    #[must_use]
    pub fn rtt_ms(&self) -> u64 {
        self.session.rtt_ms()
    }

    /// Session tag used in input datagrams.
    #[must_use]
    pub fn session_tag(&self) -> u16 {
        self.session.session_tag
    }

    /// Send a ping and return the echoed timestamp.
    pub async fn ping(&self, sent_at_unix_ms: u64) -> Result<u64, LinkError> {
        on_runtime(async move {
            let response = self
                .session
                .control
                .request(core_proto::Envelope {
                    msg_id: 0,
                    reply_to: 0,
                    status: None,
                    body: Some(core_proto::envelope::Body::Ping(core_proto::Ping {
                        sent_at_unix_ms,
                    })),
                })
                .await
                .map_err(LinkError::from)?;
            match response.body {
                Some(core_proto::envelope::Body::Pong(pong)) => Ok(pong.echoed_unix_ms),
                _ => Err(LinkError::Transport("peer did not answer with Pong".into())),
            }
        })
        .await
    }

    /// Answer a [`SessionEvent::DisplayRequested`].
    pub async fn reply_display(
        &self,
        msg_id: u32,
        reply: video::DisplayReply,
    ) -> Result<(), LinkError> {
        on_runtime(async move {
            let status = match reply.error {
                None => core_proto::Status {
                    code: core_proto::ErrorCode::Ok as i32,
                    message: String::new(),
                },
                Some(message) => core_proto::Status {
                    code: core_proto::ErrorCode::PermissionDenied as i32,
                    message,
                },
            };
            let envelope = core_proto::Envelope {
                msg_id: 0,
                reply_to: msg_id,
                status: None,
                body: Some(core_proto::envelope::Body::DisplaySessionResponse(
                    core_proto::DisplaySessionResponse {
                        session_id: reply.session_id,
                        display_id: String::new(),
                        codec: core_proto::VideoCodec::H264 as i32,
                        width: reply.width,
                        height: reply.height,
                        fps: reply.fps,
                        prompt_free: false,
                        status: Some(status),
                    },
                )),
            };
            self.session
                .control
                .send(envelope)
                .await
                .map_err(LinkError::from)
        })
        .await
    }

    /// Answer a [`SessionEvent::ScreenPowerRequested`]; `error` is empty on
    /// success.
    pub async fn reply_screen_power(&self, reply_to: u32, error: String) -> Result<(), LinkError> {
        on_runtime(async move {
            let status = if error.is_empty() {
                core_proto::Status {
                    code: core_proto::ErrorCode::Ok as i32,
                    message: String::new(),
                }
            } else {
                core_proto::Status {
                    code: core_proto::ErrorCode::PermissionDenied as i32,
                    message: error,
                }
            };
            let envelope = core_proto::Envelope {
                msg_id: 0,
                reply_to,
                status: None,
                body: Some(core_proto::envelope::Body::ScreenPowerResponse(
                    core_proto::ScreenPowerResponse {
                        status: Some(status),
                    },
                )),
            };
            self.session
                .control
                .send(envelope)
                .await
                .map_err(LinkError::from)
        })
        .await
    }

    /// Share the token of a shell server that the phone started itself.
    ///
    /// Pass an empty token to tell the desktop that no shell server runs.
    pub async fn send_pro_shell_token(&self, token: String) -> Result<(), LinkError> {
        let token = token.trim().to_owned();
        if !token.is_empty()
            && (token.len() != 64 || !token.bytes().all(|byte| byte.is_ascii_hexdigit()))
        {
            return Err(LinkError::InvalidArgument(
                "shell token must be 64 hex characters".to_owned(),
            ));
        }
        on_runtime(async move {
            let envelope = core_proto::Envelope {
                msg_id: 0,
                reply_to: 0,
                status: None,
                body: Some(core_proto::envelope::Body::ProShellToken(
                    core_proto::ProShellToken { token },
                )),
            };
            self.session
                .control
                .send(envelope)
                .await
                .map_err(LinkError::from)
        })
        .await
    }

    /// Send one second of encoder measurements to the desktop.
    pub async fn send_video_stats(
        &self,
        report: video::EncoderStatsReport,
    ) -> Result<(), LinkError> {
        on_runtime(async move {
            let envelope = core_proto::Envelope {
                msg_id: 0,
                reply_to: 0,
                status: None,
                body: Some(core_proto::envelope::Body::VideoStats(
                    core_proto::VideoStats {
                        session_id: report.session_id,
                        fps: report.fps,
                        bitrate_kbps: report.bitrate_kbps,
                        dropped_frames: report.dropped_frames,
                        rtt_ms: u32::try_from(self.session.rtt_ms()).unwrap_or(u32::MAX),
                        encode_latency_ms: report.encode_latency_ms,
                        ..Default::default()
                    },
                )),
            };
            self.session
                .control
                .send(envelope)
                .await
                .map_err(LinkError::from)
        })
        .await
    }

    /// Put UTF-8 text on the phone clipboard.
    pub async fn send_clipboard(&self, text: String) -> Result<(), LinkError> {
        if text.len() > core_proto::MAX_CONTROL_MESSAGE {
            return Err(LinkError::InvalidArgument(
                "clipboard text is too large".to_owned(),
            ));
        }
        on_runtime(async move {
            let envelope = core_proto::Envelope {
                msg_id: 0,
                reply_to: 0,
                status: None,
                body: Some(core_proto::envelope::Body::ClipboardPush(
                    core_proto::ClipboardPush {
                        kind: core_proto::ClipboardKind::Text as i32,
                        text,
                        mime: "text/plain".to_owned(),
                        ..Default::default()
                    },
                )),
            };
            self.session
                .control
                .send(envelope)
                .await
                .map_err(LinkError::from)
        })
        .await
    }

    /// Put an image on the phone clipboard and stream its encoded bytes.
    pub async fn send_clipboard_image(
        &self,
        mime: String,
        data: Vec<u8>,
        sensitive: bool,
    ) -> Result<(), LinkError> {
        let mime = mime.to_ascii_lowercase();
        if !matches!(mime.as_str(), "image/png" | "image/jpeg" | "image/webp") {
            return Err(LinkError::InvalidArgument(
                "unsupported clipboard image type".to_owned(),
            ));
        }
        if data.is_empty() || data.len() > core_proto::MAX_CLIPBOARD_IMAGE_BYTES {
            return Err(LinkError::InvalidArgument(
                "clipboard image is too large".to_owned(),
            ));
        }
        let byte_length = u32::try_from(data.len())
            .map_err(|_| LinkError::InvalidArgument("clipboard image is too large".to_owned()))?;
        let mut hasher = IntegrityHasher::new();
        hasher.update(&data);
        let blob_hash = hasher.finalize().root_hex;
        let blob_id = core_net::file_channel::blob_id_from_root(&blob_hash)
            .ok_or_else(|| LinkError::InvalidArgument("invalid blob hash".to_owned()))?;
        let captured_at_unix_ms = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |elapsed| elapsed.as_millis() as u64);
        on_runtime(async move {
            let envelope = core_proto::Envelope {
                msg_id: 0,
                reply_to: 0,
                status: None,
                body: Some(core_proto::envelope::Body::ClipboardContent(
                    core_proto::ClipboardContent {
                        kind: core_proto::ClipboardKind::Image as i32,
                        text: String::new(),
                        mime,
                        blob_hash,
                        sensitive,
                        captured_at_unix_ms,
                        byte_length,
                    },
                )),
            };
            self.session
                .control
                .send(envelope)
                .await
                .map_err(LinkError::from)?;
            let sender = core_net::file_channel::FileSender::new(self.session.connection.clone(), 0);
            sender
                .send_blob(blob_id, &data)
                .await
                .map_err(LinkError::from)?;
            Ok(())
        })
        .await
    }

    /// Receive the bytes announced by [`SessionEvent::ClipboardImage`].
    pub async fn accept_clipboard_image(
        &self,
        byte_length: u32,
        blob_hash: String,
    ) -> Result<Vec<u8>, LinkError> {
        let expected = usize::try_from(byte_length)
            .map_err(|_| LinkError::InvalidArgument("clipboard image is too large".to_owned()))?;
        if expected == 0 || expected > core_proto::MAX_CLIPBOARD_IMAGE_BYTES {
            return Err(LinkError::InvalidArgument(
                "clipboard image is too large".to_owned(),
            ));
        }
        let blob_id = core_net::file_channel::blob_id_from_root(&blob_hash)
            .ok_or_else(|| LinkError::InvalidArgument("invalid image hash".to_owned()))?;
        let connection = self.session.connection.clone();
        on_runtime(async move {
            let received = tokio::time::timeout(
                std::time::Duration::from_secs(10),
                core_net::file_channel::accept_blob(&connection, blob_id, expected),
            )
            .await
            .map_err(|_| LinkError::Timeout)?
            .map_err(LinkError::from)?;
            let mut hasher = IntegrityHasher::new();
            hasher.update(&received);
            if !hasher.finalize().matches(&blob_hash) {
                return Err(LinkError::Transport(
                    "clipboard image failed the integrity check".to_owned(),
                ));
            }
            Ok(received)
        })
        .await
    }

    /// Send the phone clipboard text to the desktop (assisted pull).
    pub async fn send_clipboard_content(
        &self,
        text: String,
        sensitive: bool,
    ) -> Result<(), LinkError> {
        if text.len() > core_proto::MAX_CONTROL_MESSAGE {
            return Err(LinkError::InvalidArgument(
                "clipboard text is too large".to_owned(),
            ));
        }
        let captured_at_unix_ms = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |elapsed| elapsed.as_millis() as u64);
        on_runtime(async move {
            let envelope = core_proto::Envelope {
                msg_id: 0,
                reply_to: 0,
                status: None,
                body: Some(core_proto::envelope::Body::ClipboardContent(
                    core_proto::ClipboardContent {
                        kind: core_proto::ClipboardKind::Text as i32,
                        text,
                        mime: "text/plain".to_owned(),
                        sensitive,
                        captured_at_unix_ms,
                        ..Default::default()
                    },
                )),
            };
            self.session
                .control
                .send(envelope)
                .await
                .map_err(LinkError::from)
        })
        .await
    }

    /// Replace the desktop's list with this snapshot of active notifications.
    ///
    /// The desktop keeps the newest list per session and clears it when the
    /// session ends. Newest first.
    pub async fn send_notifications(
        &self,
        notifications: Vec<RemoteNotification>,
    ) -> Result<(), LinkError> {
        if notifications.len() > MAX_NOTIFICATIONS {
            return Err(LinkError::InvalidArgument(
                "too many notifications in one snapshot".to_owned(),
            ));
        }
        let captured_at_unix_ms = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |elapsed| elapsed.as_millis() as u64);
        let active = notifications
            .into_iter()
            .enumerate()
            .map(|(rank, item)| {
                let actions = if item.reply_action_index >= 0 {
                    vec![core_proto::NotificationAction {
                        action_index: u32::try_from(item.reply_action_index).unwrap_or(0),
                        is_reply: true,
                        ..Default::default()
                    }]
                } else {
                    Vec::new()
                };
                core_proto::NotificationPosted {
                    notification: Some(core_proto::Notification {
                        key: item.key,
                        package_name: item.package,
                        app_label: item.app_label,
                        title: item.title,
                        text: item.text,
                        posted_at_unix_ms: item.posted_at_unix_ms,
                        is_ongoing: item.ongoing,
                        is_clearable: item.clearable,
                        actions,
                        ..Default::default()
                    }),
                    rank: i32::try_from(rank).unwrap_or(i32::MAX),
                }
            })
            .collect::<Vec<_>>();
        on_runtime(async move {
            let envelope = core_proto::Envelope {
                msg_id: 0,
                reply_to: 0,
                status: None,
                body: Some(core_proto::envelope::Body::NotificationSnapshot(
                    core_proto::NotificationSnapshot {
                        active,
                        captured_at_unix_ms,
                    },
                )),
            };
            self.session
                .control
                .send(envelope)
                .await
                .map_err(LinkError::from)
        })
        .await
    }

    /// Replace the desktop's conversation list.
    ///
    /// The desktop keeps the newest list per session. Newest first.
    pub async fn send_sms_conversations(
        &self,
        conversations: Vec<RemoteConversation>,
    ) -> Result<(), LinkError> {
        if conversations.len() > MAX_CONVERSATIONS {
            return Err(LinkError::InvalidArgument(
                "too many conversations in one snapshot".to_owned(),
            ));
        }
        let conversations = conversations
            .into_iter()
            .map(|item| core_proto::Conversation {
                thread_id: item.thread_id,
                address: item.address,
                display_name: item.display_name,
                snippet: item.snippet,
                last_message_unix_ms: item.last_message_unix_ms,
                unread_count: item.unread_count,
                ..Default::default()
            })
            .collect::<Vec<_>>();
        on_runtime(async move {
            let envelope = core_proto::Envelope {
                msg_id: 0,
                reply_to: 0,
                status: None,
                body: Some(core_proto::envelope::Body::ConversationListResponse(
                    core_proto::ConversationListResponse {
                        conversations,
                        next_page_token: String::new(),
                    },
                )),
            };
            self.session
                .control
                .send(envelope)
                .await
                .map_err(LinkError::from)
        })
        .await
    }

    /// Send the newest messages of one conversation.
    pub async fn send_sms_thread(
        &self,
        thread_id: i64,
        messages: Vec<RemoteSms>,
        has_more: bool,
    ) -> Result<(), LinkError> {
        if messages.len() > MAX_THREAD_MESSAGES {
            return Err(LinkError::InvalidArgument(
                "too many messages in one page".to_owned(),
            ));
        }
        let messages = messages.into_iter().map(sms_message).collect::<Vec<_>>();
        on_runtime(async move {
            let envelope = core_proto::Envelope {
                msg_id: 0,
                reply_to: 0,
                status: None,
                body: Some(core_proto::envelope::Body::ThreadResponse(
                    core_proto::ThreadResponse {
                        thread_id,
                        messages,
                        next_page_token: String::new(),
                        has_more,
                    },
                )),
            };
            self.session
                .control
                .send(envelope)
                .await
                .map_err(LinkError::from)
        })
        .await
    }

    /// Report the result of one SMS send; `error` is empty on success.
    pub async fn send_sms_result(
        &self,
        client_token: String,
        message_id: i64,
        thread_id: i64,
        error: String,
    ) -> Result<(), LinkError> {
        let sent = error.is_empty();
        on_runtime(async move {
            let envelope = core_proto::Envelope {
                msg_id: 0,
                reply_to: 0,
                status: None,
                body: Some(core_proto::envelope::Body::SendMessageResponse(
                    core_proto::SendMessageResponse {
                        message_id,
                        thread_id,
                        status: if sent {
                            core_proto::MessageStatus::Sent as i32
                        } else {
                            core_proto::MessageStatus::Failed as i32
                        },
                        client_token,
                        error: if sent {
                            None
                        } else {
                            Some(core_proto::Status {
                                code: core_proto::ErrorCode::Internal as i32,
                                message: error,
                            })
                        },
                    },
                )),
            };
            self.session
                .control
                .send(envelope)
                .await
                .map_err(LinkError::from)
        })
        .await
    }

    /// Answer a [`SessionEvent::MediaPageRequested`].
    pub async fn send_media_page(
        &self,
        reply_to: u32,
        photos: Vec<RemotePhoto>,
        next_page_token: String,
    ) -> Result<(), LinkError> {
        if photos.len() > MAX_MEDIA_PAGE {
            return Err(LinkError::InvalidArgument(
                "too many photos in one page".to_owned(),
            ));
        }
        let items = photos
            .into_iter()
            .map(|item| core_proto::MediaItem {
                media_id: item.media_id,
                kind: core_proto::MediaKind::Photo as i32,
                bucket_name: item.bucket_name,
                display_name: item.display_name,
                mime: item.mime,
                width: item.width,
                height: item.height,
                date_taken_unix_ms: item.date_taken_unix_ms,
                size_bytes: item.size_bytes,
                ..Default::default()
            })
            .collect::<Vec<_>>();
        on_runtime(async move {
            let envelope = core_proto::Envelope {
                msg_id: 0,
                reply_to,
                status: None,
                body: Some(core_proto::envelope::Body::MediaPageResponse(
                    core_proto::MediaPageResponse {
                        items,
                        next_page_token,
                        total_estimate: 0,
                    },
                )),
            };
            self.session
                .control
                .send(envelope)
                .await
                .map_err(LinkError::from)
        })
        .await
    }

    /// Answer a [`SessionEvent::ThumbnailRequested`].
    pub async fn send_thumbnail(
        &self,
        reply_to: u32,
        media_id: i64,
        mime: String,
        width: u32,
        height: u32,
        data: Vec<u8>,
    ) -> Result<(), LinkError> {
        if data.len() > MAX_THUMBNAIL_BYTES {
            return Err(LinkError::InvalidArgument(
                "thumbnail is too large".to_owned(),
            ));
        }
        let byte_length = u32::try_from(data.len()).unwrap_or(u32::MAX);
        on_runtime(async move {
            let envelope = core_proto::Envelope {
                msg_id: 0,
                reply_to,
                status: None,
                body: Some(core_proto::envelope::Body::ThumbnailResponse(
                    core_proto::ThumbnailResponse {
                        media_id,
                        mime,
                        width,
                        height,
                        byte_length,
                        stream_token: String::new(),
                        already_cached: true,
                        inline_data: data,
                    },
                )),
            };
            self.session
                .control
                .send(envelope)
                .await
                .map_err(LinkError::from)
        })
        .await
    }

    /// Answer a [`SessionEvent::MediaChunkRequested`] with one chunk.
    #[allow(clippy::too_many_arguments)]
    pub async fn send_media_chunk(
        &self,
        reply_to: u32,
        transfer_id: String,
        offset: u64,
        mime: String,
        data: Vec<u8>,
        last: bool,
        total_bytes: u64,
        mtime_unix_ms: u64,
        error: String,
    ) -> Result<(), LinkError> {
        if data.len() > MAX_MEDIA_CHUNK {
            return Err(LinkError::InvalidArgument(
                "photo chunk is too large".to_owned(),
            ));
        }
        let ok = error.is_empty();
        on_runtime(async move {
            let envelope = core_proto::Envelope {
                msg_id: 0,
                reply_to,
                status: Some(core_proto::Status {
                    code: if ok {
                        core_proto::ErrorCode::Ok as i32
                    } else {
                        core_proto::ErrorCode::Io as i32
                    },
                    message: error,
                }),
                body: Some(core_proto::envelope::Body::MediaChunk(
                    core_proto::MediaChunk {
                        transfer_id,
                        offset,
                        data,
                        last,
                        mime,
                        total_bytes,
                        mtime_unix_ms,
                    },
                )),
            };
            self.session
                .control
                .send(envelope)
                .await
                .map_err(LinkError::from)
        })
        .await
    }

    /// Answer a [`SessionEvent::MediaDeleteRequested`].
    pub async fn send_media_delete(
        &self,
        reply_to: u32,
        media_id: i64,
        error: String,
    ) -> Result<(), LinkError> {
        let ok = error.is_empty();
        on_runtime(async move {
            let envelope = core_proto::Envelope {
                msg_id: 0,
                reply_to,
                status: Some(core_proto::Status {
                    code: if ok {
                        core_proto::ErrorCode::Ok as i32
                    } else {
                        core_proto::ErrorCode::Io as i32
                    },
                    message: error,
                }),
                body: Some(core_proto::envelope::Body::MediaDeleteResponse(
                    core_proto::MediaDeleteResponse { media_id },
                )),
            };
            self.session
                .control
                .send(envelope)
                .await
                .map_err(LinkError::from)
        })
        .await
    }

    /// Answer a [`SessionEvent::FileListRequested`].
    pub async fn send_file_list(
        &self,
        reply_to: u32,
        path: String,
        entries: Vec<RemoteFileEntry>,
        free_bytes: u64,
        writable: bool,
        error: String,
    ) -> Result<(), LinkError> {
        let mut entries = entries
            .into_iter()
            .map(|item| core_proto::RemoteEntry {
                path: item.path,
                name: item.name,
                is_dir: item.is_dir,
                size_bytes: item.size_bytes,
                mtime_unix_ms: item.mtime_unix_ms,
                mime: String::new(),
                is_hidden: item.hidden,
            })
            .collect::<Vec<_>>();
        let next_page_token = if fit_entries(&mut entries) {
            FILES_LEFT_OUT.to_owned()
        } else {
            String::new()
        };
        let ok = error.is_empty();
        on_runtime(async move {
            let envelope = core_proto::Envelope {
                msg_id: 0,
                reply_to,
                status: Some(core_proto::Status {
                    code: if ok {
                        core_proto::ErrorCode::Ok as i32
                    } else {
                        core_proto::ErrorCode::PermissionDenied as i32
                    },
                    message: error,
                }),
                body: Some(core_proto::envelope::Body::FileListResponse(
                    core_proto::FileListResponse {
                        path,
                        entries,
                        next_page_token,
                        free_bytes,
                        writable,
                    },
                )),
            };
            self.session
                .control
                .send(envelope)
                .await
                .map_err(LinkError::from)
        })
        .await
    }

    /// Answer a [`SessionEvent::FileChunkRequested`] with one chunk.
    #[allow(clippy::too_many_arguments)]
    pub async fn send_file_chunk(
        &self,
        reply_to: u32,
        transfer_id: String,
        seq: u32,
        offset: u64,
        data: Vec<u8>,
        last: bool,
        total_bytes: u64,
        mtime_unix_ms: u64,
        error: String,
    ) -> Result<(), LinkError> {
        if data.len() > MAX_FILE_CHUNK {
            return Err(LinkError::InvalidArgument(
                "file chunk is too large".to_owned(),
            ));
        }
        let ok = error.is_empty();
        on_runtime(async move {
            let envelope = core_proto::Envelope {
                msg_id: 0,
                reply_to,
                status: Some(core_proto::Status {
                    code: if ok {
                        core_proto::ErrorCode::Ok as i32
                    } else {
                        core_proto::ErrorCode::Io as i32
                    },
                    message: error,
                }),
                body: Some(core_proto::envelope::Body::FileChunk(
                    core_proto::FileChunk {
                        transfer_id,
                        seq,
                        offset,
                        data,
                        last,
                        file_name: String::new(),
                        target_dir: String::new(),
                        total_bytes,
                        mtime_unix_ms,
                    },
                )),
            };
            self.session
                .control
                .send(envelope)
                .await
                .map_err(LinkError::from)
        })
        .await
    }

    /// Answer a [`SessionEvent::FileChunkReceived`] once the chunk is stored.
    pub async fn send_file_ack(
        &self,
        reply_to: u32,
        transfer_id: String,
        seq: u32,
        written: u64,
        error: String,
    ) -> Result<(), LinkError> {
        let ok = error.is_empty();
        on_runtime(async move {
            let envelope = core_proto::Envelope {
                msg_id: 0,
                reply_to,
                status: None,
                body: Some(core_proto::envelope::Body::FileChunkAck(
                    core_proto::FileChunkAck {
                        transfer_id,
                        seq,
                        written,
                        status: Some(core_proto::Status {
                            code: if ok {
                                core_proto::ErrorCode::Ok as i32
                            } else {
                                core_proto::ErrorCode::Io as i32
                            },
                            message: error,
                        }),
                    },
                )),
            };
            self.session
                .control
                .send(envelope)
                .await
                .map_err(LinkError::from)
        })
        .await
    }

    /// Answer a [`SessionEvent::FileRenameRequested`] or
    /// [`SessionEvent::FileDeleteRequested`]; `error` is empty on success.
    pub async fn send_file_op_result(
        &self,
        reply_to: u32,
        op_id: String,
        path: String,
        error: String,
    ) -> Result<(), LinkError> {
        let ok = error.is_empty();
        on_runtime(async move {
            let envelope = core_proto::Envelope {
                msg_id: 0,
                reply_to,
                status: Some(core_proto::Status {
                    code: if ok {
                        core_proto::ErrorCode::Ok as i32
                    } else {
                        core_proto::ErrorCode::Io as i32
                    },
                    message: error,
                }),
                body: Some(core_proto::envelope::Body::FileOpResult(
                    core_proto::FileOpResult {
                        op_id,
                        ok,
                        path,
                        message: String::new(),
                    },
                )),
            };
            self.session
                .control
                .send(envelope)
                .await
                .map_err(LinkError::from)
        })
        .await
    }

    /// Send the newest message of one conversation after it changed.
    pub async fn send_sms_update(
        &self,
        message: RemoteSms,
        unread_count: u32,
    ) -> Result<(), LinkError> {
        on_runtime(async move {
            let envelope = core_proto::Envelope {
                msg_id: 0,
                reply_to: 0,
                status: None,
                body: Some(core_proto::envelope::Body::MessageUpdate(
                    core_proto::MessageUpdate {
                        message: Some(sms_message(message)),
                        unread_count,
                    },
                )),
            };
            self.session
                .control
                .send(envelope)
                .await
                .map_err(LinkError::from)
        })
        .await
    }

    /// Open the video uni-stream and send the encoder configuration.
    pub async fn open_video(
        &self,
        config: video::VideoStreamConfig,
    ) -> Result<Arc<video::VideoStream>, LinkError> {
        on_runtime(video::open(&self.session.connection, config)).await
    }

    /// Ask the desktop to stream its screen to this phone.
    ///
    /// The desktop answers with the screen size and opens a stream of JPEG
    /// pictures. Read them with [`Self::next_pc_frame`]. With `caret` it also
    /// sends [`SessionEvent::PcCaret`] when its text cursor moves.
    pub async fn start_pc_control(
        &self,
        max_width: u32,
        quality: u32,
        max_fps: u32,
        caret: bool,
    ) -> Result<pc::PcScreenInfo, LinkError> {
        on_runtime(pc::start(
            &self.session,
            &self.pc,
            max_width,
            quality,
            max_fps,
            caret,
        ))
        .await
    }

    /// The newest picture of the desktop screen, waiting up to `timeout_ms`.
    ///
    /// `None` means no new picture arrived in time. `Closed` means the desktop
    /// ended the stream.
    pub async fn next_pc_frame(
        &self,
        timeout_ms: u32,
    ) -> Result<Option<pc::PcScreenFrame>, LinkError> {
        let stream = pc::stream_of(&self.pc)
            .ok_or_else(|| LinkError::InvalidArgument("no PC screen stream is running".into()))?;
        on_runtime(stream.wait_frame(timeout_ms)).await
    }

    /// Stop the PC screen stream.
    pub async fn stop_pc_control(&self) -> Result<(), LinkError> {
        on_runtime(pc::stop(&self.session, &self.pc)).await
    }

    /// Move the mouse pointer. `x` and `y` are 0..1 across the picture.
    pub async fn send_pc_pointer_move(&self, x: f32, y: f32) -> Result<(), LinkError> {
        on_runtime(pc::pointer_move(&self.session, x, y)).await
    }

    /// Press or release one mouse button: 1 left, 2 right, 3 middle.
    ///
    /// `tap` numbers the release that ends a click. The desktop sends it back in
    /// [`SessionEvent::PcCaret`] when the click hit a text field. 0 is no click.
    pub async fn send_pc_pointer_button(
        &self,
        x: f32,
        y: f32,
        button: u32,
        down: bool,
        tap: u32,
    ) -> Result<(), LinkError> {
        on_runtime(pc::pointer_button(&self.session, x, y, button, down, tap)).await
    }

    /// Turn the mouse wheel. Positive values scroll up; 1 is one notch.
    pub async fn send_pc_wheel(&self, x: f32, y: f32, wheel: f32) -> Result<(), LinkError> {
        on_runtime(pc::wheel(&self.session, x, y, wheel)).await
    }

    /// Press or release one key, with optional modifier bits.
    pub async fn send_pc_key(
        &self,
        key: String,
        down: bool,
        modifiers: u32,
    ) -> Result<(), LinkError> {
        on_runtime(pc::key(&self.session, key, down, modifiers)).await
    }

    /// Type UTF-8 text on the desktop.
    pub async fn send_pc_text(&self, text: String) -> Result<(), LinkError> {
        on_runtime(pc::text(&self.session, text)).await
    }

    /// Run a shortcut such as `ctrl+c`, `alt+tab` or `win+d`.
    pub async fn send_pc_shortcut(&self, combo: String) -> Result<(), LinkError> {
        on_runtime(pc::shortcut(&self.session, combo)).await
    }

    /// Close the session gracefully.
    pub async fn close(&self, reason: String) {
        on_runtime(async move {
            self.session.close(&reason).await;
        })
        .await;
    }

    /// Forward control events to a Kotlin listener until the session closes.
    pub fn listen(&self, listener: Box<dyn SessionListener>) {
        let listener: Arc<dyn SessionListener> = Arc::from(listener);
        let events = self.session.control.subscribe();
        let session = Arc::clone(&self.session);
        let Some(handle) = runtime_handle() else {
            return;
        };
        handle.spawn(input::pump(Arc::clone(&session), Arc::clone(&listener)));
        let closed_session = Arc::clone(&session);
        let closed_listener = Arc::clone(&listener);
        handle.spawn(async move {
            let cause = closed_session.connection.closed().await;
            closed_listener.on_event(closed_event(&cause));
        });
        handle.spawn(forward_events(session, events, listener));
    }
}

impl std::fmt::Debug for SessionHandle {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("SessionHandle")
            .field("session_id", &self.session.session_id)
            .finish_non_exhaustive()
    }
}

/// Hand every control event to `listener` until the desktop goes away.
async fn forward_events(
    session: Arc<Session>,
    mut events: tokio::sync::broadcast::Receiver<core_proto::Envelope>,
    listener: Arc<dyn SessionListener>,
) {
    let connection = session.connection.clone();
    loop {
        // The events that came before the disconnect are handled first.
        // This task owns the session, so the event channel never closes
        // by itself: only the connection says that the desktop is gone.
        let next = tokio::select! {
            biased;
            next = events.recv() => next,
            _ = connection.closed() => break,
        };
        match next {
            Ok(envelope) => {
                if let Some(reply) = pong_reply(&envelope) {
                    // After a disconnect the next round ends the loop.
                    let _ = session.control.send(reply).await;
                    continue;
                }
                listener.on_event(session_event(envelope));
            }
            Err(tokio::sync::broadcast::error::RecvError::Lagged(_)) => continue,
            Err(tokio::sync::broadcast::error::RecvError::Closed) => break,
        }
    }
}

/// Cut the list to what one reply can hold. True when entries were left out.
fn fit_entries(entries: &mut Vec<core_proto::RemoteEntry>) -> bool {
    let mut bytes = 0usize;
    let fitting = entries
        .iter()
        .take(MAX_FILE_ENTRIES)
        .take_while(|entry| {
            // Two more fields: the tag and the length of the entry.
            bytes = bytes.saturating_add(core_proto::encoded_len(*entry) + 8);
            bytes <= MAX_FILE_LIST_BYTES
        })
        .count();
    let cut = fitting < entries.len();
    entries.truncate(fitting);
    cut
}

/// Map one SMS record to the protobuf message.
fn sms_message(item: RemoteSms) -> core_proto::SmsMessage {
    core_proto::SmsMessage {
        message_id: item.message_id,
        thread_id: item.thread_id,
        address: item.address,
        direction: if item.incoming {
            core_proto::MessageDirection::Incoming as i32
        } else {
            core_proto::MessageDirection::Outgoing as i32
        },
        body: item.body,
        timestamp_unix_ms: item.timestamp_unix_ms,
        status: core_proto::MessageStatus::Sent as i32,
        ..Default::default()
    }
}

/// Map an unsolicited envelope to the event Kotlin acts on.
/// Answer for a `Ping`; `None` for every other message.
fn pong_reply(envelope: &core_proto::Envelope) -> Option<core_proto::Envelope> {
    let Some(core_proto::envelope::Body::Ping(ping)) = &envelope.body else {
        return None;
    };
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |elapsed| {
            u64::try_from(elapsed.as_millis()).unwrap_or(u64::MAX)
        });
    Some(core_proto::Envelope {
        msg_id: 0,
        reply_to: envelope.msg_id,
        status: None,
        body: Some(core_proto::envelope::Body::Pong(core_proto::Pong {
            sent_at_unix_ms: now,
            echoed_unix_ms: ping.sent_at_unix_ms,
        })),
    })
}

/// Tell a peer that closed on purpose from a link that broke.
fn closed_event(cause: &quinn::ConnectionError) -> SessionEvent {
    match cause {
        quinn::ConnectionError::ApplicationClosed(close)
            if close.reason.as_ref() != b"control channel closed" =>
        {
            SessionEvent::PeerClosed {
                reason: String::from_utf8_lossy(&close.reason).into_owned(),
            }
        }
        other => SessionEvent::Disconnected {
            reason: other.to_string(),
        },
    }
}

fn session_event(envelope: core_proto::Envelope) -> SessionEvent {
    use core_proto::envelope::Body;
    let envelope = match phone::phone_event(envelope) {
        Ok(event) => return event,
        Err(envelope) => envelope,
    };
    match envelope.body {
        Some(Body::DisplaySessionRequest(request)) => SessionEvent::DisplayRequested {
            msg_id: envelope.msg_id,
            request: video::DisplayRequest {
                app_package: request.app_package,
                width: request.width,
                height: request.height,
                dpi: request.dpi,
                max_fps: request.max_fps,
                codec: match core_proto::VideoCodec::try_from(request.codec) {
                    Ok(core_proto::VideoCodec::Hevc) => "hevc".to_owned(),
                    _ => "h264".to_owned(),
                },
                bitrate_kbps: request.bitrate_kbps,
                prefer_prompt_free: request.prefer_prompt_free,
                shell_token: request.shell_token,
            },
        },
        Some(Body::PcCaret(caret)) => SessionEvent::PcCaret {
            stream_id: caret.stream_id,
            visible: caret.visible,
            x: caret.x,
            y: caret.y,
            width: caret.width,
            height: caret.height,
            tap: caret.tap,
        },
        Some(Body::DisplaySessionEnd(end)) => SessionEvent::DisplayEnded {
            session_id: end.session_id,
            reason: end.reason,
        },
        Some(Body::ClipboardPush(push)) if push.kind == core_proto::ClipboardKind::Text as i32 => {
            SessionEvent::Clipboard {
                text: push.text,
                sensitive: push.sensitive,
            }
        }
        Some(Body::ClipboardPush(push))
            if push.kind == core_proto::ClipboardKind::Image as i32 =>
        {
            SessionEvent::ClipboardImage {
                mime: push.mime,
                byte_length: push.byte_length,
                blob_hash: push.blob_hash,
                sensitive: push.sensitive,
            }
        }
        Some(Body::NotificationDismiss(request)) => {
            SessionEvent::NotificationDismiss { keys: request.keys }
        }
        Some(Body::NotificationReply(request)) => SessionEvent::NotificationReply {
            key: request.key,
            action_index: request.action_index,
            text: request.text,
        },
        Some(Body::ConversationListRequest(request)) => SessionEvent::SmsListRequest {
            limit: request.limit,
        },
        Some(Body::ThreadRequest(request)) => SessionEvent::SmsThreadRequest {
            thread_id: request.thread_id,
            page_size: request.page_size,
        },
        Some(Body::SendMessageRequest(request)) => SessionEvent::SmsSendRequest {
            client_token: request.client_token,
            thread_id: request.thread_id,
            recipients: request.recipients,
            body: request.body,
        },
        Some(Body::MediaPageRequest(request)) => SessionEvent::MediaPageRequested {
            msg_id: envelope.msg_id,
            limit: request.limit,
            page_token: request.page_token,
        },
        Some(Body::ThumbnailRequest(request)) => SessionEvent::ThumbnailRequested {
            msg_id: envelope.msg_id,
            media_id: request.media_id,
            max_dim: request.max_dim,
        },
        Some(Body::MediaChunkRequest(request)) => SessionEvent::MediaChunkRequested {
            msg_id: envelope.msg_id,
            transfer_id: request.transfer_id,
            media_id: request.media_id,
            offset: request.offset,
            max_bytes: request.max_bytes,
        },
        Some(Body::MediaDeleteRequest(request)) => SessionEvent::MediaDeleteRequested {
            msg_id: envelope.msg_id,
            media_id: request.media_id,
        },
        Some(Body::FileListRequest(request)) => SessionEvent::FileListRequested {
            msg_id: envelope.msg_id,
            path: request.path,
        },
        Some(Body::FileChunkRequest(request)) => SessionEvent::FileChunkRequested {
            msg_id: envelope.msg_id,
            transfer_id: request.transfer_id,
            path: request.path,
            offset: request.offset,
            max_bytes: request.max_bytes,
        },
        Some(Body::FileOpRequest(request)) => match request.kind() {
            core_proto::FileOpKind::Rename => SessionEvent::FileRenameRequested {
                msg_id: envelope.msg_id,
                op_id: request.op_id,
                path: request.path,
                new_name: request.new_name,
            },
            core_proto::FileOpKind::Delete => SessionEvent::FileDeleteRequested {
                msg_id: envelope.msg_id,
                op_id: request.op_id,
                path: request.path,
                recursive: request.recursive,
            },
            core_proto::FileOpKind::Unspecified => SessionEvent::ControlMessage {
                msg_id: envelope.msg_id,
                kind: "FileOpRequest".to_owned(),
            },
        },
        Some(Body::FileChunk(chunk)) => SessionEvent::FileChunkReceived {
            msg_id: envelope.msg_id,
            transfer_id: chunk.transfer_id,
            seq: chunk.seq,
            offset: chunk.offset,
            file_name: chunk.file_name,
            target_dir: chunk.target_dir,
            data: chunk.data,
            last: chunk.last,
        },
        Some(Body::SessionEnd(end)) => SessionEvent::PeerClosed { reason: end.reason },
        Some(Body::VideoAdaptRequest(adapt)) => SessionEvent::VideoAdapt {
            session_id: adapt.session_id,
            bitrate_kbps: adapt.bitrate_kbps,
            max_fps: adapt.max_fps,
            request_keyframe: adapt.request_keyframe,
        },
        Some(Body::ScreenPowerRequest(request)) => SessionEvent::ScreenPowerRequested {
            msg_id: envelope.msg_id,
            off: request.off,
        },
        Some(Body::ReliableInput(input)) => {
            let session_tag = u16::try_from(input.session_tag & 0xFFFF).unwrap_or(0);
            match input.kind {
                Some(core_proto::reliable_input::Kind::Key(key)) => SessionEvent::Key {
                    session_tag,
                    keycode: key.keycode,
                    down: key.action == core_proto::KeyAction::Down as i32,
                    meta_state: key.meta_state,
                },
                Some(core_proto::reliable_input::Kind::Text(text)) => SessionEvent::Text {
                    session_tag,
                    text: text.text,
                },
                Some(core_proto::reliable_input::Kind::Scroll(scroll)) => SessionEvent::Scroll {
                    session_tag,
                    x: scroll.x,
                    y: scroll.y,
                    dx: scroll.dx,
                    dy: scroll.dy,
                },
                None => SessionEvent::ControlMessage {
                    msg_id: envelope.msg_id,
                    kind: "ReliableInput".to_owned(),
                },
            }
        }
        other => SessionEvent::ControlMessage {
            msg_id: envelope.msg_id,
            kind: other
                .as_ref()
                .map(body_kind)
                .unwrap_or("Unknown")
                .to_owned(),
        },
    }
}

fn body_kind(body: &core_proto::envelope::Body) -> &'static str {
    use core_proto::envelope::Body;
    match body {
        Body::ClientHello(_) => "ClientHello",
        Body::ServerHello(_) => "ServerHello",
        Body::AuthProof(_) => "AuthProof",
        Body::PairRequest(_) => "PairRequest",
        Body::PairResponse(_) => "PairResponse",
        Body::SessionEnd(_) => "SessionEnd",
        Body::Ping(_) => "Ping",
        Body::Pong(_) => "Pong",
        Body::CapabilityUpdate(_) => "CapabilityUpdate",
        Body::Telemetry(_) => "Telemetry",
        Body::TelemetrySubscribe(_) => "TelemetrySubscribe",
        Body::NotificationEvent(_) => "NotificationEvent",
        Body::NotificationSnapshot(_) => "NotificationSnapshot",
        Body::NotificationAction(_) => "NotificationAction",
        Body::NotificationReply(_) => "NotificationReply",
        Body::NotificationDismiss(_) => "NotificationDismiss",
        Body::ConversationListRequest(_) => "ConversationListRequest",
        Body::ConversationListResponse(_) => "ConversationListResponse",
        Body::ThreadRequest(_) => "ThreadRequest",
        Body::ThreadResponse(_) => "ThreadResponse",
        Body::SendMessageRequest(_) => "SendMessageRequest",
        Body::SendMessageResponse(_) => "SendMessageResponse",
        Body::MessageUpdate(_) => "MessageUpdate",
        Body::ContactSearchRequest(_) => "ContactSearchRequest",
        Body::ContactSearchResponse(_) => "ContactSearchResponse",
        Body::MediaPageRequest(_) => "MediaPageRequest",
        Body::MediaPageResponse(_) => "MediaPageResponse",
        Body::ThumbnailRequest(_) => "ThumbnailRequest",
        Body::ThumbnailResponse(_) => "ThumbnailResponse",
        Body::MediaFetchRequest(_) => "MediaFetchRequest",
        Body::MediaFetchResponse(_) => "MediaFetchResponse",
        Body::MediaChunkRequest(_) => "MediaChunkRequest",
        Body::MediaChunk(_) => "MediaChunk",
        Body::MediaDeleteRequest(_) => "MediaDeleteRequest",
        Body::MediaDeleteResponse(_) => "MediaDeleteResponse",
        Body::FileListRequest(_) => "FileListRequest",
        Body::FileListResponse(_) => "FileListResponse",
        Body::FileStatRequest(_) => "FileStatRequest",
        Body::FileStatResponse(_) => "FileStatResponse",
        Body::TransferOffer(_) => "TransferOffer",
        Body::TransferAccept(_) => "TransferAccept",
        Body::TransferProgress(_) => "TransferProgress",
        Body::TransferComplete(_) => "TransferComplete",
        Body::TransferCancel(_) => "TransferCancel",
        Body::RemoteMkdirRequest(_) => "RemoteMkdirRequest",
        Body::RemoteDeleteRequest(_) => "RemoteDeleteRequest",
        Body::FileChunkRequest(_) => "FileChunkRequest",
        Body::FileChunk(_) => "FileChunk",
        Body::FileChunkAck(_) => "FileChunkAck",
        Body::FileOpRequest(_) => "FileOpRequest",
        Body::FileOpResult(_) => "FileOpResult",
        Body::CallEvent(_) => "CallEvent",
        Body::CallActionRequest(_) => "CallActionRequest",
        Body::CallActionResponse(_) => "CallActionResponse",
        Body::DialRequest(_) => "DialRequest",
        Body::CallLogRequest(_) => "CallLogRequest",
        Body::CallLogResponse(_) => "CallLogResponse",
        Body::ClipboardPush(_) => "ClipboardPush",
        Body::ClipboardCaptureRequest(_) => "ClipboardCaptureRequest",
        Body::ClipboardCaptureResponse(_) => "ClipboardCaptureResponse",
        Body::ClipboardContent(_) => "ClipboardContent",
        Body::AppCatalogRequest(_) => "AppCatalogRequest",
        Body::AppCatalogResponse(_) => "AppCatalogResponse",
        Body::LaunchAppRequest(_) => "LaunchAppRequest",
        Body::LaunchAppResponse(_) => "LaunchAppResponse",
        Body::DisplaySessionRequest(_) => "DisplaySessionRequest",
        Body::DisplaySessionResponse(_) => "DisplaySessionResponse",
        Body::DisplaySessionEnd(_) => "DisplaySessionEnd",
        Body::VideoStats(_) => "VideoStats",
        Body::VideoAdaptRequest(_) => "VideoAdaptRequest",
        Body::ScreenPowerRequest(_) => "ScreenPowerRequest",
        Body::ScreenPowerResponse(_) => "ScreenPowerResponse",
        Body::MediaSessionState(_) => "MediaSessionState",
        Body::MediaControlRequest(_) => "MediaControlRequest",
        Body::QuickControlRequest(_) => "QuickControlRequest",
        Body::QuickControlResponse(_) => "QuickControlResponse",
        Body::WallpaperRequest(_) => "WallpaperRequest",
        Body::WallpaperResponse(_) => "WallpaperResponse",
        Body::ReliableInput(_) => "ReliableInput",
        Body::ProShellToken(_) => "ProShellToken",
        Body::PcScreenRequest(_) => "PcScreenRequest",
        Body::PcScreenResponse(_) => "PcScreenResponse",
        Body::PcInput(_) => "PcInput",
        Body::PcScreenAck(_) => "PcScreenAck",
        Body::PcCaret(_) => "PcCaret",
    }
}

fn base_capabilities() -> core_proto::DeviceCapabilities {
    core_proto::default_base_capabilities()
}

fn core_with_identity(
    identity: DeviceIdentity,
    device_name: String,
    device_kind: String,
    android_api: u32,
    app_version: String,
) -> Result<Arc<LinkForgeCore>, LinkError> {
    let kind = match device_kind.to_ascii_lowercase().as_str() {
        "desktop" => core_proto::DeviceKind::Desktop,
        "android" => core_proto::DeviceKind::Android,
        other => {
            return Err(LinkError::InvalidArgument(format!(
                "device_kind must be desktop or android, got {other}"
            )))
        }
    };
    let capabilities = base_capabilities();
    let capabilities_mask = capabilities.mask;
    let profile = PeerProfile::new(
        identity,
        &device_name,
        kind,
        android_api,
        &app_version,
        capabilities,
    );
    Ok(Arc::new(LinkForgeCore {
        profile: Arc::new(profile),
        capabilities_mask,
    }))
}

fn tier_name(tier: core_proto::Tier) -> String {
    match tier {
        core_proto::Tier::Pro => "pro".to_owned(),
        core_proto::Tier::Base | core_proto::Tier::Degraded => "base".to_owned(),
        core_proto::Tier::Unspecified => "unknown".to_owned(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_very_large_folder_is_cut_and_says_so() {
        let entry = |length: usize| core_proto::RemoteEntry {
            path: "p".repeat(length),
            ..Default::default()
        };
        let mut few = vec![entry(100); 10];
        assert!(!fit_entries(&mut few));
        assert_eq!(few.len(), 10);
        let mut many = vec![entry(10); MAX_FILE_ENTRIES + 1];
        assert!(fit_entries(&mut many));
        assert_eq!(many.len(), MAX_FILE_ENTRIES);
        let mut long = vec![entry(4000); 1000];
        assert!(fit_entries(&mut long));
        assert!(long.len() * 4000 < core_proto::MAX_CONTROL_MESSAGE);
    }

    struct Ignore;

    impl SessionListener for Ignore {
        fn on_event(&self, _event: SessionEvent) {}
    }

    #[tokio::test]
    async fn the_event_task_ends_and_frees_the_session_after_a_disconnect() {
        use core_crypto::verifier::{CapturingClientVerifier, PinnedServerVerifier};
        use core_crypto::{DeviceIdentity, PairSecret};
        use core_net::endpoint::{client_endpoint, server_endpoint};
        use core_net::session::{HandshakeOptions, PeerProfile};

        let address = "127.0.0.1:0".parse().unwrap();
        let profile = |name: &str, kind| {
            Arc::new(PeerProfile::new(
                DeviceIdentity::generate(name).unwrap(),
                name,
                kind,
                35,
                "0.1.0",
                core_proto::default_base_capabilities(),
            ))
        };
        let desktop = profile("Desktop", core_proto::DeviceKind::Desktop);
        let phone = profile("Phone", core_proto::DeviceKind::Android);
        let fingerprint = desktop.identity.fingerprint();
        let server = server_endpoint(
            &desktop.identity,
            Arc::new(CapturingClientVerifier::new(None)),
            address,
        )
        .unwrap();
        let client = client_endpoint(
            &phone.identity,
            Arc::new(PinnedServerVerifier::new(fingerprint)),
            address,
        )
        .unwrap();
        let secret = PairSecret::generate();
        let accept = async {
            let connection = server.accept().await.unwrap().await.unwrap();
            let options = HandshakeOptions::pairing_unpinned(secret.clone());
            Session::accept(connection, Arc::clone(&desktop), options)
                .await
                .unwrap()
        };
        let connect = Session::connect(
            &client,
            server.local_addr().unwrap(),
            Arc::clone(&phone),
            HandshakeOptions::pairing(fingerprint, secret.clone()),
        );
        let (desktop_session, phone_session) = tokio::join!(accept, connect);
        let session = Arc::new(phone_session.unwrap());
        let events = session.control.subscribe();
        let task = tokio::spawn(forward_events(
            Arc::clone(&session),
            events,
            Arc::new(Ignore),
        ));
        desktop_session.close("gone").await;
        tokio::time::timeout(std::time::Duration::from_secs(5), task)
            .await
            .expect("the task must end with the connection")
            .unwrap();
        assert_eq!(Arc::strong_count(&session), 1);
    }

    #[test]
    fn identity_and_pairing_round_trip() {
        let core =
            LinkForgeCore::new("Desktop".into(), "desktop".into(), 0, "0.1.0".into()).unwrap();
        assert_eq!(core.device_id().len(), 8);
        assert_eq!(core.fingerprint().len(), 64);
        assert_ne!(core.capabilities_mask(), 0);

        let info = core
            .build_pairing("192.168.1.30".into(), 51_234, None)
            .unwrap();
        assert!(info.uri.starts_with("linkforge://pair?"));
        assert_eq!(info.fingerprint, core.fingerprint());
        assert_eq!(info.ttl_seconds, 120);
        assert!(!info.cbor.is_empty());

        let parsed = parse_pairing_uri(info.uri.clone()).unwrap();
        assert_eq!(parsed.fingerprint, info.fingerprint);
        assert_eq!(parsed.device_id, info.device_id);
        assert_eq!(parsed.secret_b64url, info.secret_b64url);
        assert_eq!(parsed.ip, "192.168.1.30");
        assert_eq!(parsed.port, 51_234);
    }

    #[test]
    fn rejects_public_pairing_address() {
        let core =
            LinkForgeCore::new("Desktop".into(), "desktop".into(), 0, "0.1.0".into()).unwrap();
        assert!(core.build_pairing("8.8.8.8".into(), 5000, None).is_err());
    }

    #[test]
    fn rejects_unknown_device_kind() {
        assert!(LinkForgeCore::new("x".into(), "toaster".into(), 0, "0.1.0".into()).is_err());
    }

    #[test]
    fn stored_identity_round_trip() {
        let core =
            LinkForgeCore::new("Phone".into(), "android".into(), 34, "0.1.0".into()).unwrap();
        let stored = core.export_identity();
        assert!(!stored.pkcs8.is_empty());
        assert!(!stored.cert.is_empty());

        let reloaded = LinkForgeCore::from_stored_identity(
            stored.pkcs8,
            stored.cert,
            "Phone".into(),
            "android".into(),
            34,
            "0.1.0".into(),
        )
        .unwrap();
        assert_eq!(reloaded.fingerprint(), core.fingerprint());
        assert_eq!(reloaded.device_id(), core.device_id());
    }

    #[test]
    fn sms_record_maps_direction_and_time() {
        let record = RemoteSms {
            message_id: 1,
            thread_id: 2,
            address: "3000".to_owned(),
            incoming: true,
            body: "hi".to_owned(),
            timestamp_unix_ms: 9,
        };
        let message = sms_message(record);
        assert_eq!(
            message.direction,
            core_proto::MessageDirection::Incoming as i32
        );
        assert_eq!(message.timestamp_unix_ms, 9);
        assert_eq!(message.body, "hi");
        assert_eq!(message.status, core_proto::MessageStatus::Sent as i32);

        let outgoing = sms_message(RemoteSms {
            incoming: false,
            message_id: 2,
            ..sms_message_record()
        });
        assert_eq!(
            outgoing.direction,
            core_proto::MessageDirection::Outgoing as i32
        );
    }

    fn sms_message_record() -> RemoteSms {
        RemoteSms {
            message_id: 0,
            thread_id: 2,
            address: "3000".to_owned(),
            incoming: false,
            body: "hi".to_owned(),
            timestamp_unix_ms: 9,
        }
    }

    #[test]
    fn the_pc_caret_becomes_an_event() {
        let event = session_event(core_proto::Envelope {
            body: Some(core_proto::envelope::Body::PcCaret(core_proto::PcCaret {
                stream_id: 3,
                visible: true,
                x: 0.25,
                y: 0.5,
                width: 0.0,
                height: 0.02,
                tap: 8,
            })),
            ..Default::default()
        });
        match event {
            SessionEvent::PcCaret { stream_id, visible, x, y, height, tap, .. } => {
                assert_eq!((stream_id, visible, tap), (3, true, 8));
                assert_eq!((x, y, height), (0.25, 0.5, 0.02));
            }
            other => panic!("unexpected event: {other:?}"),
        }
    }

    #[test]
    fn sms_and_media_requests_become_events() {
        use core_proto::envelope::Body;
        let envelope = |body: Body, msg_id: u32| core_proto::Envelope {
            msg_id,
            reply_to: 0,
            status: None,
            body: Some(body),
        };

        match session_event(envelope(
            Body::ConversationListRequest(core_proto::ConversationListRequest {
                limit: 10,
                ..Default::default()
            }),
            4,
        )) {
            SessionEvent::SmsListRequest { limit } => assert_eq!(limit, 10),
            other => panic!("unexpected event: {other:?}"),
        }

        match session_event(envelope(
            Body::ThreadRequest(core_proto::ThreadRequest {
                thread_id: 7,
                page_size: 50,
                ..Default::default()
            }),
            5,
        )) {
            SessionEvent::SmsThreadRequest {
                thread_id,
                page_size,
            } => {
                assert_eq!(thread_id, 7);
                assert_eq!(page_size, 50);
            }
            other => panic!("unexpected event: {other:?}"),
        }

        match session_event(envelope(
            Body::MediaPageRequest(core_proto::MediaPageRequest {
                limit: 60,
                page_token: "p1".to_owned(),
                ..Default::default()
            }),
            6,
        )) {
            SessionEvent::MediaPageRequested { msg_id, limit, .. } => {
                assert_eq!(msg_id, 6);
                assert_eq!(limit, 60);
            }
            other => panic!("unexpected event: {other:?}"),
        }

        match session_event(envelope(
            Body::ThumbnailRequest(core_proto::ThumbnailRequest {
                media_id: 300,
                max_dim: 320,
            }),
            7,
        )) {
            SessionEvent::ThumbnailRequested {
                msg_id,
                media_id,
                max_dim,
            } => {
                assert_eq!(msg_id, 7);
                assert_eq!(media_id, 300);
                assert_eq!(max_dim, 320);
            }
            other => panic!("unexpected event: {other:?}"),
        }
    }

    #[test]
    fn file_rename_and_delete_become_events() {
        use core_proto::envelope::Body;
        let envelope = |body: Body, msg_id: u32| core_proto::Envelope {
            msg_id,
            reply_to: 0,
            status: None,
            body: Some(body),
        };

        match session_event(envelope(
            Body::FileOpRequest(core_proto::FileOpRequest {
                op_id: "op-1".to_owned(),
                kind: core_proto::FileOpKind::Rename as i32,
                path: "/storage/emulated/0/a.txt".to_owned(),
                new_name: "b.txt".to_owned(),
                recursive: false,
            }),
            8,
        )) {
            SessionEvent::FileRenameRequested {
                msg_id,
                op_id,
                path,
                new_name,
            } => {
                assert_eq!(msg_id, 8);
                assert_eq!(op_id, "op-1");
                assert_eq!(path, "/storage/emulated/0/a.txt");
                assert_eq!(new_name, "b.txt");
            }
            other => panic!("unexpected event: {other:?}"),
        }

        match session_event(envelope(
            Body::FileOpRequest(core_proto::FileOpRequest {
                op_id: "op-2".to_owned(),
                kind: core_proto::FileOpKind::Delete as i32,
                path: "/storage/emulated/0/Download".to_owned(),
                recursive: true,
                ..Default::default()
            }),
            9,
        )) {
            SessionEvent::FileDeleteRequested {
                msg_id,
                op_id,
                recursive,
                ..
            } => {
                assert_eq!(msg_id, 9);
                assert_eq!(op_id, "op-2");
                assert!(recursive);
            }
            other => panic!("unexpected event: {other:?}"),
        }
    }

    #[test]
    fn media_chunk_request_becomes_event() {
        use core_proto::envelope::Body;
        let envelope = core_proto::Envelope {
            msg_id: 12,
            reply_to: 0,
            status: None,
            body: Some(Body::MediaChunkRequest(core_proto::MediaChunkRequest {
                transfer_id: "t-1".to_owned(),
                media_id: 42,
                offset: 1024,
                max_bytes: 65_536,
            })),
        };
        match session_event(envelope) {
            SessionEvent::MediaChunkRequested {
                msg_id,
                transfer_id,
                media_id,
                offset,
                max_bytes,
            } => {
                assert_eq!(msg_id, 12);
                assert_eq!(transfer_id, "t-1");
                assert_eq!(media_id, 42);
                assert_eq!(offset, 1024);
                assert_eq!(max_bytes, 65_536);
            }
            other => panic!("unexpected event: {other:?}"),
        }
    }

    #[test]
    fn media_delete_request_becomes_event() {
        use core_proto::envelope::Body;
        let envelope = core_proto::Envelope {
            msg_id: 14,
            reply_to: 0,
            status: None,
            body: Some(Body::MediaDeleteRequest(core_proto::MediaDeleteRequest {
                media_id: 77,
            })),
        };
        match session_event(envelope) {
            SessionEvent::MediaDeleteRequested { msg_id, media_id } => {
                assert_eq!(msg_id, 14);
                assert_eq!(media_id, 77);
            }
            other => panic!("unexpected event: {other:?}"),
        }
    }

    #[test]
    fn clipboard_image_push_becomes_event() {
        use core_proto::envelope::Body;
        let push = |kind: core_proto::ClipboardKind| core_proto::Envelope {
            msg_id: 3,
            reply_to: 0,
            status: None,
            body: Some(Body::ClipboardPush(core_proto::ClipboardPush {
                kind: kind as i32,
                text: "caption".to_owned(),
                mime: "image/png".to_owned(),
                blob_hash: "ab".repeat(32),
                byte_length: 4096,
                sensitive: true,
                ..Default::default()
            })),
        };
        match session_event(push(core_proto::ClipboardKind::Image)) {
            SessionEvent::ClipboardImage {
                mime,
                byte_length,
                blob_hash,
                sensitive,
            } => {
                assert_eq!(mime, "image/png");
                assert_eq!(byte_length, 4096);
                assert_eq!(blob_hash, "ab".repeat(32));
                assert!(sensitive);
            }
            other => panic!("unexpected event: {other:?}"),
        }
        match session_event(push(core_proto::ClipboardKind::Text)) {
            SessionEvent::Clipboard { text, sensitive } => {
                assert_eq!(text, "caption");
                assert!(sensitive);
            }
            other => panic!("unexpected event: {other:?}"),
        }
    }

    #[test]
    fn a_ping_gets_a_matching_pong() {
        let ping = core_proto::Envelope {
            msg_id: 41,
            reply_to: 0,
            status: None,
            body: Some(core_proto::envelope::Body::Ping(core_proto::Ping {
                sent_at_unix_ms: 1_700,
            })),
        };
        let reply = pong_reply(&ping).unwrap();
        assert_eq!(reply.reply_to, 41);
        assert!(matches!(
            reply.body,
            Some(core_proto::envelope::Body::Pong(pong)) if pong.echoed_unix_ms == 1_700
        ));
        assert!(pong_reply(&reply).is_none());
    }

    #[test]
    fn discovery_starts_empty() {
        let discovery = Discovery::new();
        assert!(discovery.peers().is_empty());
        discovery.stop();
        assert!(discovery.peers().is_empty());
    }

    #[test]
    fn a_wanted_close_is_not_a_broken_link() {
        let close = |reason: &'static [u8]| {
            closed_event(&quinn::ConnectionError::ApplicationClosed(
                quinn::ApplicationClose {
                    error_code: 0u32.into(),
                    reason: reason.into(),
                },
            ))
        };
        assert!(matches!(
            close(b"desktop requested"),
            SessionEvent::PeerClosed { reason } if reason == "desktop requested"
        ));
        assert!(matches!(
            close(b"control channel closed"),
            SessionEvent::Disconnected { .. }
        ));
        assert!(matches!(
            closed_event(&quinn::ConnectionError::TimedOut),
            SessionEvent::Disconnected { .. }
        ));
    }

    #[test]
    fn capabilities_match_base_contract() {
        let capabilities = base_capabilities();
        assert!(capabilities
            .capabilities
            .contains(&(core_proto::Capability::Notifications as i32)));
        assert!(!capabilities
            .capabilities
            .contains(&(core_proto::Capability::MirrorPro as i32)));
        assert_eq!(capabilities.tier, core_proto::Tier::Base as i32);
    }
}
