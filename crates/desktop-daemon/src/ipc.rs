//! Local IPC between the daemon and the Tauri shell.
//!
//! Windows uses a named pipe (default DACL = creating user only). Linux uses a
//! Unix socket in `$XDG_RUNTIME_DIR` with mode `0600`. The protocol is one JSON
//! request line followed by one JSON response line per connection.

use crate::phone::{AppView, CallLogView, ContactView, WallpapersView};
use crate::projection::Snapshot;
use crate::Daemon;
use serde::{Deserialize, Serialize};
use std::sync::Arc;
use tokio::io::{AsyncBufReadExt, AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt, BufReader};

/// Named pipe used on Windows.
#[cfg(windows)]
pub const WINDOWS_PIPE: &str = r"\\.\pipe\linkforge-daemon-v1";

/// Maximum accepted request line.
const MAX_LINE: usize = 64 * 1024;

/// One IPC command.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "cmd", rename_all = "snake_case")]
pub enum Request {
    /// Read the current state.
    Snapshot,
    /// Open a 120 s pairing window.
    StartPairing,
    /// Close the pairing window.
    CancelPairing,
    /// Close the live session.
    Disconnect,
    /// End the daemon: the user quit LinkForge.
    Quit,
    /// Measure one round trip to the phone.
    Ping,
    /// Open the mirror window for the connected phone.
    StartMirror,
    /// Open one app in its own Pro Mode window.
    StartAppWindow {
        /// Package name of the app.
        package: String,
        /// Name shown in the title bar; may be empty.
        label: String,
    },
    /// Close the mirror window.
    StopMirror,
    /// Close one app window.
    CloseAppWindow {
        /// Package name of the app shown in the window.
        package: String,
    },
    /// Dismiss one notification on the phone.
    DismissNotification {
        /// Notification key from the last snapshot.
        key: String,
    },
    /// Reply to one notification on the phone.
    ReplyNotification {
        /// Notification key from the last snapshot.
        key: String,
        /// Index of the reply action.
        action_index: u32,
        /// Text the user typed.
        text: String,
    },
    /// Ask the phone for its conversation list again.
    FetchConversations,
    /// Open one conversation and load its newest messages.
    OpenThread {
        /// Provider thread id.
        thread_id: i64,
    },
    /// Close the open conversation and show the list.
    CloseThread,
    /// Load one page of photos from the phone.
    FetchPhotos {
        /// Opaque page token; empty for the first page.
        page_token: String,
    },
    /// Load one photo thumbnail from the phone.
    FetchThumbnail {
        /// MediaStore id.
        media_id: i64,
        /// Longest edge in pixels.
        #[serde(default)]
        max_dim: u32,
    },
    /// Load a large preview of one photo.
    FetchPhotoPreview {
        /// MediaStore id.
        media_id: i64,
    },
    /// Load the original bytes of one photo for the zoomable viewer.
    FetchPhotoFull {
        /// MediaStore id.
        media_id: i64,
    },
    /// Copy the original photo file to the desktop.
    SavePhoto {
        /// MediaStore id.
        media_id: i64,
        /// Suggested file name.
        name: String,
        /// Chosen desktop file path; empty uses Downloads\LinkForge.
        #[serde(default)]
        save_to: String,
    },
    /// Delete one photo from the phone gallery.
    DeletePhoto {
        /// MediaStore id.
        media_id: i64,
    },
    /// List one folder on the phone.
    ListFiles {
        /// Absolute path; empty opens the storage root.
        path: String,
    },
    /// Copy one phone file to the desktop.
    DownloadFile {
        /// Absolute path on the phone.
        path: String,
        /// Chosen desktop file path; empty uses Downloads\LinkForge.
        #[serde(default)]
        save_to: String,
    },
    /// Rename one file or folder on the phone.
    RenameFile {
        /// Absolute path on the phone.
        path: String,
        /// New name only, without a folder.
        new_name: String,
    },
    /// Delete one file or folder on the phone.
    DeleteFile {
        /// Absolute path on the phone.
        path: String,
    },
    /// Copy one desktop file to the open phone folder.
    UploadFile {
        /// Absolute path on the desktop.
        local_path: String,
        /// Folder on the phone.
        target_dir: String,
    },
    /// Stop one waiting or running transfer.
    CancelTransfer {
        /// Transfer id from the last snapshot.
        id: String,
    },
    /// Try a failed or cancelled transfer again.
    RetryTransfer {
        /// Transfer id from the last snapshot.
        id: String,
    },
    /// Remove the finished transfers from the list.
    ClearTransfers,
    /// Send one SMS from the phone.
    SendSms {
        /// Provider thread id.
        thread_id: i64,
        /// Numbers that receive the message.
        recipients: Vec<String>,
        /// Message text.
        body: String,
    },
    /// Send one SMS to a number that may have no conversation yet.
    SendNewSms {
        /// Phone number.
        number: String,
        /// Message text.
        body: String,
    },
    /// Dismiss every notification the phone can remove.
    ClearNotifications,
    /// Hide or show the notifications of one app on this desktop.
    MuteApp {
        /// Package name.
        package: String,
        /// App name, kept for the settings list.
        name: String,
        /// True to hide.
        muted: bool,
    },
    /// Change one phone setting, or make the phone ring.
    QuickControl {
        /// `dnd_on`, `dnd_off`, `ringer_silent`, `ringer_vibrate`,
        /// `ringer_normal`, `ring_start`, `ring_stop` or `volume`.
        action: String,
        /// New media volume, only for `volume`.
        #[serde(default)]
        volume: u32,
    },
    /// Press one music button.
    MediaControl {
        /// `play`, `pause`, `next`, `previous` or `seek`.
        action: String,
        /// New position, only for `seek`.
        #[serde(default)]
        position_ms: u64,
    },
    /// List the apps on the phone.
    ListApps,
    /// Read the home and lock screen pictures.
    Wallpapers,
    /// Open one app on the phone.
    LaunchApp {
        /// Package name.
        package: String,
    },
    /// Read the call log.
    CallLog,
    /// Start a call on the phone.
    Dial {
        /// Phone number.
        number: String,
    },
    /// Answer, refuse or end the current call.
    CallAction {
        /// `answer`, `reject` or `hang_up`.
        action: String,
    },
    /// Search the address book.
    SearchContacts {
        /// Part of a name or number.
        query: String,
    },
    /// Press `back`, `home` or `recents` while the screen is mirrored.
    PhoneKey {
        /// Key name.
        key: String,
    },
    /// Turn clipboard sharing on or off.
    SetClipboard {
        /// True to share.
        enabled: bool,
    },
    /// Use another language in the mirror window.
    SetLanguage {
        /// Language code; empty follows the system.
        language: String,
    },
    /// Forget every paired phone.
    ForgetPhones,
}

/// One IPC reply.
///
/// The snapshot carries a QR matrix; boxing it would only add an allocation
/// for a message that is serialized immediately.
#[allow(clippy::large_enum_variant)]
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum Response {
    /// Complete state.
    Snapshot {
        /// Current snapshot.
        snapshot: Snapshot,
    },
    /// Round trip measured by the daemon.
    Pong {
        /// Milliseconds.
        rtt_ms: u64,
    },
    /// One photo thumbnail or full image.
    Thumbnail {
        /// Image MIME type.
        mime: String,
        /// Encoded image bytes as base64. JSON numbers would need up to four
        /// characters per byte and far more memory in the window.
        data: String,
    },
    /// Apps on the phone.
    Apps {
        /// Sorted by name.
        apps: Vec<AppView>,
    },
    /// Home and lock screen pictures.
    Wallpapers {
        /// Base64 WebP.
        wallpapers: WallpapersView,
    },
    /// Call log.
    Calls {
        /// Newest first.
        calls: Vec<CallLogView>,
    },
    /// Contacts that match a search.
    Contacts {
        /// Sorted by name.
        contacts: Vec<ContactView>,
    },
    /// Command failed.
    Error {
        /// Human readable reason.
        message: String,
    },
}

/// Client-side IPC failure.
#[derive(Debug, thiserror::Error)]
pub enum IpcError {
    /// Nothing is listening; the daemon is not running.
    #[error("daemon is not running: {0}")]
    Unavailable(#[source] std::io::Error),
    /// Read or write failed.
    #[error("io: {0}")]
    Io(#[from] std::io::Error),
    /// JSON failed.
    #[error("json: {0}")]
    Json(#[from] serde_json::Error),
    /// The daemon closed the connection without a reply.
    #[error("daemon closed the connection")]
    Empty,
}

/// Open the daemon pipe. The window sends several requests at once, and Windows
/// answers "all pipe instances are busy" until the daemon opens the next one.
#[cfg(windows)]
async fn open_pipe(
    name: &str,
) -> std::io::Result<tokio::net::windows::named_pipe::NamedPipeClient> {
    const ERROR_PIPE_BUSY: i32 = 231;

    let mut attempts = 0;
    loop {
        match tokio::net::windows::named_pipe::ClientOptions::new().open(name) {
            Err(err) if err.raw_os_error() == Some(ERROR_PIPE_BUSY) && attempts < 200 => {
                attempts += 1;
                tokio::time::sleep(std::time::Duration::from_millis(10)).await;
            }
            other => return other,
        }
    }
}

/// Send one request and read one response.
pub async fn call(request: &Request) -> Result<Response, IpcError> {
    #[cfg(windows)]
    {
        let stream = open_pipe(WINDOWS_PIPE)
            .await
            .map_err(IpcError::Unavailable)?;
        return roundtrip(stream, request).await;
    }
    #[cfg(unix)]
    {
        let stream = tokio::net::UnixStream::connect(socket_path())
            .await
            .map_err(IpcError::Unavailable)?;
        return roundtrip(stream, request).await;
    }
    #[cfg(not(any(windows, unix)))]
    {
        let _ = request;
        Err(IpcError::Empty)
    }
}

async fn roundtrip<S>(stream: S, request: &Request) -> Result<Response, IpcError>
where
    S: AsyncRead + AsyncWrite + Unpin,
{
    let (read_half, mut write_half) = tokio::io::split(stream);
    let mut payload = serde_json::to_vec(request)?;
    payload.push(b'\n');
    write_half.write_all(&payload).await?;
    write_half.flush().await?;

    let mut reader = BufReader::new(read_half);
    let mut line = String::new();
    if reader.read_line(&mut line).await? == 0 {
        return Err(IpcError::Empty);
    }
    Ok(serde_json::from_str(line.trim_end())?)
}

/// Create the first pipe instance. It fails while another daemon owns the name,
/// so two daemons can never answer the same window. The short retry covers a
/// daemon that has just stopped.
#[cfg(windows)]
async fn claim_pipe(
    name: &str,
) -> std::io::Result<tokio::net::windows::named_pipe::NamedPipeServer> {
    use tokio::net::windows::named_pipe::ServerOptions;

    for _ in 0..8 {
        match ServerOptions::new().first_pipe_instance(true).create(name) {
            Ok(server) => return Ok(server),
            Err(err) if err.kind() == std::io::ErrorKind::PermissionDenied => {
                tokio::time::sleep(std::time::Duration::from_millis(250)).await;
            }
            Err(err) => return Err(err),
        }
    }
    Err(std::io::Error::new(
        std::io::ErrorKind::AddrInUse,
        "another linkforge daemon is already running",
    ))
}

/// Run the daemon-side IPC server forever.
#[cfg(windows)]
pub async fn serve(daemon: Arc<Daemon>) -> std::io::Result<()> {
    use std::time::Duration;
    use tokio::net::windows::named_pipe::ServerOptions;

    let mut server = claim_pipe(WINDOWS_PIPE).await?;
    loop {
        let connected = server.connect().await;
        // Open the next instance before this one is served, so the name always
        // exists and the window never sees a missing daemon.
        let next = loop {
            match ServerOptions::new().create(WINDOWS_PIPE) {
                Ok(next) => break next,
                Err(err) => {
                    tracing::warn!(%err, "cannot create IPC pipe; retrying");
                    tokio::time::sleep(Duration::from_millis(250)).await;
                }
            }
        };
        let current = std::mem::replace(&mut server, next);
        if let Err(err) = connected {
            tracing::debug!(%err, "IPC client did not connect");
            continue;
        }
        let daemon = Arc::clone(&daemon);
        tokio::spawn(async move {
            handle(daemon, current).await;
        });
    }
}

/// Run the daemon-side IPC server forever.
#[cfg(unix)]
pub async fn serve(daemon: Arc<Daemon>) -> std::io::Result<()> {
    use std::os::unix::fs::PermissionsExt;

    let path = socket_path();
    if path.exists() {
        if tokio::net::UnixStream::connect(&path).await.is_ok() {
            return Err(std::io::Error::new(
                std::io::ErrorKind::AddrInUse,
                "another linkforge daemon is already running",
            ));
        }
        std::fs::remove_file(&path)?;
    }
    let listener = tokio::net::UnixListener::bind(&path)?;
    std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o600))?;

    loop {
        let (stream, _) = listener.accept().await?;
        let daemon = Arc::clone(&daemon);
        tokio::spawn(async move {
            handle(daemon, stream).await;
        });
    }
}

#[cfg(unix)]
fn socket_path() -> std::path::PathBuf {
    let dir = std::env::var_os("XDG_RUNTIME_DIR")
        .map(std::path::PathBuf::from)
        .unwrap_or_else(std::env::temp_dir);
    let user = std::env::var("USER").unwrap_or_else(|_| "user".to_owned());
    dir.join(format!("linkforge-daemon-{user}.sock"))
}

/// One complete request line. `None` when the client sent nothing, a line
/// longer than [`MAX_LINE`], or a line without its end.
async fn read_request<R: AsyncRead + Unpin>(reader: R) -> Option<Vec<u8>> {
    // Read at most one byte past the limit, so a long line cannot grow memory.
    let mut reader = BufReader::new(reader).take(MAX_LINE as u64 + 1);
    let mut line = Vec::new();
    reader.read_until(b'\n', &mut line).await.ok()?;
    (line.len() <= MAX_LINE && line.last() == Some(&b'\n')).then_some(line)
}

async fn handle<S>(daemon: Arc<Daemon>, stream: S)
where
    S: AsyncRead + AsyncWrite + Unpin + Send + 'static,
{
    let (read_half, mut write_half) = tokio::io::split(stream);
    let Some(line) = read_request(read_half).await else {
        return;
    };
    let response = match serde_json::from_slice::<Request>(&line) {
        Ok(request) => dispatch(daemon, request).await,
        Err(err) => Response::Error {
            message: format!("invalid request: {err}"),
        },
    };
    let Ok(mut payload) = serde_json::to_vec(&response) else {
        return;
    };
    payload.push(b'\n');
    let _ = write_half.write_all(&payload).await;
    let _ = write_half.flush().await;
}

fn thumbnail(mime: String, data: &[u8]) -> Response {
    Response::Thumbnail {
        mime,
        data: crate::phone::base64(data),
    }
}

fn reply(result: Result<Snapshot, String>) -> Response {
    match result {
        Ok(snapshot) => Response::Snapshot { snapshot },
        Err(message) => Response::Error { message },
    }
}

async fn dispatch(daemon: Arc<Daemon>, request: Request) -> Response {
    match request {
        Request::Snapshot => Response::Snapshot {
            snapshot: daemon.snapshot().await,
        },
        Request::StartPairing => match daemon.start_pairing().await {
            Ok(snapshot) => Response::Snapshot { snapshot },
            Err(message) => Response::Error { message },
        },
        Request::CancelPairing => {
            daemon.cancel_pairing().await;
            Response::Snapshot {
                snapshot: daemon.snapshot().await,
            }
        }
        Request::Disconnect => {
            daemon.disconnect("desktop requested").await;
            Response::Snapshot {
                snapshot: daemon.snapshot().await,
            }
        }
        Request::Quit => {
            daemon.quit.notify_one();
            Response::Snapshot {
                snapshot: daemon.snapshot().await,
            }
        }
        Request::Ping => match daemon.probe().await {
            Ok(rtt_ms) => Response::Pong { rtt_ms },
            Err(message) => Response::Error { message },
        },
        Request::StartMirror => match daemon.start_mirror().await {
            Ok(snapshot) => Response::Snapshot { snapshot },
            Err(message) => Response::Error { message },
        },
        Request::StartAppWindow { package, label } => {
            match daemon.start_app_window(package, label).await {
                Ok(snapshot) => Response::Snapshot { snapshot },
                Err(message) => Response::Error { message },
            }
        }
        Request::StopMirror => {
            daemon.stop_mirror().await;
            Response::Snapshot {
                snapshot: daemon.snapshot().await,
            }
        }
        Request::CloseAppWindow { package } => {
            daemon.close_app_window(&package).await;
            Response::Snapshot {
                snapshot: daemon.snapshot().await,
            }
        }
        Request::DismissNotification { key } => match daemon.dismiss_notification(key).await {
            Ok(snapshot) => Response::Snapshot { snapshot },
            Err(message) => Response::Error { message },
        },
        Request::ReplyNotification {
            key,
            action_index,
            text,
        } => match daemon.reply_notification(key, action_index, text).await {
            Ok(snapshot) => Response::Snapshot { snapshot },
            Err(message) => Response::Error { message },
        },
        Request::FetchConversations => match daemon.request_conversations().await {
            Ok(snapshot) => Response::Snapshot { snapshot },
            Err(message) => Response::Error { message },
        },
        Request::OpenThread { thread_id } => match daemon.open_thread(thread_id).await {
            Ok(snapshot) => Response::Snapshot { snapshot },
            Err(message) => Response::Error { message },
        },
        Request::CloseThread => {
            daemon.close_thread().await;
            Response::Snapshot {
                snapshot: daemon.snapshot().await,
            }
        }
        Request::SendSms {
            thread_id,
            recipients,
            body,
        } => match daemon.send_sms(thread_id, recipients, body).await {
            Ok(snapshot) => Response::Snapshot { snapshot },
            Err(message) => Response::Error { message },
        },
        Request::FetchPhotos { page_token } => match daemon.fetch_photos(page_token).await {
            Ok(snapshot) => Response::Snapshot { snapshot },
            Err(message) => Response::Error { message },
        },
        Request::FetchThumbnail { media_id, max_dim } => match daemon
            .fetch_thumbnail(
                media_id,
                if max_dim == 0 {
                    crate::THUMBNAIL_DIM
                } else {
                    max_dim
                },
            )
            .await
        {
            Ok((mime, data)) => thumbnail(mime, &data),
            Err(message) => Response::Error { message },
        },
        Request::FetchPhotoPreview { media_id } => {
            match daemon.fetch_photo_preview(media_id).await {
                Ok((mime, data)) => thumbnail(mime, &data),
                Err(message) => Response::Error { message },
            }
        }
        Request::FetchPhotoFull { media_id } => match daemon.fetch_photo_full(media_id).await {
            Ok((mime, data)) => thumbnail(mime, &data),
            Err(message) => Response::Error { message },
        },
        Request::SavePhoto {
            media_id,
            name,
            save_to,
        } => reply(daemon.enqueue_photo(media_id, name, save_to).await),
        Request::DeletePhoto { media_id } => reply(daemon.delete_photo(media_id).await),
        Request::ListFiles { path } => match daemon.list_files(path).await {
            Ok(snapshot) => Response::Snapshot { snapshot },
            Err(message) => Response::Error { message },
        },
        Request::DownloadFile { path, save_to } => {
            reply(daemon.enqueue_download(path, save_to).await)
        }
        Request::RenameFile { path, new_name } => match daemon.rename_file(path, new_name).await {
            Ok(snapshot) => Response::Snapshot { snapshot },
            Err(message) => Response::Error { message },
        },
        Request::DeleteFile { path } => match daemon.delete_file(path).await {
            Ok(snapshot) => Response::Snapshot { snapshot },
            Err(message) => Response::Error { message },
        },
        Request::UploadFile {
            local_path,
            target_dir,
        } => reply(daemon.enqueue_upload(local_path, target_dir).await),
        Request::CancelTransfer { id } => reply(daemon.cancel_transfer(id).await),
        Request::RetryTransfer { id } => reply(daemon.retry_transfer(id).await),
        Request::ClearTransfers => reply(daemon.clear_transfers().await),
        Request::SendNewSms { number, body } => reply(daemon.send_new_sms(&number, body).await),
        Request::ClearNotifications => reply(daemon.clear_notifications().await),
        Request::MuteApp {
            package,
            name,
            muted,
        } => reply(daemon.mute_app(package, name, muted).await),
        Request::QuickControl { action, volume } => {
            reply(daemon.quick_control(&action, volume).await)
        }
        Request::MediaControl {
            action,
            position_ms,
        } => reply(daemon.media_control(&action, position_ms).await),
        Request::ListApps => match daemon.list_apps().await {
            Ok(apps) => Response::Apps { apps },
            Err(message) => Response::Error { message },
        },
        Request::Wallpapers => match daemon.wallpapers().await {
            Ok(wallpapers) => Response::Wallpapers { wallpapers },
            Err(message) => Response::Error { message },
        },
        Request::LaunchApp { package } => reply(daemon.launch_app(package).await),
        Request::CallLog => match daemon.call_log().await {
            Ok(calls) => Response::Calls { calls },
            Err(message) => Response::Error { message },
        },
        Request::Dial { number } => reply(daemon.dial(&number).await),
        Request::CallAction { action } => reply(daemon.call_action(&action).await),
        Request::SearchContacts { query } => match daemon.search_contacts(query).await {
            Ok(contacts) => Response::Contacts { contacts },
            Err(message) => Response::Error { message },
        },
        Request::PhoneKey { key } => reply(daemon.phone_key(&key).await),
        Request::SetClipboard { enabled } => reply(daemon.set_clipboard(enabled).await),
        Request::SetLanguage { language } => reply(daemon.set_language(language).await),
        Request::ForgetPhones => reply(daemon.forget_phones().await),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pong_reply_uses_the_name_the_window_reads() {
        let json = serde_json::to_string(&Response::Pong { rtt_ms: 8 }).unwrap();
        assert_eq!(json, r#"{"type":"pong","rtt_ms":8}"#);
    }

    #[test]
    fn image_reply_carries_base64_in_the_field_the_window_reads() {
        let json = serde_json::to_string(&thumbnail("image/png".to_owned(), b"foobar")).unwrap();
        assert_eq!(json, r#"{"type":"thumbnail","mime":"image/png","data":"Zm9vYmFy"}"#);
    }

    #[tokio::test]
    async fn a_request_line_at_the_limit_is_accepted() {
        let mut line = vec![b' '; MAX_LINE - 1];
        line.push(b'\n');
        assert_eq!(read_request(line.as_slice()).await.unwrap().len(), MAX_LINE);
    }

    #[tokio::test]
    async fn a_request_line_over_the_limit_is_refused() {
        let mut line = vec![b' '; MAX_LINE];
        line.push(b'\n');
        assert!(read_request(line.as_slice()).await.is_none());
        // An endless line stops at the limit instead of filling memory.
        assert!(read_request(tokio::io::repeat(b'a')).await.is_none());
    }

    #[tokio::test]
    async fn a_request_without_its_end_is_refused() {
        assert!(read_request(&b"{\"cmd\":\"quit\"}"[..]).await.is_none());
        assert!(read_request(&b""[..]).await.is_none());
        assert!(read_request(&b"{\"cmd\":\"quit\"}\n"[..]).await.is_some());
    }

    #[cfg(windows)]
    #[tokio::test]
    async fn a_second_daemon_cannot_claim_the_pipe() {
        let name = format!(r"\\.\pipe\linkforge-test-{}", std::process::id());
        let first = claim_pipe(&name).await.unwrap();
        let second = claim_pipe(&name).await.unwrap_err();
        assert_eq!(second.kind(), std::io::ErrorKind::AddrInUse);
        drop(first);
        assert!(claim_pipe(&name).await.is_ok());
    }
}
