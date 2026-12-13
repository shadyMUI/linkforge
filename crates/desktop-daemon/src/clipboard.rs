//! Desktop clipboard bridge for Base Mode (ARCHITECTURE §10.1).
//!
//! While a phone session is live this module watches the desktop clipboard and
//! pushes new text to the phone as `ClipboardPush`. The phone cannot read its
//! clipboard in the background on Android 10 and later, so the reverse path is
//! an assisted pull: the user taps "Send clipboard" in the app and the phone
//! sends `ClipboardContent`, which this module writes to the desktop
//! clipboard.

use core_net::Session;
use core_proto::{envelope, ClipboardKind, ClipboardPush, Envelope};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::thread::JoinHandle;
use std::time::Duration;

/// How often the desktop clipboard is checked. Reading it is cheap, but a
/// tighter interval would wake the daemon for no visible gain.
const POLL_INTERVAL: Duration = Duration::from_millis(600);

/// Protocol limit for clipboard text (ARCHITECTURE §11.2).
const MAX_CLIPBOARD_BYTES: usize = 1024 * 1024;

/// Watches the desktop clipboard until dropped.
pub struct ClipboardWatcher {
    stop: Arc<AtomicBool>,
    thread: Option<JoinHandle<()>>,
}

impl ClipboardWatcher {
    /// Start watching. Returns `None` when the clipboard cannot be opened;
    /// mirroring and input continue without clipboard sync.
    pub fn start(session: Arc<Session>, runtime: tokio::runtime::Handle) -> Option<Self> {
        let stop = Arc::new(AtomicBool::new(false));
        let stop_thread = Arc::clone(&stop);
        let thread = std::thread::Builder::new()
            .name("linkforge-clipboard".to_owned())
            .spawn(move || watch(session, runtime, stop_thread))
            .map_err(|error| {
                tracing::warn!(%error, "cannot start the clipboard watcher");
            })
            .ok()?;
        Some(Self {
            stop,
            thread: Some(thread),
        })
    }
}

impl Drop for ClipboardWatcher {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

fn watch(session: Arc<Session>, runtime: tokio::runtime::Handle, stop: Arc<AtomicBool>) {
    let mut clipboard = match arboard::Clipboard::new() {
        Ok(clipboard) => clipboard,
        Err(error) => {
            tracing::warn!(%error, "desktop clipboard unavailable");
            return;
        }
    };
    // Do not overwrite the phone clipboard with whatever was copied before
    // the session started; only new copies travel.
    let mut last: Option<String> = clipboard.get_text().ok().filter(|text| !text.is_empty());
    while !stop.load(Ordering::Relaxed) {
        std::thread::sleep(POLL_INTERVAL);
        if stop.load(Ordering::Relaxed) {
            break;
        }
        let text = match clipboard.get_text() {
            Ok(text) => text,
            Err(error) => {
                tracing::trace!(%error, "clipboard read failed");
                continue;
            }
        };
        if text.is_empty() || text.len() > MAX_CLIPBOARD_BYTES {
            continue;
        }
        if last.as_deref() == Some(text.as_str()) {
            continue;
        }
        last = Some(text.clone());
        let envelope = Envelope {
            msg_id: 0,
            reply_to: 0,
            status: None,
            body: Some(envelope::Body::ClipboardPush(ClipboardPush {
                kind: ClipboardKind::Text as i32,
                text,
                mime: "text/plain".to_owned(),
                sensitive: false,
                captured_at_unix_ms: unix_now_ms(),
                ..Default::default()
            })),
        };
        if runtime.block_on(session.control.send(envelope)).is_err() {
            break;
        }
        tracing::debug!("desktop clipboard sent to the phone");
    }
}

/// Write text to the desktop clipboard.
pub fn set_text(text: &str) -> Result<(), String> {
    let mut clipboard = arboard::Clipboard::new().map_err(|error| error.to_string())?;
    clipboard
        .set_text(text.to_owned())
        .map_err(|error| error.to_string())
}

fn unix_now_ms() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |elapsed| elapsed.as_millis() as u64)
}
