//! IPC client for the desktop daemon.
//!
//! One JSON line out, one JSON line back, one connection per call. The daemon
//! enforces user-only access (named pipe DACL on Windows, `0600` on Linux), so
//! this module carries no authentication token of its own.

use serde_json::{json, Value};

/// Image bytes travel as JSON numbers, up to four characters per byte, and the
/// phone may send 16 MiB in one control message.
const MAX_LINE: usize = 64 * 1024 * 1024;

/// Named pipe of the daemon.
#[cfg(windows)]
pub const PIPE: &str = r"\\.\pipe\linkforge-daemon-v1";

/// Read the daemon state.
#[tauri::command]
pub async fn get_snapshot() -> Result<Value, String> {
    match request(json!({ "cmd": "snapshot" })).await {
        Ok(reply) => snapshot(reply),
        Err(error) => {
            crate::daemon::revive();
            Err(error)
        }
    }
}

/// Open a pairing window.
#[tauri::command]
pub async fn start_pairing() -> Result<Value, String> {
    snapshot(request(json!({ "cmd": "start_pairing" })).await?)
}

/// Close the pairing window.
#[tauri::command]
pub async fn cancel_pairing() -> Result<Value, String> {
    snapshot(request(json!({ "cmd": "cancel_pairing" })).await?)
}

/// Close the phone session.
#[tauri::command]
pub async fn disconnect() -> Result<Value, String> {
    snapshot(request(json!({ "cmd": "disconnect" })).await?)
}

/// Dismiss one notification on the phone.
#[tauri::command]
pub async fn dismiss_notification(key: String) -> Result<Value, String> {
    snapshot(request(json!({ "cmd": "dismiss_notification", "key": key })).await?)
}

/// Reply to one notification on the phone.
#[tauri::command]
pub async fn reply_notification(
    key: String,
    action_index: u32,
    text: String,
) -> Result<Value, String> {
    snapshot(
        request(json!({
            "cmd": "reply_notification",
            "key": key,
            "action_index": action_index,
            "text": text,
        }))
        .await?,
    )
}

/// Open the phone screen window.
#[tauri::command]
pub async fn start_mirror() -> Result<Value, String> {
    snapshot(request(json!({ "cmd": "start_mirror" })).await?)
}

/// Open one app in its own Pro Mode window.
#[tauri::command]
pub async fn start_app_window(package: String, label: String) -> Result<Value, String> {
    snapshot(
        request(json!({ "cmd": "start_app_window", "package": package, "label": label }))
            .await?,
    )
}

/// Close the phone screen window.
#[tauri::command]
pub async fn stop_mirror() -> Result<Value, String> {
    snapshot(request(json!({ "cmd": "stop_mirror" })).await?)
}

/// Ask the phone for its conversation list.
#[tauri::command]
pub async fn request_conversations() -> Result<Value, String> {
    snapshot(request(json!({ "cmd": "fetch_conversations" })).await?)
}

/// Open one conversation.
#[tauri::command]
pub async fn open_thread(thread_id: i64) -> Result<Value, String> {
    snapshot(request(json!({ "cmd": "open_thread", "thread_id": thread_id })).await?)
}

/// Close the open conversation.
#[tauri::command]
pub async fn close_thread() -> Result<Value, String> {
    snapshot(request(json!({ "cmd": "close_thread" })).await?)
}

/// Send one SMS from the phone.
#[tauri::command]
pub async fn send_sms(
    thread_id: i64,
    recipients: Vec<String>,
    body: String,
) -> Result<Value, String> {
    snapshot(
        request(json!({
            "cmd": "send_sms",
            "thread_id": thread_id,
            "recipients": recipients,
            "body": body,
        }))
        .await?,
    )
}

/// Load one page of photos.
#[tauri::command]
pub async fn fetch_photos(page_token: String) -> Result<Value, String> {
    snapshot(request(json!({ "cmd": "fetch_photos", "page_token": page_token })).await?)
}

/// Load one thumbnail or preview; returns the encoded bytes.
#[tauri::command]
pub async fn fetch_thumbnail(media_id: i64, max_dim: u32) -> Result<Vec<u8>, String> {
    let response = request(json!({
        "cmd": "fetch_thumbnail",
        "media_id": media_id,
        "max_dim": max_dim,
    }))
    .await?;
    image_bytes(response)
}

/// Load the original bytes of one photo for the zoomable viewer.
#[tauri::command]
pub async fn fetch_photo_full(media_id: i64) -> Result<Vec<u8>, String> {
    let response = request(json!({ "cmd": "fetch_photo_full", "media_id": media_id })).await?;
    image_bytes(response)
}

fn image_bytes(response: Value) -> Result<Vec<u8>, String> {
    match response.get("type").and_then(Value::as_str) {
        Some("thumbnail") => {
            let bytes = response
                .get("data")
                .and_then(Value::as_array)
                .ok_or_else(|| "daemon returned no thumbnail bytes".to_owned())?;
            bytes
                .iter()
                .map(|value| {
                    value
                        .as_u64()
                        .and_then(|number| u8::try_from(number).ok())
                        .ok_or_else(|| "daemon returned a bad thumbnail byte".to_owned())
                })
                .collect()
        }
        Some("error") => Err(error_message(&response)),
        _ => Err("daemon returned an unexpected reply".to_owned()),
    }
}

/// Queue one phone photo for download; `save_to` is empty for Downloads.
#[tauri::command]
pub async fn save_photo(media_id: i64, name: String, save_to: String) -> Result<Value, String> {
    snapshot(
        request(json!({
            "cmd": "save_photo",
            "media_id": media_id,
            "name": name,
            "save_to": save_to,
        }))
        .await?,
    )
}

/// Remove one photo from the phone gallery.
#[tauri::command]
pub async fn delete_photo(media_id: i64) -> Result<Value, String> {
    snapshot(request(json!({ "cmd": "delete_photo", "media_id": media_id })).await?)
}

/// List one folder on the phone.
#[tauri::command]
pub async fn list_files(path: String) -> Result<Value, String> {
    snapshot(request(json!({ "cmd": "list_files", "path": path })).await?)
}

/// Queue one phone file for download; `save_to` is empty for Downloads.
#[tauri::command]
pub async fn download_file(path: String, save_to: String) -> Result<Value, String> {
    snapshot(
        request(json!({
            "cmd": "download_file",
            "path": path,
            "save_to": save_to,
        }))
        .await?,
    )
}

/// Rename one phone file or folder.
#[tauri::command]
pub async fn rename_file(path: String, new_name: String) -> Result<Value, String> {
    snapshot(request(json!({ "cmd": "rename_file", "path": path, "new_name": new_name })).await?)
}

/// Delete one phone file or folder.
#[tauri::command]
pub async fn delete_file(path: String) -> Result<Value, String> {
    snapshot(request(json!({ "cmd": "delete_file", "path": path })).await?)
}

/// Queue one desktop file for the open phone folder.
#[tauri::command]
pub async fn upload_file(local_path: String, target_dir: String) -> Result<Value, String> {
    snapshot(
        request(json!({
            "cmd": "upload_file",
            "local_path": local_path,
            "target_dir": target_dir,
        }))
        .await?,
    )
}

/// Stop one waiting or running transfer.
#[tauri::command]
pub async fn cancel_transfer(id: String) -> Result<Value, String> {
    snapshot(request(json!({ "cmd": "cancel_transfer", "id": id })).await?)
}

/// Try a failed or cancelled transfer again.
#[tauri::command]
pub async fn retry_transfer(id: String) -> Result<Value, String> {
    snapshot(request(json!({ "cmd": "retry_transfer", "id": id })).await?)
}

/// Remove the finished transfers from the list.
#[tauri::command]
pub async fn clear_transfers() -> Result<Value, String> {
    snapshot(request(json!({ "cmd": "clear_transfers" })).await?)
}

/// Open the system save dialog and return the chosen path.
#[tauri::command]
pub async fn save_file(name: String) -> Result<Option<String>, String> {
    tauri::async_runtime::spawn_blocking(move || {
        rfd::FileDialog::new()
            .set_file_name(&name)
            .save_file()
            .map(|path| path.display().to_string())
    })
    .await
    .map_err(|err| err.to_string())
}

/// Open the system file picker and return the chosen path.
#[tauri::command]
pub async fn pick_file() -> Result<Option<String>, String> {
    tauri::async_runtime::spawn_blocking(|| {
        rfd::FileDialog::new()
            .pick_file()
            .map(|path| path.display().to_string())
    })
    .await
    .map_err(|err| err.to_string())
}

/// Open the system folder picker and return the chosen folder.
#[tauri::command]
pub async fn pick_folder() -> Result<Option<String>, String> {
    tauri::async_runtime::spawn_blocking(|| {
        rfd::FileDialog::new()
            .pick_folder()
            .map(|path| path.display().to_string())
    })
    .await
    .map_err(|err| err.to_string())
}

/// Open one folder in the system file manager; a file opens its folder.
#[tauri::command]
pub async fn show_in_folder(path: String) -> Result<(), String> {
    tauri::async_runtime::spawn_blocking(move || open_folder(&path))
        .await
        .map_err(|err| err.to_string())?
}

/// Public guide that explains how to turn on Pro Mode.
const PRO_GUIDE_URL: &str = "https://shadymui.github.io/linkforge/pro-mode.html";

/// Open the Pro Mode guide in the default browser.
#[tauri::command]
pub async fn open_pro_guide() -> Result<(), String> {
    tauri::async_runtime::spawn_blocking(|| open_url(PRO_GUIDE_URL))
        .await
        .map_err(|err| err.to_string())?
}

fn open_url(url: &str) -> Result<(), String> {
    #[cfg(target_os = "windows")]
    let spawned = {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        std::process::Command::new("cmd")
            .args(["/C", "start", "", url])
            .creation_flags(CREATE_NO_WINDOW)
            .spawn()
    };
    #[cfg(target_os = "macos")]
    let spawned = std::process::Command::new("open").arg(url).spawn();
    #[cfg(all(unix, not(target_os = "macos")))]
    let spawned = std::process::Command::new("xdg-open").arg(url).spawn();
    #[cfg(not(any(windows, unix)))]
    let spawned: std::io::Result<std::process::Child> = Err(std::io::Error::new(
        std::io::ErrorKind::Unsupported,
        "opening links is not supported on this system",
    ));
    spawned
        .map(|_| ())
        .map_err(|err| format!("Cannot open the guide: {err}"))
}

fn open_folder(path: &str) -> Result<(), String> {
    let target = std::path::Path::new(path);
    let folder = if target.is_dir() {
        target.to_path_buf()
    } else {
        target
            .parent()
            .map(std::path::Path::to_path_buf)
            .unwrap_or_else(|| target.to_path_buf())
    };
    if folder.as_os_str().is_empty() {
        return Err("Cannot open the folder.".to_owned());
    }
    std::fs::create_dir_all(&folder).map_err(|err| format!("Cannot open the folder: {err}"))?;
    #[cfg(target_os = "windows")]
    let spawned = std::process::Command::new("explorer").arg(&folder).spawn();
    #[cfg(target_os = "macos")]
    let spawned = std::process::Command::new("open").arg(&folder).spawn();
    #[cfg(all(unix, not(target_os = "macos")))]
    let spawned = std::process::Command::new("xdg-open").arg(&folder).spawn();
    #[cfg(not(any(windows, unix)))]
    let spawned: std::io::Result<std::process::Child> = Err(std::io::Error::new(
        std::io::ErrorKind::Unsupported,
        "opening folders is not supported on this system",
    ));
    spawned
        .map(|_| ())
        .map_err(|err| format!("Cannot open the folder: {err}"))
}

/// Measure one round trip through the daemon.
#[tauri::command]
pub async fn ping() -> Result<u64, String> {
    round_trip(&request(json!({ "cmd": "ping" })).await?)
}

/// Send one SMS to a number without a conversation.
#[tauri::command]
pub async fn send_new_sms(number: String, body: String) -> Result<Value, String> {
    snapshot(request(json!({ "cmd": "send_new_sms", "number": number, "body": body })).await?)
}

/// Dismiss every notification the phone can remove.
#[tauri::command]
pub async fn clear_notifications() -> Result<Value, String> {
    snapshot(request(json!({ "cmd": "clear_notifications" })).await?)
}

/// Hide or show the notifications of one app.
#[tauri::command]
pub async fn mute_app(package: String, name: String, muted: bool) -> Result<Value, String> {
    snapshot(
        request(json!({ "cmd": "mute_app", "package": package, "name": name, "muted": muted }))
            .await?,
    )
}

/// Change one phone setting, or make the phone ring.
#[tauri::command]
pub async fn quick_control(action: String, volume: u32) -> Result<Value, String> {
    snapshot(request(json!({ "cmd": "quick_control", "action": action, "volume": volume })).await?)
}

/// Press one music button.
#[tauri::command]
pub async fn media_control(action: String, position_ms: u64) -> Result<Value, String> {
    snapshot(
        request(json!({ "cmd": "media_control", "action": action, "position_ms": position_ms }))
            .await?,
    )
}

/// Open one app on the phone.
#[tauri::command]
pub async fn launch_app(package: String) -> Result<Value, String> {
    snapshot(request(json!({ "cmd": "launch_app", "package": package })).await?)
}

/// Start a call on the phone.
#[tauri::command]
pub async fn dial(number: String) -> Result<Value, String> {
    snapshot(request(json!({ "cmd": "dial", "number": number })).await?)
}

/// Answer, refuse or end the current call.
#[tauri::command]
pub async fn call_action(action: String) -> Result<Value, String> {
    snapshot(request(json!({ "cmd": "call_action", "action": action })).await?)
}

/// Press Back, Home or Recents on the phone.
#[tauri::command]
pub async fn phone_key(key: String) -> Result<Value, String> {
    snapshot(request(json!({ "cmd": "phone_key", "key": key })).await?)
}

/// Turn clipboard sharing on or off.
#[tauri::command]
pub async fn set_clipboard(enabled: bool) -> Result<Value, String> {
    snapshot(request(json!({ "cmd": "set_clipboard", "enabled": enabled })).await?)
}

/// Use another language in the mirror window; empty follows the system.
#[tauri::command]
pub async fn set_language(language: String) -> Result<Value, String> {
    snapshot(request(json!({ "cmd": "set_language", "language": language })).await?)
}

/// Forget every paired phone.
#[tauri::command]
pub async fn forget_phones() -> Result<Value, String> {
    snapshot(request(json!({ "cmd": "forget_phones" })).await?)
}

/// Apps on the phone.
#[tauri::command]
pub async fn list_apps() -> Result<Value, String> {
    list(request(json!({ "cmd": "list_apps" })).await?, "apps")
}

/// Home and lock screen pictures.
#[tauri::command]
pub async fn wallpapers() -> Result<Value, String> {
    list(request(json!({ "cmd": "wallpapers" })).await?, "wallpapers")
}

/// Newest calls first.
#[tauri::command]
pub async fn call_log() -> Result<Value, String> {
    list(request(json!({ "cmd": "call_log" })).await?, "calls")
}

/// Contacts that match a search.
#[tauri::command]
pub async fn search_contacts(query: String) -> Result<Value, String> {
    list(
        request(json!({ "cmd": "search_contacts", "query": query })).await?,
        "contacts",
    )
}

/// Content of a reply; `kind` is both the reply type and the field name.
fn list(response: Value, kind: &str) -> Result<Value, String> {
    match response.get("type").and_then(Value::as_str) {
        Some(found) if found == kind => response
            .get(kind)
            .cloned()
            .ok_or_else(|| "daemon returned an empty list".to_owned()),
        Some("error") => Err(error_message(&response)),
        _ => Err("daemon returned an unexpected reply".to_owned()),
    }
}

fn round_trip(response: &Value) -> Result<u64, String> {
    match response.get("type").and_then(Value::as_str) {
        Some("pong") => response
            .get("rtt_ms")
            .and_then(Value::as_u64)
            .ok_or_else(|| "daemon returned no latency".to_owned()),
        Some("error") => Err(error_message(response)),
        _ => Err("daemon returned an unexpected reply".to_owned()),
    }
}

fn snapshot(response: Value) -> Result<Value, String> {
    match response.get("type").and_then(Value::as_str) {
        Some("snapshot") => response
            .get("snapshot")
            .cloned()
            .ok_or_else(|| "daemon returned an empty snapshot".to_owned()),
        Some("error") => Err(error_message(&response)),
        _ => Err("daemon returned an unexpected reply".to_owned()),
    }
}

fn error_message(response: &Value) -> String {
    response
        .get("message")
        .and_then(Value::as_str)
        .unwrap_or("daemon command failed")
        .to_owned()
}

pub(crate) async fn request(payload: Value) -> Result<Value, String> {
    let mut bytes = serde_json::to_vec(&payload).map_err(|err| err.to_string())?;
    bytes.push(b'\n');
    roundtrip(bytes).await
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

#[cfg(windows)]
async fn roundtrip(bytes: Vec<u8>) -> Result<Value, String> {
    use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};

    let stream = open_pipe(PIPE)
        .await
        .map_err(|err| format!("daemon is not running: {err}"))?;
    let (read_half, mut write_half) = tokio::io::split(stream);
    write_half
        .write_all(&bytes)
        .await
        .map_err(|err| err.to_string())?;
    write_half.flush().await.map_err(|err| err.to_string())?;
    let mut reader = BufReader::new(read_half);
    let mut line = String::new();
    if reader
        .read_line(&mut line)
        .await
        .map_err(|err| err.to_string())?
        == 0
    {
        return Err("daemon closed the connection".to_owned());
    }
    if line.len() > MAX_LINE {
        return Err("daemon reply is too large".to_owned());
    }
    serde_json::from_str(line.trim_end()).map_err(|err| err.to_string())
}

#[cfg(unix)]
async fn roundtrip(bytes: Vec<u8>) -> Result<Value, String> {
    use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};

    let stream = tokio::net::UnixStream::connect(socket_path())
        .await
        .map_err(|err| format!("daemon is not running: {err}"))?;
    let (read_half, mut write_half) = tokio::io::split(stream);
    write_half
        .write_all(&bytes)
        .await
        .map_err(|err| err.to_string())?;
    write_half.flush().await.map_err(|err| err.to_string())?;
    let mut reader = BufReader::new(read_half);
    let mut line = String::new();
    if reader
        .read_line(&mut line)
        .await
        .map_err(|err| err.to_string())?
        == 0
    {
        return Err("daemon closed the connection".to_owned());
    }
    if line.len() > MAX_LINE {
        return Err("daemon reply is too large".to_owned());
    }
    serde_json::from_str(line.trim_end()).map_err(|err| err.to_string())
}

#[cfg(unix)]
pub(crate) fn socket_path() -> std::path::PathBuf {
    let dir = std::env::var_os("XDG_RUNTIME_DIR")
        .map(std::path::PathBuf::from)
        .unwrap_or_else(std::env::temp_dir);
    let user = std::env::var("USER").unwrap_or_else(|_| "user".to_owned());
    dir.join(format!("linkforge-daemon-{user}.sock"))
}

#[cfg(not(any(windows, unix)))]
async fn roundtrip(bytes: Vec<u8>) -> Result<Value, String> {
    let _ = bytes;
    Err("unsupported platform".to_owned())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn snapshot_reply_is_unwrapped() {
        let response = json!({
            "type": "snapshot",
            "snapshot": { "pins": 0, "pairing": null, "session": null }
        });
        let value = snapshot(response).unwrap();
        assert_eq!(value["pins"], 0);
    }

    #[test]
    fn pong_reply_is_unwrapped() {
        // Same bytes the daemon test `pong_reply_uses_the_name_the_window_reads`
        // expects from the other side of the pipe.
        let response: Value = serde_json::from_str(r#"{"type":"pong","rtt_ms":8}"#).unwrap();
        assert_eq!(round_trip(&response).unwrap(), 8);
    }

    #[cfg(windows)]
    #[tokio::test]
    async fn a_busy_pipe_is_tried_again() {
        use tokio::net::windows::named_pipe::ServerOptions;

        let name = format!(r"\\.\pipe\linkforge-busy-test-{}", std::process::id());
        let _first_server = ServerOptions::new().create(&name).unwrap();
        let _first_client = open_pipe(&name).await.unwrap();

        let waiting = tokio::spawn({
            let name = name.clone();
            async move { open_pipe(&name).await.map(|_| ()) }
        });
        tokio::time::sleep(std::time::Duration::from_millis(50)).await;
        assert!(!waiting.is_finished());
        let _second_server = ServerOptions::new().create(&name).unwrap();
        assert!(waiting.await.unwrap().is_ok());
    }

    #[test]
    fn error_reply_keeps_the_message() {
        let response = json!({ "type": "error", "message": "no phone" });
        assert_eq!(snapshot(response).unwrap_err(), "no phone");
    }
}
