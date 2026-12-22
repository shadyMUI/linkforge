//! Data transfer objects the Tauri shell reads over IPC.
//!
//! Every snapshot is complete: the UI never keeps its own session state. The
//! pairing URI contains the one-time secret, so it is not part of a snapshot;
//! only the QR matrix leaves the daemon.

use serde::{Deserialize, Serialize};

/// Version reported in the device card.
pub const APP_VERSION: &str = env!("CARGO_PKG_VERSION");

/// This desktop.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DeviceView {
    /// Short device id.
    pub id: String,
    /// Display name.
    pub name: String,
    /// Certificate fingerprint, lowercase hex.
    pub fingerprint: String,
    /// QUIC UDP port.
    pub port: u16,
    /// Daemon version.
    pub version: String,
    /// LAN address advertised on the local link, if one exists.
    pub lan_address: Option<String>,
}

/// A short-lived pairing window.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PairingView {
    /// QR code for the URI.
    pub qr: QrMatrix,
    /// Seconds until the secret expires.
    pub expires_in_secs: u64,
}

/// Square QR matrix, row-major.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct QrMatrix {
    /// Number of cells per side.
    pub size: usize,
    /// `size * size` cells, `true` is dark.
    pub cells: Vec<bool>,
}

/// A connected phone.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SessionView {
    /// Peer display name.
    pub peer_name: String,
    /// Peer short device id.
    pub peer_id: String,
    /// Peer certificate fingerprint.
    pub peer_fingerprint: String,
    /// Session id from the handshake.
    pub session_id: String,
    /// Current QUIC round-trip estimate.
    pub rtt_ms: u64,
    /// Seconds since the session opened.
    pub connected_secs: u64,
    /// `base` or `pro`.
    pub tier: String,
}

/// One notification the phone sent to this desktop.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct NotificationView {
    /// Stable key from the phone; used as the React list key.
    pub key: String,
    /// App name shown in the row.
    pub app: String,
    /// Package name, to mute the app.
    #[serde(default)]
    pub package: String,
    /// First line of the notification.
    pub title: String,
    /// Body text, may be empty.
    pub text: String,
    /// Post time, Unix milliseconds.
    pub posted_at_unix_ms: u64,
    /// True while the phone cannot dismiss it.
    pub ongoing: bool,
    /// Index of the reply action, or -1 when the app offers no reply.
    pub reply_action_index: i32,
}

/// One conversation in the Messages panel.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ConversationView {
    /// Provider thread id.
    pub thread_id: i64,
    /// Phone number or short code.
    pub address: String,
    /// Contact name when the phone has one.
    pub display_name: String,
    /// Text of the newest message.
    pub snippet: String,
    /// Send or receive time of the newest message, Unix milliseconds.
    pub last_message_unix_ms: u64,
    /// Messages the user has not read.
    pub unread_count: u32,
}

/// One message in the open conversation.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SmsView {
    /// Provider message id.
    pub message_id: i64,
    /// Provider thread id.
    pub thread_id: i64,
    /// Phone number or short code.
    pub address: String,
    /// True when the phone received the message.
    pub incoming: bool,
    /// Message text.
    pub body: String,
    /// Send or receive time, Unix milliseconds.
    pub timestamp_unix_ms: u64,
}

/// One photo in the Photos panel.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PhotoView {
    /// MediaStore id.
    pub media_id: i64,
    /// File name.
    pub display_name: String,
    /// MIME type.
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

/// One file or folder in the Files panel.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct FileView {
    /// Absolute path on the phone.
    pub path: String,
    /// Name shown in the row.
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

/// Everything the UI needs in one message.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Snapshot {
    /// This desktop.
    pub device: DeviceView,
    /// Number of paired phones.
    pub pins: usize,
    /// Open pairing window, if any.
    pub pairing: Option<PairingView>,
    /// Live session, if any.
    pub session: Option<SessionView>,
    /// Open mirror window, if any.
    #[serde(default)]
    pub mirror: Option<MirrorView>,
    /// Open Pro Mode app windows, in the order they opened.
    #[serde(default)]
    pub windows: Vec<WindowView>,
    /// Active notifications from the phone, newest first.
    #[serde(default)]
    pub notifications: Vec<NotificationView>,
    /// Notifications the phone removed since the session opened, newest first.
    #[serde(default)]
    pub history: Vec<NotificationView>,
    /// Conversations on the phone, newest first.
    #[serde(default)]
    pub conversations: Vec<ConversationView>,
    /// Thread id of the conversation the user opened, if any.
    #[serde(default)]
    pub thread_id: Option<i64>,
    /// Messages of the open conversation, oldest first.
    #[serde(default)]
    pub messages: Vec<SmsView>,
    /// Last SMS send failure, cleared by the next send.
    #[serde(default)]
    pub sms_error: Option<String>,
    /// Photos loaded from the phone, newest first.
    #[serde(default)]
    pub photos: Vec<PhotoView>,
    /// Page token for the next page, if one exists.
    #[serde(default)]
    pub photos_next: Option<String>,
    /// Open folder on the phone, empty when the panel is closed.
    #[serde(default)]
    pub files_path: String,
    /// Entries of the open folder, folders first.
    #[serde(default)]
    pub files: Vec<FileView>,
    /// True when the phone can write to the open folder.
    #[serde(default)]
    pub files_writable: bool,
    /// The folder has more entries than the list shows.
    pub files_more: bool,
    /// Last Files panel error, cleared by the next list.
    #[serde(default)]
    pub files_error: Option<String>,
    /// Queued, running and recent file transfers, oldest first.
    #[serde(default)]
    pub transfers: Vec<crate::transfers::TransferView>,
    /// Battery, network and sound state, after the phone sent it.
    #[serde(default)]
    pub status: Option<crate::phone::StatusView>,
    /// Track that plays on the phone.
    #[serde(default)]
    pub media: Option<crate::phone::MediaView>,
    /// Current call.
    #[serde(default)]
    pub call: Option<crate::phone::CallView>,
    /// True while "find my phone" rings.
    #[serde(default)]
    pub finding: bool,
    /// Choices the user made on this desktop.
    #[serde(default)]
    pub settings: crate::store::Settings,
}

/// The open mirror window.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MirrorView {
    /// Display session id chosen by the phone.
    pub session_id: String,
    /// Latest latency estimate, after the phone's first report.
    pub latency: Option<crate::mirror::LatencyEstimate>,
}

/// One open app window.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct WindowView {
    /// Package name of the app shown in the window.
    pub package: String,
    /// App name shown in the title bar.
    pub label: String,
    /// Display session id chosen by the phone.
    pub session_id: String,
}

/// Encode a URI as a QR matrix.
pub fn qr_matrix(uri: &str) -> Result<QrMatrix, String> {
    let code = qrcode::QrCode::new(uri.as_bytes()).map_err(|err| err.to_string())?;
    let size = code.width();
    let cells = code
        .to_colors()
        .into_iter()
        .map(|color| matches!(color, qrcode::Color::Dark))
        .collect::<Vec<_>>();
    if cells.len() != size * size {
        return Err("QR encoder returned an inconsistent matrix".to_owned());
    }
    Ok(QrMatrix { size, cells })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn qr_matrix_is_square_and_has_dark_cells() {
        let matrix = qr_matrix("linkforge://pair?ip=192.168.1.2&port=5000&v=1").unwrap();
        assert!(matrix.size >= 21);
        assert_eq!(matrix.cells.len(), matrix.size * matrix.size);
        assert!(matrix.cells.iter().any(|cell| *cell));
        assert!(matrix.cells.iter().any(|cell| !*cell));
    }

    #[test]
    fn snapshot_serializes_camel_case() {
        let snapshot = Snapshot {
            device: DeviceView {
                id: "00ff11aa".to_owned(),
                name: "Desktop".to_owned(),
                fingerprint: "f".repeat(64),
                port: 5000,
                version: APP_VERSION.to_owned(),
                lan_address: Some("192.168.1.2".to_owned()),
            },
            pins: 1,
            pairing: None,
            session: None,
            mirror: None,
            windows: Vec::new(),
            notifications: Vec::new(),
            history: Vec::new(),
            conversations: Vec::new(),
            thread_id: None,
            messages: Vec::new(),
            sms_error: None,
            photos: Vec::new(),
            photos_next: None,
            files_path: String::new(),
            files: Vec::new(),
            files_writable: false,
            files_more: false,
            files_error: None,
            transfers: Vec::new(),
            status: None,
            media: None,
            call: None,
            finding: false,
            settings: crate::store::Settings::default(),
        };
        let json = serde_json::to_value(&snapshot).unwrap();
        assert_eq!(json["device"]["lanAddress"], "192.168.1.2");
        assert!(json["pairing"].is_null());
        assert!(json["notifications"].as_array().is_some_and(Vec::is_empty));
        assert!(json["history"].as_array().is_some_and(Vec::is_empty));
        assert!(json["conversations"].as_array().is_some_and(Vec::is_empty));
        assert!(json["threadId"].is_null());
        assert!(json["transfers"].as_array().is_some_and(Vec::is_empty));
    }
}
