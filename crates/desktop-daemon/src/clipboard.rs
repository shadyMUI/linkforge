//! Desktop clipboard bridge for Base Mode (ARCHITECTURE §10.1).
//!
//! While a phone session is live this module watches the desktop clipboard and
//! pushes new text or images to the phone as `ClipboardPush` (images travel as
//! PNG on a blob stream). The phone cannot read its clipboard in the
//! background on Android 10 and later, so the reverse path is an assisted
//! pull: the user taps "Send clipboard" in the app and the phone sends
//! `ClipboardContent` (text, or an image whose bytes follow on a blob stream),
//! which this module writes to the desktop clipboard.

use core_crypto::IntegrityHasher;
use core_net::file_channel::{blob_id_from_root, FileSender};
use core_net::Session;
use core_proto::{envelope, ClipboardKind, ClipboardPush, Envelope, MAX_CLIPBOARD_IMAGE_BYTES};
use image::ImageEncoder;
use std::borrow::Cow;
use std::collections::hash_map::DefaultHasher;
use std::hash::{Hash, Hasher};
use std::io::Cursor;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;
use std::time::Duration;

/// How often the desktop clipboard is checked. Reading it is cheap, but a
/// tighter interval would wake the daemon for no visible gain.
const POLL_INTERVAL: Duration = Duration::from_millis(600);

/// Protocol limit for clipboard text (ARCHITECTURE §11.2).
const MAX_CLIPBOARD_BYTES: usize = 1024 * 1024;

/// Largest image decoded and sent, in pixels. It keeps a decompression bomb
/// from filling memory; 25 MP covers current phone and desktop screenshots.
const MAX_CLIPBOARD_IMAGE_PIXELS: u64 = 25_000_000;

/// Largest image file copied from the file manager that is read.
const MAX_CLIPBOARD_FILE_BYTES: u64 = 64 * 1024 * 1024;

/// Clipboard images keep PNG when it fits the 8 MiB limit, otherwise JPEG.
const IMAGE_MIME_PNG: &str = "image/png";
const IMAGE_MIME_JPEG: &str = "image/jpeg";

/// Watches the desktop clipboard until dropped.
pub struct ClipboardWatcher {
    stop: Arc<AtomicBool>,
    thread: Option<JoinHandle<()>>,
    /// Fingerprint of the last value seen or written, shared with the watcher
    /// thread so phone-to-desktop content is not sent straight back.
    seen: Arc<Mutex<Option<u64>>>,
    /// Windows lets one thread hold the clipboard at a time. Reads on the
    /// watcher thread and writes from the session loop take turns here.
    access: Arc<Mutex<()>>,
}

impl ClipboardWatcher {
    /// Start watching. Returns `None` when the clipboard cannot be opened;
    /// mirroring and input continue without clipboard sync.
    ///
    /// Nothing is read or sent while `enabled` is false.
    pub fn start(
        session: Arc<Session>,
        runtime: tokio::runtime::Handle,
        enabled: Arc<AtomicBool>,
    ) -> Option<Self> {
        let stop = Arc::new(AtomicBool::new(false));
        let seen = Arc::new(Mutex::new(None));
        let access = Arc::new(Mutex::new(()));
        let stop_thread = Arc::clone(&stop);
        let seen_thread = Arc::clone(&seen);
        let access_thread = Arc::clone(&access);
        let thread = std::thread::Builder::new()
            .name("linkforge-clipboard".to_owned())
            .spawn(move || {
                watch(session, runtime, stop_thread, enabled, seen_thread, access_thread);
            })
            .map_err(|error| {
                tracing::warn!(%error, "cannot start the clipboard watcher");
            })
            .ok()?;
        Some(Self {
            stop,
            thread: Some(thread),
            seen,
            access,
        })
    }

    /// Write text received from the phone on the desktop clipboard and
    /// remember it so the watcher does not push it back.
    pub fn set_text(&self, text: &str) -> Result<(), String> {
        let _guard = lock(&self.access);
        retry(|| write_text(text))?;
        self.remember(text_fingerprint(text));
        Ok(())
    }

    /// Write an image received from the phone on the desktop clipboard and
    /// remember it so the watcher does not push it back.
    pub fn set_image(&self, bytes: &[u8]) -> Result<(), String> {
        let (width, height, rgba) = decode_image(bytes)?;
        let _guard = lock(&self.access);
        retry(|| write_image(width, height, &rgba))?;
        self.remember(image_fingerprint(width, height, &rgba));
        Ok(())
    }

    fn remember(&self, fingerprint: u64) {
        if let Ok(mut seen) = self.seen.lock() {
            *seen = Some(fingerprint);
        }
    }
}

fn lock<T>(mutex: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
}

/// Another process may hold the clipboard briefly. Try a few times before
/// reporting the failure.
fn retry<T>(mut action: impl FnMut() -> Result<T, String>) -> Result<T, String> {
    let mut last = String::new();
    for attempt in 0..6 {
        match action() {
            Ok(value) => return Ok(value),
            Err(error) => {
                last = error;
                if attempt < 5 {
                    std::thread::sleep(Duration::from_millis(30 * (attempt + 1)));
                }
            }
        }
    }
    Err(last)
}

impl Drop for ClipboardWatcher {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

/// True when the app that filled the clipboard asked programs like this one to
/// leave it alone. Password managers set these formats.
#[cfg(windows)]
fn is_secret() -> bool {
    use windows::core::w;
    use windows::Win32::System::DataExchange::{
        IsClipboardFormatAvailable, RegisterClipboardFormatW,
    };

    [
        w!("ExcludeClipboardContentFromMonitorProcessing"),
        w!("Clipboard Viewer Ignore"),
    ]
    .into_iter()
    .any(|name| {
        // SAFETY: `name` is a static, null-terminated UTF-16 string. Both calls
        // only read it; neither opens nor changes the clipboard.
        unsafe {
            let format = RegisterClipboardFormatW(name);
            format != 0 && IsClipboardFormatAvailable(format).is_ok()
        }
    })
}

#[cfg(not(windows))]
fn is_secret() -> bool {
    false
}

/// Clipboard change counter on Windows, so an unchanged image is not copied
/// out of the clipboard every 600 ms. Elsewhere the clipboard is read each
/// poll.
#[cfg(windows)]
fn clipboard_sequence() -> Option<u32> {
    // SAFETY: the call takes no pointers and only reads a global counter.
    Some(unsafe { windows::Win32::System::DataExchange::GetClipboardSequenceNumber() })
}

#[cfg(not(windows))]
fn clipboard_sequence() -> Option<u32> {
    None
}

enum ClipboardValue {
    Text(String),
    Image {
        width: usize,
        height: usize,
        bytes: Vec<u8>,
    },
    /// A photo copied as a file in Explorer or the file manager.
    ImageFile {
        path: PathBuf,
    },
}

impl ClipboardValue {
    fn fingerprint(&self) -> u64 {
        match self {
            Self::Text(text) => text_fingerprint(text),
            Self::Image {
                width,
                height,
                bytes,
            } => image_fingerprint(*width, *height, bytes),
            Self::ImageFile { path } => image_file_fingerprint(path),
        }
    }
}

fn image_file_fingerprint(path: &Path) -> u64 {
    let mut hasher = DefaultHasher::new();
    2u8.hash(&mut hasher);
    path.hash(&mut hasher);
    if let Ok(meta) = std::fs::metadata(path) {
        meta.len().hash(&mut hasher);
        if let Ok(modified) = meta.modified() {
            if let Ok(since) = modified.duration_since(std::time::UNIX_EPOCH) {
                since.as_nanos().hash(&mut hasher);
            }
        }
    }
    hasher.finish()
}

fn text_fingerprint(text: &str) -> u64 {
    let mut hasher = DefaultHasher::new();
    0u8.hash(&mut hasher);
    text.hash(&mut hasher);
    hasher.finish()
}

fn image_fingerprint(width: usize, height: usize, bytes: &[u8]) -> u64 {
    let mut hasher = DefaultHasher::new();
    1u8.hash(&mut hasher);
    width.hash(&mut hasher);
    height.hash(&mut hasher);
    bytes.hash(&mut hasher);
    hasher.finish()
}

fn remember(seen: &Mutex<Option<u64>>, fingerprint: u64) {
    if let Ok(mut slot) = seen.lock() {
        *slot = Some(fingerprint);
    }
}

/// Read the clipboard, preferring an image when one is present.
fn read_clipboard(clipboard: &mut arboard::Clipboard) -> Option<ClipboardValue> {
    if let Ok(image) = clipboard.get_image() {
        let width = image.width;
        let height = image.height;
        let bytes = image.bytes.into_owned();
        if width == 0 || height == 0 {
            return None;
        }
        if (width as u64).saturating_mul(height as u64) > MAX_CLIPBOARD_IMAGE_PIXELS {
            return None;
        }
        let expected = width.checked_mul(height)?.checked_mul(4)?;
        if bytes.len() != expected {
            return None;
        }
        return Some(ClipboardValue::Image {
            width,
            height,
            bytes,
        });
    }
    if let Ok(files) = clipboard.get().file_list() {
        if let Some(path) = files.into_iter().find(|path| is_image_file(path)) {
            return Some(ClipboardValue::ImageFile { path });
        }
    }
    let text = clipboard.get_text().ok()?;
    if text.is_empty() || text.len() > MAX_CLIPBOARD_BYTES {
        return None;
    }
    Some(ClipboardValue::Text(text))
}

/// True when the copied file is an image this module can decode.
fn is_image_file(path: &Path) -> bool {
    let supported = path
        .extension()
        .and_then(|extension| extension.to_str())
        .is_some_and(|extension| {
            matches!(
                extension.to_ascii_lowercase().as_str(),
                "jpg" | "jpeg" | "png" | "webp"
            )
        });
    if !supported {
        return false;
    }
    std::fs::metadata(path)
        .is_ok_and(|meta| meta.is_file() && meta.len() <= MAX_CLIPBOARD_FILE_BYTES)
}

fn watch(
    session: Arc<Session>,
    runtime: tokio::runtime::Handle,
    stop: Arc<AtomicBool>,
    enabled: Arc<AtomicBool>,
    seen: Arc<Mutex<Option<u64>>>,
    access: Arc<Mutex<()>>,
) {
    let mut clipboard = match arboard::Clipboard::new() {
        Ok(clipboard) => clipboard,
        Err(error) => {
            tracing::warn!(%error, "desktop clipboard unavailable");
            return;
        }
    };
    // Do not overwrite the phone clipboard with whatever was copied before
    // the session started; only new copies travel.
    let initial = { read_shared(&mut clipboard, &access) };
    if let Some(value) = initial {
        remember(&seen, value.fingerprint());
    }
    let mut last_sequence = clipboard_sequence();
    let mut was_enabled = enabled.load(Ordering::Relaxed);
    while !stop.load(Ordering::Relaxed) {
        std::thread::sleep(POLL_INTERVAL);
        if stop.load(Ordering::Relaxed) {
            break;
        }
        if !enabled.load(Ordering::Relaxed) {
            was_enabled = false;
            last_sequence = None;
            continue;
        }
        if !was_enabled {
            // Content copied while sharing was off stays on this desktop.
            was_enabled = true;
            if let Some(value) = read_shared(&mut clipboard, &access) {
                remember(&seen, value.fingerprint());
            }
            last_sequence = clipboard_sequence();
            continue;
        }
        if let (Some(now), Some(last)) = (clipboard_sequence(), last_sequence) {
            if now == last {
                continue;
            }
        }
        last_sequence = clipboard_sequence();
        let Some(value) = read_shared(&mut clipboard, &access) else {
            continue;
        };
        let fingerprint = value.fingerprint();
        if seen.lock().ok().and_then(|slot| *slot) == Some(fingerprint) {
            continue;
        }
        remember(&seen, fingerprint);
        match value {
            ClipboardValue::Text(text) => {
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
                tracing::debug!("desktop clipboard text sent to the phone");
            }
            ClipboardValue::Image {
                width,
                height,
                bytes,
            } => match image_payload(width, height, &bytes) {
                Ok((mime, data)) => match send_image(&session, &runtime, mime, &data) {
                    Ok(()) => tracing::debug!("desktop clipboard image sent to the phone"),
                    Err(error) => {
                        tracing::warn!(%error, "cannot send the clipboard image");
                        break;
                    }
                },
                Err(error) => tracing::warn!(%error, "cannot encode the clipboard image"),
            },
            ClipboardValue::ImageFile { path } => {
                let image = std::fs::read(&path)
                    .map_err(|error| format!("cannot read {}: {error}", path.display()))
                    .and_then(|raw| {
                        let (width, height, rgba) = decode_image(&raw)?;
                        image_payload(width, height, &rgba)
                    });
                match image {
                    Ok((mime, data)) => match send_image(&session, &runtime, mime, &data) {
                        Ok(()) => {
                            tracing::debug!(path = %path.display(), "desktop clipboard image file sent to the phone");
                        }
                        Err(error) => {
                            tracing::warn!(%error, "cannot send the clipboard image");
                            break;
                        }
                    },
                    Err(error) => tracing::warn!(%error, "cannot use the copied image file"),
                }
            }
        }
    }
}

/// Read the clipboard unless its owner asked programs like this one to skip
/// it, with the shared access lock held.
fn read_shared(clipboard: &mut arboard::Clipboard, access: &Mutex<()>) -> Option<ClipboardValue> {
    let _guard = lock(access);
    if is_secret() {
        return None;
    }
    read_clipboard(clipboard)
}

/// PNG first; when it exceeds the phone limit, JPEG and then a smaller size.
fn image_payload(
    width: usize,
    height: usize,
    rgba: &[u8],
) -> Result<(String, Vec<u8>), String> {
    let png = encode_png(width, height, rgba)?;
    if png.len() <= MAX_CLIPBOARD_IMAGE_BYTES {
        return Ok((IMAGE_MIME_PNG.to_owned(), png));
    }
    let jpeg = encode_jpeg(width, height, rgba, 88)?;
    if jpeg.len() <= MAX_CLIPBOARD_IMAGE_BYTES {
        return Ok((IMAGE_MIME_JPEG.to_owned(), jpeg));
    }
    let width = u32::try_from(width).map_err(|_| "image is too wide".to_owned())?;
    let height = u32::try_from(height).map_err(|_| "image is too tall".to_owned())?;
    let source = image::RgbaImage::from_raw(width, height, rgba.to_vec())
        .ok_or_else(|| "the image size is invalid".to_owned())?;
    let source = image::DynamicImage::ImageRgba8(source);
    for scale in [0.75f32, 0.5, 0.35, 0.25, 0.15] {
        let scaled_width = ((width as f32 * scale).round() as u32).max(1);
        let scaled_height = ((height as f32 * scale).round() as u32).max(1);
        let resized = source
            .resize_exact(
                scaled_width,
                scaled_height,
                image::imageops::FilterType::Triangle,
            )
            .to_rgb8();
        let mut jpeg = Vec::new();
        image::codecs::jpeg::JpegEncoder::new_with_quality(&mut jpeg, 85)
            .write_image(
                resized.as_raw(),
                scaled_width,
                scaled_height,
                image::ExtendedColorType::Rgb8,
            )
            .map_err(|error| error.to_string())?;
        if jpeg.len() <= MAX_CLIPBOARD_IMAGE_BYTES {
            return Ok((IMAGE_MIME_JPEG.to_owned(), jpeg));
        }
    }
    Err("The image is too large to send.".to_owned())
}

fn encode_png(width: usize, height: usize, rgba: &[u8]) -> Result<Vec<u8>, String> {
    let width = u32::try_from(width).map_err(|_| "image is too wide".to_owned())?;
    let height = u32::try_from(height).map_err(|_| "image is too tall".to_owned())?;
    let mut png = Vec::new();
    image::codecs::png::PngEncoder::new(&mut png)
        .write_image(rgba, width, height, image::ExtendedColorType::Rgba8)
        .map_err(|error| error.to_string())?;
    Ok(png)
}

fn encode_jpeg(width: usize, height: usize, rgba: &[u8], quality: u8) -> Result<Vec<u8>, String> {
    let width = u32::try_from(width).map_err(|_| "image is too wide".to_owned())?;
    let height = u32::try_from(height).map_err(|_| "image is too tall".to_owned())?;
    let source = image::RgbaImage::from_raw(width, height, rgba.to_vec())
        .ok_or_else(|| "the image size is invalid".to_owned())?;
    let rgb = image::DynamicImage::ImageRgba8(source).to_rgb8();
    let mut out = Vec::new();
    image::codecs::jpeg::JpegEncoder::new_with_quality(&mut out, quality)
        .write_image(
            rgb.as_raw(),
            rgb.width(),
            rgb.height(),
            image::ExtendedColorType::Rgb8,
        )
        .map_err(|error| error.to_string())?;
    Ok(out)
}

/// Announce one encoded image and stream its bytes on a blob bi-stream.
fn send_image(
    session: &Session,
    runtime: &tokio::runtime::Handle,
    mime: String,
    data: &[u8],
) -> Result<(), String> {
    let byte_length = u32::try_from(data.len()).map_err(|_| "image is too large".to_owned())?;
    let mut hasher = IntegrityHasher::new();
    hasher.update(data);
    let blob_hash = hasher.finalize().root_hex;
    let blob_id = blob_id_from_root(&blob_hash).ok_or_else(|| "invalid image hash".to_owned())?;
    let envelope = Envelope {
        msg_id: 0,
        reply_to: 0,
        status: None,
        body: Some(envelope::Body::ClipboardPush(ClipboardPush {
            kind: ClipboardKind::Image as i32,
            text: String::new(),
            mime,
            blob_hash,
            byte_length,
            sensitive: false,
            captured_at_unix_ms: unix_now_ms(),
            ..Default::default()
        })),
    };
    runtime.block_on(async {
        session
            .control
            .send(envelope)
            .await
            .map_err(|error| error.to_string())?;
        let sender = FileSender::new(session.connection.clone(), 0);
        sender
            .send_blob(blob_id, data)
            .await
            .map_err(|error| error.to_string())?;
        Ok::<(), String>(())
    })
}

/// Decode an image into RGBA after checking its pixel count and orientation.
fn decode_image(bytes: &[u8]) -> Result<(usize, usize, Vec<u8>), String> {
    use image::ImageDecoder as _;
    let reader = image::ImageReader::new(Cursor::new(bytes))
        .with_guessed_format()
        .map_err(|error| error.to_string())?;
    let mut decoder = reader.into_decoder().map_err(|error| error.to_string())?;
    let (width, height) = decoder.dimensions();
    if width == 0 || height == 0 {
        return Err("The image is empty.".to_owned());
    }
    if u64::from(width) * u64::from(height) > MAX_CLIPBOARD_IMAGE_PIXELS {
        return Err("The image is too large.".to_owned());
    }
    let orientation = decoder.orientation().ok();
    let mut decoded = image::DynamicImage::from_decoder(decoder).map_err(|error| error.to_string())?;
    if let Some(orientation) = orientation {
        decoded.apply_orientation(orientation);
    }
    let rgba = decoded.to_rgba8();
    Ok((rgba.width() as usize, rgba.height() as usize, rgba.into_raw()))
}

fn write_text(text: &str) -> Result<(), String> {
    let mut clipboard = arboard::Clipboard::new().map_err(|error| error.to_string())?;
    clipboard
        .set_text(text.to_owned())
        .map_err(|error| error.to_string())
}

fn write_image(width: usize, height: usize, rgba: &[u8]) -> Result<(), String> {
    let mut clipboard = arboard::Clipboard::new().map_err(|error| error.to_string())?;
    clipboard
        .set_image(arboard::ImageData {
            width,
            height,
            bytes: Cow::Borrowed(rgba),
        })
        .map_err(|error| error.to_string())
}

fn unix_now_ms() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |elapsed| elapsed.as_millis() as u64)
}
