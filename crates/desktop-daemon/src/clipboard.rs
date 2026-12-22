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
    pub fn set_text(&self, text: &str, sensitive: bool) -> Result<(), String> {
        let _guard = lock(&self.access);
        retry(|| write_text(text, sensitive))?;
        self.remember(text_fingerprint(text));
        Ok(())
    }

    /// Write an image received from the phone on the desktop clipboard and
    /// remember it so the watcher does not push it back.
    pub fn set_image(&self, bytes: &[u8], sensitive: bool) -> Result<(), String> {
        let (width, height, rgba) = decode_image(bytes)?;
        write_phone_image(&self.access, width, height, &rgba, sensitive)?;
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
                match runtime.block_on(session.control.send(envelope)) {
                    Ok(()) => tracing::debug!("desktop clipboard text sent to the phone"),
                    Err(error) => {
                        tracing::warn!(%error, "cannot send the clipboard text");
                        if session.control.is_closed() {
                            break;
                        }
                    }
                }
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
                        if session.control.is_closed() {
                            break;
                        }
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
                            if session.control.is_closed() {
                                break;
                            }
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

fn write_text(text: &str, sensitive: bool) -> Result<(), String> {
    let mut clipboard = arboard::Clipboard::new().map_err(|error| error.to_string())?;
    clipboard_set(&mut clipboard, sensitive)
        .text(text.to_owned())
        .map_err(|error| error.to_string())
}

/// Put one decoded image on the clipboard, with the shared access lock held
/// only for the write itself.
fn write_phone_image(
    access: &Mutex<()>,
    width: usize,
    height: usize,
    rgba: &[u8],
    sensitive: bool,
) -> Result<(), String> {
    // arboard applies its Windows exclusion formats to text, HTML, and file
    // lists, but not to images. Sensitive images therefore use a direct
    // clipboard write that sets the image and the exclusions together.
    #[cfg(windows)]
    if sensitive {
        let png = encode_png(width, height, rgba)?;
        let dib = dib_v5(width, height, rgba)?;
        let _guard = lock(access);
        return retry(|| write_sensitive_image(&png, &dib));
    }
    let _guard = lock(access);
    retry(|| write_image(width, height, rgba, sensitive))
}

fn write_image(width: usize, height: usize, rgba: &[u8], sensitive: bool) -> Result<(), String> {
    let mut clipboard = arboard::Clipboard::new().map_err(|error| error.to_string())?;
    clipboard_set(&mut clipboard, sensitive)
        .image(arboard::ImageData {
            width,
            height,
            bytes: Cow::Borrowed(rgba),
        })
        .map_err(|error| error.to_string())
}

/// Encode RGBA pixels as the content of a `CF_DIBV5` clipboard block.
#[cfg(windows)]
fn dib_v5(width: usize, height: usize, rgba: &[u8]) -> Result<Vec<u8>, String> {
    use windows::Win32::Graphics::Gdi::{BITMAPV5HEADER, BI_BITFIELDS, LCS_GM_IMAGES};

    // `LCS_sRGB` is missing from `windows-rs`.
    const LCS_SRGB: u32 = 0x7352_4742;

    let too_large = || "The image is too large.".to_owned();
    let pixel_bytes = width
        .checked_mul(height)
        .and_then(|pixels| pixels.checked_mul(4))
        .ok_or_else(too_large)?;
    if pixel_bytes == 0 || rgba.len() != pixel_bytes {
        return Err("The image size is invalid.".to_owned());
    }
    let header_size = std::mem::size_of::<BITMAPV5HEADER>();
    let header = BITMAPV5HEADER {
        bV5Size: u32::try_from(header_size).map_err(|_| too_large())?,
        bV5Width: i32::try_from(width).map_err(|_| too_large())?,
        bV5Height: i32::try_from(height).map_err(|_| too_large())?,
        bV5Planes: 1,
        bV5BitCount: 32,
        bV5Compression: BI_BITFIELDS,
        bV5SizeImage: u32::try_from(pixel_bytes).map_err(|_| too_large())?,
        bV5RedMask: 0x00ff_0000,
        bV5GreenMask: 0x0000_ff00,
        bV5BlueMask: 0x0000_00ff,
        bV5AlphaMask: 0xff00_0000,
        bV5CSType: LCS_SRGB,
        bV5Intent: LCS_GM_IMAGES as u32,
        ..Default::default()
    };
    // SAFETY: `header` is a repr(C) `BITMAPV5HEADER` without padding,
    // `header_size` is its size, and it stays alive while the bytes are copied.
    let header_bytes = unsafe {
        std::slice::from_raw_parts((&header as *const BITMAPV5HEADER).cast::<u8>(), header_size)
    };
    let mut dib = Vec::with_capacity(header_size.checked_add(pixel_bytes).ok_or_else(too_large)?);
    dib.extend_from_slice(header_bytes);
    // DIB rows are bottom-up and pixels are BGRA on little-endian Windows.
    for row in rgba.chunks_exact(width * 4).rev() {
        for pixel in row.chunks_exact(4) {
            dib.extend_from_slice(&[pixel[2], pixel[1], pixel[0], pixel[3]]);
        }
    }
    Ok(dib)
}

/// Write a sensitive image on Windows with the exclusion formats in the same
/// clipboard session. `arboard` skips the exclusions in its image writer.
#[cfg(windows)]
fn write_sensitive_image(png: &[u8], dib: &[u8]) -> Result<(), String> {
    use windows::core::{w, PCWSTR};
    use windows::Win32::Foundation::{GlobalFree, HANDLE};
    use windows::Win32::System::DataExchange::{
        CloseClipboard, EmptyClipboard, OpenClipboard, RegisterClipboardFormatW, SetClipboardData,
    };
    use windows::Win32::System::Memory::{GlobalAlloc, GlobalLock, GlobalUnlock, GMEM_MOVEABLE};

    // `CF_DIBV5` is 17 in `Win32_System_Ole`, which the `windows` feature set
    // of this crate does not enable.
    const CF_DIBV5: u32 = 17;

    fn register(name: PCWSTR) -> Result<u32, String> {
        // SAFETY: `name` is a static, null-terminated UTF-16 string.
        let format = unsafe { RegisterClipboardFormatW(name) };
        if format == 0 {
            Err("Cannot register a clipboard format.".to_owned())
        } else {
            Ok(format)
        }
    }

    fn put_format(format: u32, bytes: &[u8]) -> Result<(), String> {
        // SAFETY: `bytes` is readable. The moveable block is locked and checked
        // before the copy. Windows owns the block after `SetClipboardData`
        // succeeds; otherwise it is freed here.
        unsafe {
            let memory = GlobalAlloc(GMEM_MOVEABLE, bytes.len())
                .map_err(|error| format!("Cannot allocate clipboard memory: {error}"))?;
            let pointer = GlobalLock(memory).cast::<u8>();
            if pointer.is_null() {
                let _ = GlobalFree(Some(memory));
                return Err("Cannot lock the clipboard memory.".to_owned());
            }
            std::ptr::copy_nonoverlapping(bytes.as_ptr(), pointer, bytes.len());
            let _ = GlobalUnlock(memory);
            if let Err(error) = SetClipboardData(format, Some(HANDLE(memory.0))) {
                let _ = GlobalFree(Some(memory));
                return Err(format!("Cannot set the clipboard data: {error}"));
            }
        }
        Ok(())
    }

    let exclusion_formats = [
        register(w!("ExcludeClipboardContentFromMonitorProcessing"))?,
        register(w!("CanIncludeInClipboardHistory"))?,
        register(w!("CanUploadToCloudClipboard"))?,
    ];
    let png_format = register(w!("PNG"))?;

    // SAFETY: `OpenClipboard` opens the shared clipboard for this thread and
    // is matched by `CloseClipboard` below on every path.
    unsafe { OpenClipboard(None) }
        .map_err(|error| format!("Cannot open the clipboard: {error}"))?;
    let result = (|| -> Result<(), String> {
        // SAFETY: the clipboard is open on this thread.
        unsafe { EmptyClipboard() }
            .map_err(|error| format!("Cannot clear the clipboard: {error}"))?;
        // The exclusions go first: without them no image may follow.
        let zero = 0u32.to_ne_bytes();
        for format in exclusion_formats {
            put_format(format, &zero)?;
        }
        put_format(png_format, png)?;
        put_format(CF_DIBV5, dib)
    })();
    // SAFETY: the clipboard was opened above on this thread.
    let _ = unsafe { CloseClipboard() };
    result
}

/// Prepare one arboard clipboard write. Sensitive text carries the exclusion
/// formats in the same clipboard operation, so history and cloud sync never
/// see it before the mark is applied. Windows images use
/// `write_sensitive_image` instead.
#[cfg(windows)]
fn clipboard_set(clipboard: &mut arboard::Clipboard, sensitive: bool) -> arboard::Set<'_> {
    use arboard::SetExtWindows as _;

    let set = clipboard.set();
    if sensitive {
        set.exclude_from_monitoring()
            .exclude_from_history()
            .exclude_from_cloud()
    } else {
        set
    }
}

/// On Linux desktops the exclusion hint keeps sensitive content out of the
/// clipboard manager history.
#[cfg(all(
    unix,
    not(any(target_os = "macos", target_os = "android", target_os = "emscripten")),
))]
fn clipboard_set(clipboard: &mut arboard::Clipboard, sensitive: bool) -> arboard::Set<'_> {
    use arboard::SetExtLinux as _;

    let set = clipboard.set();
    if sensitive {
        set.exclude_from_history()
    } else {
        set
    }
}

#[cfg(not(any(
    windows,
    all(
        unix,
        not(any(target_os = "macos", target_os = "android", target_os = "emscripten")),
    ),
)))]
fn clipboard_set(clipboard: &mut arboard::Clipboard, _sensitive: bool) -> arboard::Set<'_> {
    clipboard.set()
}

fn unix_now_ms() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |elapsed| elapsed.as_millis() as u64)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 3x2 image where every pixel differs, so a swapped row or channel shows.
    fn sample() -> (usize, usize, Vec<u8>) {
        let rgba = (0u8..6)
            .flat_map(|i| [10 + i, 100 + i, 200 + i, 250 - i])
            .collect();
        (3, 2, rgba)
    }

    #[test]
    fn the_clipboard_png_decodes_to_the_same_pixels() {
        let (width, height, rgba) = sample();
        let png = encode_png(width, height, &rgba).unwrap();
        assert_eq!(decode_image(&png).unwrap(), (width, height, rgba));
    }

    #[test]
    fn an_oversized_phone_image_is_refused_before_decoding() {
        // Only the header is read: 6000 x 5000 is over 25 MP.
        let mut png = Vec::new();
        image::codecs::png::PngEncoder::new(&mut png)
            .write_image(
                &vec![0u8; 6000 * 5000],
                6000,
                5000,
                image::ExtendedColorType::L8,
            )
            .unwrap();
        assert!(png.len() < MAX_CLIPBOARD_IMAGE_BYTES);
        assert_eq!(decode_image(&png).unwrap_err(), "The image is too large.");
    }

    #[cfg(windows)]
    #[test]
    fn the_dib_is_bottom_up_bgra_behind_a_v5_header() {
        let (width, height, rgba) = sample();
        let dib = dib_v5(width, height, &rgba).unwrap();
        let word = |at: usize| u32::from_le_bytes(dib[at..at + 4].try_into().unwrap());
        assert_eq!(dib.len(), 124 + 24);
        assert_eq!((word(0), word(4), word(8)), (124, 3, 2));
        assert_eq!(u16::from_le_bytes([dib[14], dib[15]]), 32);
        assert_eq!((word(16), word(20)), (3, 24), "BI_BITFIELDS and byte count");
        assert_eq!((word(40), word(52)), (0x00ff_0000, 0xff00_0000));
        // The first stored pixel is the left pixel of the last row.
        assert_eq!(&dib[124..128], &[203, 103, 13, 247]);
        // The last stored pixel is the right pixel of the first row.
        assert_eq!(&dib[144..148], &[202, 102, 12, 248]);
    }

    #[cfg(windows)]
    #[test]
    fn the_dib_refuses_a_wrong_pixel_count() {
        assert!(dib_v5(3, 2, &[0; 23]).is_err());
        assert!(dib_v5(0, 2, &[]).is_err());
        assert!(dib_v5(usize::MAX, 2, &[0; 4]).is_err());
    }

    /// Replaces the clipboard of the signed-in user; save it before the run.
    #[cfg(windows)]
    #[test]
    #[ignore = "replaces the content of the real clipboard"]
    fn a_sensitive_image_is_readable_but_marked() {
        use windows::core::w;
        use windows::Win32::System::DataExchange::{
            IsClipboardFormatAvailable, RegisterClipboardFormatW,
        };

        let (width, height, rgba) = sample();
        // Opaque pixels: readers may drop the alpha channel of a bitmap.
        let rgba: Vec<u8> = rgba
            .chunks_exact(4)
            .flat_map(|pixel| [pixel[0], pixel[1], pixel[2], 255])
            .collect();
        let access = Mutex::new(());
        write_phone_image(&access, width, height, &rgba, true).unwrap();
        for name in [
            w!("ExcludeClipboardContentFromMonitorProcessing"),
            w!("CanIncludeInClipboardHistory"),
            w!("CanUploadToCloudClipboard"),
            w!("PNG"),
        ] {
            // SAFETY: `name` is static and null-terminated; both calls only
            // read global tables.
            let present = unsafe { IsClipboardFormatAvailable(RegisterClipboardFormatW(name)) };
            assert!(present.is_ok());
        }
        assert!(is_secret(), "the watcher must not send it back");
        let mut clipboard = arboard::Clipboard::new().unwrap();
        let image = clipboard.get_image().unwrap();
        assert_eq!((image.width, image.height), (width, height));
        assert_eq!(image.bytes.as_ref(), rgba.as_slice());
        drop(clipboard);

        write_phone_image(&access, width, height, &rgba, false).unwrap();
        assert!(!is_secret(), "a normal image must not be marked");
    }
}
