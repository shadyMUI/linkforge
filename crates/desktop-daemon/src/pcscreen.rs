//! Phone-controlled PC: capture the desktop screen as JPEG frames and inject
//! the mouse and keyboard input sent by the phone.
//!
//! Only Windows is supported. On other systems `start` answers with a clear
//! error and the phone does not show the feature.
//!
//! The screen is copied with GDI into a 32-bit buffer in its real pixels, resized
//! when the phone asks for less, and encoded as JPEG. A picture that did not change since the last one is not sent again,
//! so a still desktop costs almost no bandwidth. At most two pictures are on the
//! way at a time when the phone confirms them: a slow link shows fewer pictures
//! instead of old ones. Input uses `SendInput` with
//! absolute coordinates across the primary screen.

use crate::caret::CaretWatcher;
use core_net::pc_channel::{PcFrame, PcScreenSender, FRAME_HEADER};
use core_net::Session;
use core_proto::{
    envelope, Envelope, ErrorCode, PcInput, PcInputKind, PcScreenAck, PcScreenRequest,
    PcScreenResponse, Status, MAX_VIDEO_PAYLOAD,
};
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

/// Longest edge that a phone may ask for.
const MAX_WIDTH: u32 = 2560;
/// Longest edge sent to the phone unless the phone asks otherwise.
pub const DEFAULT_MAX_WIDTH: u32 = 1280;
/// JPEG quality unless the phone asks otherwise.
pub const DEFAULT_QUALITY: u8 = 65;
/// Frames per second unless the phone asks otherwise.
pub const DEFAULT_MAX_FPS: u32 = 12;

/// Modifier bits shared with the protocol (`PcModifier` values).
#[cfg_attr(not(windows), allow(dead_code))]
pub const MOD_CTRL: u32 = 1;
/// Shift bit.
#[cfg_attr(not(windows), allow(dead_code))]
pub const MOD_SHIFT: u32 = 2;
/// Alt bit.
#[cfg_attr(not(windows), allow(dead_code))]
pub const MOD_ALT: u32 = 4;
/// Windows key bit.
#[cfg_attr(not(windows), allow(dead_code))]
pub const MOD_WIN: u32 = 8;

/// Longest text typed in one message.
const MAX_TEXT_BYTES: usize = 64 * 1024;

/// Pictures that may be on the way before the phone confirms one.
const MAX_UNCONFIRMED: u32 = 2;
/// How long a missing confirmation may hold the next picture back.
const CONFIRM_TIMEOUT: Duration = Duration::from_secs(10);
/// Largest JPEG that fits in one frame of the stream.
const MAX_JPEG_BYTES: usize = MAX_VIDEO_PAYLOAD - FRAME_HEADER;
/// JPEG quality of the last try to make a picture fit.
const LOWEST_QUALITY: u8 = 20;

/// Consecutive capture failures before the stream gives up.
const MAX_CAPTURE_FAILURES: u32 = 25;

/// What the phone asked for, clamped to sane bounds.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct StreamLimits {
    /// Longest edge of the picture in pixels.
    pub max_width: u32,
    /// JPEG quality.
    pub quality: u8,
    /// Frame-rate ceiling.
    pub max_fps: u32,
}

impl StreamLimits {
    /// Clamp a phone request; zero fields take the defaults.
    pub fn from_request(request: &PcScreenRequest) -> Self {
        let max_width = if request.max_width == 0 {
            DEFAULT_MAX_WIDTH
        } else {
            request.max_width.clamp(640, MAX_WIDTH)
        };
        let quality = if request.quality == 0 {
            DEFAULT_QUALITY
        } else {
            request.quality.clamp(30, 90) as u8
        };
        let max_fps = if request.max_fps == 0 {
            DEFAULT_MAX_FPS
        } else {
            request.max_fps.clamp(1, 30)
        };
        Self {
            max_width,
            quality,
            max_fps,
        }
    }
}

/// Size of the picture sent to the phone, keeping the screen shape.
///
/// Both sides are even numbers, so the JPEG encoder handles any size.
pub fn stream_size(screen_width: u32, screen_height: u32, max_width: u32) -> (u32, u32) {
    if screen_width == 0 || screen_height == 0 {
        return (0, 0);
    }
    let longest = screen_width.max(screen_height);
    if longest <= max_width {
        return (screen_width & !1, screen_height & !1);
    }
    let scale = f64::from(max_width) / f64::from(longest);
    let width = (f64::from(screen_width) * scale).round() as u32;
    let height = (f64::from(screen_height) * scale).round() as u32;
    (width.max(2) & !1, height.max(2) & !1)
}

/// Turn a 0..1 position on the picture into the 0..65535 range of Windows'
/// absolute mouse coordinates.
#[cfg_attr(not(windows), allow(dead_code))]
pub fn absolute_xy(x: f32, y: f32) -> (i32, i32) {
    let nx = if x.is_nan() { 0.0 } else { x.clamp(0.0, 1.0) };
    let ny = if y.is_nan() { 0.0 } else { y.clamp(0.0, 1.0) };
    (
        (nx * 65535.0).round() as i32,
        (ny * 65535.0).round() as i32,
    )
}

/// Virtual-key code for a key name. Letters and digits map to their ASCII
/// codes; other characters need [`char_code`].
#[cfg_attr(not(windows), allow(dead_code))]
pub fn named_key_vk(name: &str) -> Option<u16> {
    let lower = name.trim().to_ascii_lowercase();
    let named = match lower.as_str() {
        "backspace" | "back" => 0x08,
        "tab" => 0x09,
        "enter" | "return" => 0x0D,
        "shift" => 0x10,
        "ctrl" | "control" => 0x11,
        "alt" => 0x12,
        "pause" => 0x13,
        "capslock" | "caps_lock" => 0x14,
        "escape" | "esc" => 0x1B,
        "space" | "spacebar" => 0x20,
        "pageup" | "page_up" => 0x21,
        "pagedown" | "page_down" => 0x22,
        "end" => 0x23,
        "home" => 0x24,
        "left" => 0x25,
        "up" => 0x26,
        "right" => 0x27,
        "down" => 0x28,
        "printscreen" | "print_screen" | "print" => 0x2C,
        "insert" | "ins" => 0x2D,
        "delete" | "del" => 0x2E,
        "win" | "win_key" | "meta" | "super" | "lwin" => 0x5B,
        "menu" | "apps" | "context" => 0x5D,
        "plus" => 0xBB,
        "comma" => 0xBC,
        "minus" => 0xBD,
        "period" | "dot" => 0xBE,
        "slash" => 0xBF,
        "semicolon" => 0xBA,
        "backtick" | "grave" => 0xC0,
        "bracketleft" | "open_bracket" => 0xDB,
        "backslash" => 0xDC,
        "bracketright" | "close_bracket" => 0xDD,
        "quote" => 0xDE,
        _ => {
            if let Some(rest) = lower.strip_prefix('f') {
                if let Ok(number) = rest.parse::<u16>() {
                    if (1..=24).contains(&number) {
                        return Some(0x70 + number - 1);
                    }
                }
            }
            let bytes = lower.as_bytes();
            if bytes.len() == 1 {
                let ch = bytes[0];
                if ch.is_ascii_lowercase() {
                    return Some(u16::from(ch - b'a' + b'A'));
                }
                if ch.is_ascii_digit() {
                    return Some(u16::from(ch));
                }
            }
            return None;
        }
    };
    Some(named)
}

/// Virtual-key code for a key name or a single character.
///
/// The second value is true when typing the key needs Shift on this keyboard
/// layout (for example `?` on many layouts).
#[cfg_attr(not(windows), allow(dead_code))]
pub fn key_code(name: &str) -> Option<(u16, bool)> {
    if let Some(vk) = named_key_vk(name) {
        return Some((vk, false));
    }
    let mut chars = name.chars();
    let ch = chars.next()?;
    if chars.next().is_some() {
        return None;
    }
    char_code(ch)
}

#[cfg(windows)]
fn char_code(ch: char) -> Option<(u16, bool)> {
    use windows::Win32::UI::Input::KeyboardAndMouse::VkKeyScanW;

    let mut units = [0u16; 2];
    let encoded = ch.encode_utf16(&mut units);
    if encoded.len() != 1 {
        return None;
    }
    // SAFETY: VkKeyScanW only reads the character value passed by copy.
    let scan = unsafe { VkKeyScanW(encoded[0]) };
    if scan == -1 {
        return None;
    }
    let vk = (scan as u16) & 0xFF;
    let shift = ((scan as u16) >> 8) & 1 != 0;
    Some((vk, shift))
}

#[cfg(not(windows))]
#[cfg_attr(not(windows), allow(dead_code))]
fn char_code(_ch: char) -> Option<(u16, bool)> {
    None
}

/// A shortcut split into a key and modifier bits.
#[cfg_attr(not(windows), allow(dead_code))]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ParsedCombo {
    /// Virtual-key code of the final key.
    pub vk: u16,
    /// Modifier bits (`MOD_*`), including Shift for symbol keys.
    pub modifiers: u32,
}

/// Parse a shortcut such as `ctrl+shift+esc`, `alt+tab` or `win+d`.
#[cfg_attr(not(windows), allow(dead_code))]
pub fn parse_combo(combo: &str) -> Result<ParsedCombo, String> {
    let parts: Vec<&str> = combo
        .split('+')
        .map(str::trim)
        .filter(|part| !part.is_empty())
        .collect();
    let Some((key, modifier_parts)) = parts.split_last() else {
        return Err("empty shortcut".to_owned());
    };
    let mut modifiers = 0u32;
    for part in modifier_parts {
        match part.to_ascii_lowercase().as_str() {
            "ctrl" | "control" => modifiers |= MOD_CTRL,
            "shift" => modifiers |= MOD_SHIFT,
            "alt" => modifiers |= MOD_ALT,
            "win" | "meta" | "super" | "cmd" => modifiers |= MOD_WIN,
            _ => return Err(format!("unknown modifier: {part}")),
        }
    }
    let (vk, needs_shift) = key_code(key).ok_or_else(|| format!("unknown key: {key}"))?;
    if needs_shift {
        modifiers |= MOD_SHIFT;
    }
    Ok(ParsedCombo { vk, modifiers })
}

/// Pictures sent and not confirmed by the phone yet.
///
/// The network buffers would otherwise take several seconds of pictures on a
/// slow link, and the phone would show the past.
#[derive(Debug)]
struct Confirmations {
    stream_id: u32,
    /// Newest picture that arrived on the phone.
    arrived: AtomicU32,
    changed: tokio::sync::Notify,
}

impl Confirmations {
    fn new(stream_id: u32) -> Self {
        Self {
            stream_id,
            arrived: AtomicU32::new(0),
            changed: tokio::sync::Notify::new(),
        }
    }

    /// Picture numbers start again with every stream, so a confirmation that
    /// belongs to an earlier stream does not count.
    fn note(&self, ack: &PcScreenAck) {
        if ack.stream_id == self.stream_id {
            self.arrived.fetch_max(ack.seq, Ordering::Relaxed);
            self.changed.notify_one();
        }
    }

    /// Wait until another picture may follow number `sent`.
    ///
    /// Confirmations travel on a reliable stream, so a late one means a slow
    /// link. [`CONFIRM_TIMEOUT`] is long for that reason: giving up early would
    /// fill the network with old pictures again.
    async fn room_after(&self, sent: u32) {
        let room = async {
            while sent.saturating_sub(self.arrived.load(Ordering::Relaxed)) >= MAX_UNCONFIRMED {
                self.changed.notified().await;
            }
        };
        if tokio::time::timeout(CONFIRM_TIMEOUT, room).await.is_err() {
            self.arrived.fetch_max(sent, Ordering::Relaxed);
        }
    }
}

/// One running screen capture task.
struct Running {
    confirmations: Option<Arc<Confirmations>>,
    stop: Arc<AtomicBool>,
    task: tokio::task::JoinHandle<()>,
}

/// Mouse buttons and keys that the phone pressed and did not release yet.
#[derive(Debug, Default)]
struct Held {
    buttons: Vec<u32>,
    /// Key name with the modifiers that went down with it.
    keys: Vec<(String, u32)>,
}

impl Held {
    /// Remember a press, or forget it after its release.
    fn note(&mut self, input: &PcInput) {
        match PcInputKind::try_from(input.kind) {
            Ok(PcInputKind::PointerButton) => {
                self.buttons.retain(|button| *button != input.button);
                if input.down {
                    self.buttons.push(input.button);
                }
            }
            Ok(PcInputKind::Key) => {
                self.keys.retain(|(name, _)| *name != input.key);
                if input.down {
                    self.keys.push((input.key.clone(), input.modifiers));
                }
            }
            _ => {}
        }
    }

    /// True when `input` releases something that is still pressed.
    fn releases(&self, input: &PcInput) -> bool {
        if input.down {
            return false;
        }
        match PcInputKind::try_from(input.kind) {
            Ok(PcInputKind::PointerButton) => self.buttons.contains(&input.button),
            Ok(PcInputKind::Key) => self.keys.iter().any(|(name, _)| *name == input.key),
            _ => false,
        }
    }
}

/// The single screen stream of the daemon.
#[derive(Debug, Default)]
pub struct PcRemote {
    running: Mutex<Option<Running>>,
    held: Mutex<Held>,
    caret: CaretWatcher,
}

impl std::fmt::Debug for Running {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Running").finish_non_exhaustive()
    }
}

impl PcRemote {
    /// New idle state.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Stop the running stream, if any, and release what the phone still holds.
    ///
    /// The link can drop in the middle of a drag. Without the release the PC
    /// would go on dragging until somebody clicks its own mouse.
    pub fn stop(&self) {
        self.caret.stop();
        let running = self.running.lock().ok().and_then(|mut slot| slot.take());
        if let Some(running) = running {
            running.stop.store(true, Ordering::Relaxed);
            running.task.abort();
        }
        let held = self
            .held
            .lock()
            .map(|mut held| std::mem::take(&mut *held))
            .unwrap_or_default();
        for button in held.buttons {
            if let Err(error) = platform::release_button(button) {
                tracing::warn!(%error, button, "cannot release the mouse button");
            }
        }
        for (name, modifiers) in held.keys {
            if let Err(error) = platform::key(&name, false, modifiers) {
                tracing::warn!(%error, "cannot release the key");
            }
        }
    }

    /// Send the mouse or keyboard event received from the phone.
    ///
    /// Without a running stream only the release of something still pressed is
    /// accepted: the phone controls the PC only while it shows the screen.
    pub fn apply(&self, input: &PcInput) -> Result<(), String> {
        let streaming = self
            .running
            .lock()
            .is_ok_and(|slot| slot.as_ref().is_some_and(|running| !running.task.is_finished()));
        let mut held = self
            .held
            .lock()
            .map_err(|_| "the input state is unavailable".to_owned())?;
        if !streaming && !held.releases(input) {
            return Err("no screen stream is running".to_owned());
        }
        apply_input(input)?;
        held.note(input);
        match PcInputKind::try_from(input.kind) {
            Ok(PcInputKind::PointerButton) if input.button == 1 && !input.down => {
                self.caret.tapped(input.tap, input.x, input.y);
            }
            Ok(PcInputKind::Key | PcInputKind::Text | PcInputKind::Shortcut) => self.caret.typed(),
            _ => {}
        }
        Ok(())
    }

    /// The phone received a picture.
    pub fn confirm(&self, ack: &PcScreenAck) {
        if let Ok(running) = self.running.lock() {
            if let Some(confirmations) = running.as_ref().and_then(|task| task.confirmations.as_ref()) {
                confirmations.note(ack);
            }
        }
    }
}

/// True when this operating system can share and control the desktop.
#[must_use]
pub fn is_supported() -> bool {
    cfg!(windows)
}

fn status(code: ErrorCode, message: &str) -> Option<Status> {
    Some(Status {
        code: code as i32,
        message: message.to_owned(),
    })
}

fn failure(code: ErrorCode, message: &str) -> PcScreenResponse {
    PcScreenResponse {
        status: status(code, message),
        ..Default::default()
    }
}

/// Id for one stream. The phone treats 0 as "no id".
fn next_stream_id() -> u32 {
    static LAST: AtomicU32 = AtomicU32::new(0);
    LAST.fetch_add(1, Ordering::Relaxed).wrapping_add(1).max(1)
}

/// An open stream that does not capture the screen yet.
#[derive(Debug)]
pub struct Prepared {
    sender: PcScreenSender,
    limits: StreamLimits,
    screen: (u32, u32),
    stream: (u32, u32),
    ack_frames: bool,
    caret: bool,
}

/// Check one phone request and open its stream, without starting the capture.
///
/// The error is the reply for the phone, with the reason why the stream cannot
/// run.
pub async fn prepare(
    session: &Session,
    request: &PcScreenRequest,
) -> Result<Prepared, PcScreenResponse> {
    if !is_supported() {
        return Err(failure(
            ErrorCode::UnsupportedCapability,
            "Screen control is only available on a Windows PC.",
        ));
    }
    let Some((screen_width, screen_height)) = platform::screen_size() else {
        return Err(failure(ErrorCode::Io, "Cannot read the size of the PC screen."));
    };
    let limits = StreamLimits::from_request(request);
    let (stream_width, stream_height) = stream_size(screen_width, screen_height, limits.max_width);
    if stream_width < 2 || stream_height < 2 {
        return Err(failure(ErrorCode::Io, "The PC screen is too small to share."));
    }
    let sender = match PcScreenSender::open(&session.connection, next_stream_id()).await {
        Ok(sender) => sender,
        Err(error) => {
            tracing::warn!(%error, "cannot open the PC screen stream");
            return Err(failure(ErrorCode::Io, "Cannot open the screen stream."));
        }
    };
    Ok(Prepared {
        sender,
        limits,
        screen: (screen_width, screen_height),
        stream: (stream_width, stream_height),
        ack_frames: request.ack_frames,
        caret: request.caret,
    })
}

impl Prepared {
    /// Start the capture, replacing any running stream, and return the reply
    /// for the phone.
    pub fn launch(self, remote: &PcRemote, session: &Arc<Session>) -> PcScreenResponse {
        let Self {
            sender,
            limits,
            screen: (screen_width, screen_height),
            stream: (stream_width, stream_height),
            ack_frames,
            caret,
        } = self;
        remote.stop();
        let stream_id = sender.stream_id();
        let stop = Arc::new(AtomicBool::new(false));
        let confirmations = ack_frames.then(|| Arc::new(Confirmations::new(stream_id)));
        let task = tokio::spawn(capture_loop(
            sender,
            Arc::clone(&stop),
            limits,
            (stream_width, stream_height),
            confirmations.clone(),
        ));
        if let Ok(mut running) = remote.running.lock() {
            *running = Some(Running {
                confirmations,
                stop,
                task,
            });
        }
        let caret = caret && watch_caret(remote, session, stream_id);
        tracing::info!(
            screen_width,
            screen_height,
            stream_width,
            stream_height,
            fps = limits.max_fps,
            ack_frames,
            caret,
            "PC screen stream started"
        );
        PcScreenResponse {
            width: screen_width,
            height: screen_height,
            stream_width,
            stream_height,
            max_fps: limits.max_fps,
            status: status(ErrorCode::Ok, ""),
            stream_id,
            ack_frames,
            caret,
        }
    }
}

/// Send the place of the text cursor to the phone until the stream stops.
fn watch_caret(remote: &PcRemote, session: &Arc<Session>, stream_id: u32) -> bool {
    let (sender, mut moves) = tokio::sync::mpsc::unbounded_channel();
    if !remote.caret.start(stream_id, sender) {
        return false;
    }
    let session = Arc::downgrade(session);
    tokio::spawn(async move {
        while let Some(caret) = moves.recv().await {
            let Some(session) = session.upgrade() else {
                break;
            };
            let message = Envelope {
                body: Some(envelope::Body::PcCaret(caret)),
                ..Default::default()
            };
            if session.control.send(message).await.is_err() {
                break;
            }
        }
    });
    true
}

fn apply_input(input: &PcInput) -> Result<(), String> {
    match PcInputKind::try_from(input.kind).unwrap_or(PcInputKind::Unspecified) {
        PcInputKind::PointerMove => platform::pointer_move(input.x, input.y),
        PcInputKind::PointerButton => {
            platform::pointer_button(input.x, input.y, input.button, input.down)
        }
        PcInputKind::PointerWheel => platform::wheel(input.x, input.y, input.wheel),
        PcInputKind::Key => platform::key(&input.key, input.down, input.modifiers),
        PcInputKind::Text => {
            if input.text.len() > MAX_TEXT_BYTES {
                return Err("typed text is too large".to_owned());
            }
            platform::text(&input.text)
        }
        PcInputKind::Shortcut => platform::shortcut(&input.combo),
        PcInputKind::Unspecified => Ok(()),
    }
}

async fn capture_loop(
    mut sender: PcScreenSender,
    stop: Arc<AtomicBool>,
    limits: StreamLimits,
    size: (u32, u32),
    confirmations: Option<Arc<Confirmations>>,
) {
    let interval = Duration::from_millis((1000 / u64::from(limits.max_fps.max(1))).max(5));
    let mut seq = 0u32;
    let mut previous: Option<Vec<u8>> = None;
    let mut failures = 0u32;
    loop {
        if let Some(confirmations) = &confirmations {
            // Wait first and copy the screen after, so the picture is fresh.
            confirmations.room_after(seq).await;
        }
        if stop.load(Ordering::Relaxed) {
            break;
        }
        let started = std::time::Instant::now();
        let (width, height, quality) = (size.0, size.1, limits.quality);
        let last = previous.take();
        let step = tokio::task::spawn_blocking(move || encode_step(last, width, height, quality)).await;
        match step {
            Ok(Ok((raw, jpeg))) => {
                failures = 0;
                previous = Some(raw);
                if let Some(jpeg) = jpeg {
                    seq = seq.wrapping_add(1);
                    let frame = PcFrame {
                        seq,
                        width: size.0 as u16,
                        height: size.1 as u16,
                        jpeg,
                    };
                    if let Err(error) = sender.send_frame(&frame).await {
                        tracing::info!(%error, "PC screen stream closed");
                        break;
                    }
                }
            }
            Ok(Err(error)) => {
                failures += 1;
                tracing::debug!(%error, "PC screen capture failed");
                if failures >= MAX_CAPTURE_FAILURES {
                    tracing::warn!(%error, "PC screen capture stopped");
                    break;
                }
            }
            Err(error) => {
                failures += 1;
                tracing::debug!(%error, "PC screen capture task failed");
                if failures >= MAX_CAPTURE_FAILURES {
                    break;
                }
            }
        }
        if stop.load(Ordering::Relaxed) {
            break;
        }
        let elapsed = started.elapsed();
        if elapsed < interval {
            tokio::time::sleep(interval - elapsed).await;
        }
    }
    let _ = sender.finish().await;
    tracing::info!("PC screen stream ended");
}

/// Copy the screen, resize it and encode one JPEG.
///
/// Returns the full-size RGB copy for the next comparison and `None` for the
/// picture when the screen did not change since `previous`.
fn encode_step(
    previous: Option<Vec<u8>>,
    stream_width: u32,
    stream_height: u32,
    quality: u8,
) -> Result<(Vec<u8>, Option<Vec<u8>>), String> {
    let (screen_width, screen_height, raw) = platform::capture_rgb()?;
    if previous.as_deref() == Some(raw.as_slice()) {
        return Ok((raw, None));
    }
    let image = image::RgbImage::from_raw(screen_width, screen_height, raw)
        .ok_or_else(|| "screen buffer size mismatch".to_owned())?;
    let jpeg = if (screen_width, screen_height) == (stream_width, stream_height) {
        encode_jpeg(&image, quality, MAX_JPEG_BYTES)?
    } else {
        let scaled = image::imageops::thumbnail(&image, stream_width, stream_height);
        encode_jpeg(&scaled, quality, MAX_JPEG_BYTES)?
    };
    Ok((image.into_raw(), Some(jpeg)))
}

/// Encode a picture in at most `limit` bytes, with less quality when needed.
///
/// A picture that does not fit in one frame would end the stream.
fn encode_jpeg(image: &image::RgbImage, quality: u8, limit: usize) -> Result<Vec<u8>, String> {
    let mut quality = quality;
    loop {
        let mut jpeg = Vec::new();
        image::codecs::jpeg::JpegEncoder::new_with_quality(&mut jpeg, quality)
            .encode(
                image.as_raw(),
                image.width(),
                image.height(),
                image::ExtendedColorType::Rgb8,
            )
            .map_err(|error| format!("JPEG encoder failed: {error}"))?;
        if jpeg.len() <= limit {
            return Ok(jpeg);
        }
        if quality <= LOWEST_QUALITY {
            return Err(format!("the picture is too large: {} bytes", jpeg.len()));
        }
        quality = quality.saturating_sub(25).max(LOWEST_QUALITY);
    }
}

#[cfg(windows)]
mod platform {
    use super::{
        absolute_xy, key_code, parse_combo, MOD_ALT, MOD_CTRL, MOD_SHIFT, MOD_WIN,
    };
    use core::ffi::c_void;
    use windows::Win32::Graphics::Gdi::{
        BitBlt, CreateCompatibleDC, CreateDIBSection, DeleteDC, DeleteObject, GetDC, ReleaseDC,
        SelectObject, BITMAPINFO, BITMAPINFOHEADER, BI_RGB, DIB_RGB_COLORS, HGDIOBJ, SRCCOPY,
    };
    use windows::Win32::UI::Input::KeyboardAndMouse::{
        SendInput, INPUT, INPUT_0, INPUT_KEYBOARD, INPUT_MOUSE, KEYBDINPUT, KEYBD_EVENT_FLAGS,
        KEYEVENTF_EXTENDEDKEY, KEYEVENTF_KEYUP, KEYEVENTF_UNICODE, MOUSEINPUT, MOUSEEVENTF_ABSOLUTE,
        MOUSEEVENTF_LEFTDOWN, MOUSEEVENTF_LEFTUP, MOUSEEVENTF_MIDDLEDOWN, MOUSEEVENTF_MIDDLEUP,
        MOUSEEVENTF_MOVE, MOUSEEVENTF_RIGHTDOWN, MOUSEEVENTF_RIGHTUP, MOUSEEVENTF_WHEEL,
        MOUSE_EVENT_FLAGS,
    };
    use windows::Win32::UI::HiDpi::{
        SetThreadDpiAwarenessContext, DPI_AWARENESS_CONTEXT,
        DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2,
    };
    use windows::Win32::UI::WindowsAndMessaging::{GetSystemMetrics, SM_CXSCREEN, SM_CYSCREEN};

    /// Lets this thread see the real pixels of the screen until it is dropped.
    ///
    /// Without it Windows shows the daemon a smaller screen when the display
    /// uses a scale above 100 %, and the picture is blurred before it is sent.
    /// The threads are shared with other work, so the old mode comes back.
    struct RealPixels(DPI_AWARENESS_CONTEXT);

    impl RealPixels {
        fn enter() -> Self {
            // SAFETY: changes only how this thread sees the screen.
            Self(unsafe { SetThreadDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2) })
        }
    }

    impl Drop for RealPixels {
        fn drop(&mut self) {
            if !self.0 .0.is_null() {
                // SAFETY: puts back the mode that `enter` replaced.
                unsafe { SetThreadDpiAwarenessContext(self.0) };
            }
        }
    }

    const WHEEL_DELTA: f32 = 120.0;

    /// Size of the primary screen in real pixels.
    pub fn screen_size() -> Option<(u32, u32)> {
        let _real = RealPixels::enter();
        // SAFETY: GetSystemMetrics only reads a system constant.
        let width = unsafe { GetSystemMetrics(SM_CXSCREEN) };
        // SAFETY: same as above.
        let height = unsafe { GetSystemMetrics(SM_CYSCREEN) };
        (width > 0 && height > 0).then_some((width as u32, height as u32))
    }

    /// Copy the primary screen as packed RGB, top row first.
    pub fn capture_rgb() -> Result<(u32, u32, Vec<u8>), String> {
        let _real = RealPixels::enter();
        let (width, height) = screen_size().ok_or_else(|| "no screen".to_owned())?;
        let row_bytes = width as usize * 4;
        let buffer_bytes = row_bytes * height as usize;
        // SAFETY: every GDI object created below is released before returning,
        // and the pixel buffer is read only after a successful BitBlt copy.
        unsafe {
            let screen = GetDC(None);
            if screen.0.is_null() {
                return Err("cannot open the primary screen".to_owned());
            }
            let memory = CreateCompatibleDC(Some(screen));
            let info = BITMAPINFO {
                bmiHeader: BITMAPINFOHEADER {
                    biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
                    biWidth: width as i32,
                    biHeight: -(height as i32),
                    biPlanes: 1,
                    biBitCount: 32,
                    biCompression: BI_RGB.0,
                    ..Default::default()
                },
                ..Default::default()
            };
            let mut bits: *mut c_void = std::ptr::null_mut();
            let outcome = (|| -> Result<Vec<u8>, String> {
                let bitmap = CreateDIBSection(
                    Some(memory),
                    &info,
                    DIB_RGB_COLORS,
                    &mut bits,
                    None,
                    0,
                )
                .map_err(|error| format!("cannot create the screen buffer: {error}"))?;
                let previous = SelectObject(memory, HGDIOBJ(bitmap.0));
                let copied = BitBlt(
                    memory,
                    0,
                    0,
                    width as i32,
                    height as i32,
                    Some(screen),
                    0,
                    0,
                    SRCCOPY,
                );
                let _ = SelectObject(memory, previous);
                let result = match copied {
                    Ok(()) if !bits.is_null() => {
                        let source = std::slice::from_raw_parts(bits as *const u8, buffer_bytes);
                        let mut rgb = vec![0u8; width as usize * height as usize * 3];
                        for (pixel, out) in source.chunks_exact(4).zip(rgb.chunks_exact_mut(3)) {
                            out[0] = pixel[2];
                            out[1] = pixel[1];
                            out[2] = pixel[0];
                        }
                        Ok(rgb)
                    }
                    Ok(()) => Err("the screen buffer is empty".to_owned()),
                    Err(error) => Err(format!("cannot copy the screen: {error}")),
                };
                let _ = DeleteObject(HGDIOBJ(bitmap.0));
                result
            })();
            let _ = DeleteDC(memory);
            ReleaseDC(None, screen);
            outcome.map(|rgb| (width, height, rgb))
        }
    }

    fn mouse_input(dx: i32, dy: i32, data: u32, flags: MOUSE_EVENT_FLAGS) -> INPUT {
        INPUT {
            r#type: INPUT_MOUSE,
            Anonymous: INPUT_0 {
                mi: MOUSEINPUT {
                    dx,
                    dy,
                    mouseData: data,
                    dwFlags: flags,
                    time: 0,
                    dwExtraInfo: 0,
                },
            },
        }
    }

    fn key_input(vk: u16, scan: u16, flags: KEYBD_EVENT_FLAGS) -> INPUT {
        INPUT {
            r#type: INPUT_KEYBOARD,
            Anonymous: INPUT_0 {
                ki: KEYBDINPUT {
                    wVk: windows::Win32::UI::Input::KeyboardAndMouse::VIRTUAL_KEY(vk),
                    wScan: scan,
                    dwFlags: flags,
                    time: 0,
                    dwExtraInfo: 0,
                },
            },
        }
    }

    fn send(inputs: &[INPUT]) -> Result<(), String> {
        if inputs.is_empty() {
            return Ok(());
        }
        // SAFETY: `inputs` is a valid slice of initialized INPUT values whose
        // size is passed to SendInput as required.
        let sent = unsafe { SendInput(inputs, std::mem::size_of::<INPUT>() as i32) };
        if sent as usize == inputs.len() {
            Ok(())
        } else {
            Err("the system refused the input".to_owned())
        }
    }

    fn modifier_keys(mask: u32) -> Vec<u16> {
        let mut keys = Vec::with_capacity(4);
        if mask & MOD_CTRL != 0 {
            keys.push(0x11);
        }
        if mask & MOD_SHIFT != 0 {
            keys.push(0x10);
        }
        if mask & MOD_ALT != 0 {
            keys.push(0x12);
        }
        if mask & MOD_WIN != 0 {
            keys.push(0x5B);
        }
        keys
    }

    fn is_extended(vk: u16) -> bool {
        matches!(vk, 0x21..=0x2E | 0x5B..=0x5D)
    }

    fn key_down(vk: u16) -> INPUT {
        let mut flags = KEYBD_EVENT_FLAGS(0);
        if is_extended(vk) {
            flags |= KEYEVENTF_EXTENDEDKEY;
        }
        key_input(vk, 0, flags)
    }

    fn key_up(vk: u16) -> INPUT {
        let mut flags = KEYEVENTF_KEYUP;
        if is_extended(vk) {
            flags |= KEYEVENTF_EXTENDEDKEY;
        }
        key_input(vk, 0, flags)
    }

    /// Move the pointer to a 0..1 position.
    pub fn pointer_move(x: f32, y: f32) -> Result<(), String> {
        let (dx, dy) = absolute_xy(x, y);
        send(&[mouse_input(
            dx,
            dy,
            0,
            MOUSEEVENTF_MOVE | MOUSEEVENTF_ABSOLUTE,
        )])
    }

    /// Press or release one button at a 0..1 position: 1 left, 2 right, 3 middle.
    pub fn pointer_button(x: f32, y: f32, button: u32, down: bool) -> Result<(), String> {
        let (dx, dy) = absolute_xy(x, y);
        let flag = match (button, down) {
            (1, true) => MOUSEEVENTF_LEFTDOWN,
            (1, false) => MOUSEEVENTF_LEFTUP,
            (2, true) => MOUSEEVENTF_RIGHTDOWN,
            (2, false) => MOUSEEVENTF_RIGHTUP,
            (3, true) => MOUSEEVENTF_MIDDLEDOWN,
            (3, false) => MOUSEEVENTF_MIDDLEUP,
            _ => return Err("unknown mouse button".to_owned()),
        };
        send(&[
            mouse_input(dx, dy, 0, MOUSEEVENTF_MOVE | MOUSEEVENTF_ABSOLUTE),
            mouse_input(0, 0, 0, flag),
        ])
    }

    /// Release one button where the pointer is now.
    pub fn release_button(button: u32) -> Result<(), String> {
        let flag = match button {
            1 => MOUSEEVENTF_LEFTUP,
            2 => MOUSEEVENTF_RIGHTUP,
            3 => MOUSEEVENTF_MIDDLEUP,
            _ => return Err("unknown mouse button".to_owned()),
        };
        send(&[mouse_input(0, 0, 0, flag)])
    }

    /// Turn the wheel by a number of notches; positive scrolls up.
    pub fn wheel(x: f32, y: f32, notches: f32) -> Result<(), String> {
        let delta = (notches * WHEEL_DELTA).round();
        if delta == 0.0 {
            return Ok(());
        }
        let delta = delta.clamp(-12000.0, 12000.0) as i32;
        let (dx, dy) = absolute_xy(x, y);
        send(&[
            mouse_input(dx, dy, 0, MOUSEEVENTF_MOVE | MOUSEEVENTF_ABSOLUTE),
            mouse_input(0, 0, delta as u32, MOUSEEVENTF_WHEEL),
        ])
    }

    /// Press or release a named key with modifier bits.
    pub fn key(name: &str, down: bool, modifiers: u32) -> Result<(), String> {
        let (vk, needs_shift) =
            key_code(name).ok_or_else(|| format!("unknown key: {name}"))?;
        let mask = modifiers | if needs_shift { MOD_SHIFT } else { 0 };
        let mods = modifier_keys(mask & (MOD_CTRL | MOD_SHIFT | MOD_ALT | MOD_WIN));
        let mut events = Vec::with_capacity(mods.len() * 2 + 1);
        if down {
            for &modifier in &mods {
                events.push(key_down(modifier));
            }
            events.push(key_down(vk));
        } else {
            events.push(key_up(vk));
            for &modifier in mods.iter().rev() {
                events.push(key_up(modifier));
            }
        }
        send(&events)
    }

    /// Type text with Unicode key events.
    pub fn text(text: &str) -> Result<(), String> {
        let mut events = Vec::new();
        for unit in text.encode_utf16() {
            events.push(key_input(0, unit, KEYEVENTF_UNICODE));
            events.push(key_input(0, unit, KEYEVENTF_UNICODE | KEYEVENTF_KEYUP));
        }
        for chunk in events.chunks(64) {
            send(chunk)?;
        }
        Ok(())
    }

    /// Press and release a shortcut such as `ctrl+c` or `alt+tab`.
    pub fn shortcut(combo: &str) -> Result<(), String> {
        let parsed = parse_combo(combo)?;
        let mods = modifier_keys(parsed.modifiers);
        let mut events = Vec::with_capacity(mods.len() * 2 + 2);
        for &modifier in &mods {
            events.push(key_down(modifier));
        }
        events.push(key_down(parsed.vk));
        events.push(key_up(parsed.vk));
        for &modifier in mods.iter().rev() {
            events.push(key_up(modifier));
        }
        send(&events)
    }
}

#[cfg(not(windows))]
mod platform {
    /// No screen capture outside Windows.
    pub fn screen_size() -> Option<(u32, u32)> {
        None
    }

    /// No screen capture outside Windows.
    pub fn capture_rgb() -> Result<(u32, u32, Vec<u8>), String> {
        Err("Screen control is only available on a Windows PC.".to_owned())
    }

    /// No input injection outside Windows.
    pub fn pointer_move(_x: f32, _y: f32) -> Result<(), String> {
        Err("Screen control is only available on a Windows PC.".to_owned())
    }

    /// No input injection outside Windows.
    pub fn pointer_button(_x: f32, _y: f32, _button: u32, _down: bool) -> Result<(), String> {
        Err("Screen control is only available on a Windows PC.".to_owned())
    }

    /// No input injection outside Windows.
    pub fn release_button(_button: u32) -> Result<(), String> {
        Err("Screen control is only available on a Windows PC.".to_owned())
    }

    /// No input injection outside Windows.
    pub fn wheel(_x: f32, _y: f32, _notches: f32) -> Result<(), String> {
        Err("Screen control is only available on a Windows PC.".to_owned())
    }

    /// No input injection outside Windows.
    pub fn key(_name: &str, _down: bool, _modifiers: u32) -> Result<(), String> {
        Err("Screen control is only available on a Windows PC.".to_owned())
    }

    /// No input injection outside Windows.
    pub fn text(_text: &str) -> Result<(), String> {
        Err("Screen control is only available on a Windows PC.".to_owned())
    }

    /// No input injection outside Windows.
    pub fn shortcut(_combo: &str) -> Result<(), String> {
        Err("Screen control is only available on a Windows PC.".to_owned())
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used)]
mod tests {
    use super::*;

    fn button(button: u32, down: bool) -> PcInput {
        PcInput {
            kind: PcInputKind::PointerButton as i32,
            button,
            down,
            ..Default::default()
        }
    }

    fn key(name: &str, modifiers: u32, down: bool) -> PcInput {
        PcInput {
            kind: PcInputKind::Key as i32,
            key: name.to_owned(),
            modifiers,
            down,
            ..Default::default()
        }
    }

    #[test]
    fn a_press_stays_held_until_its_release() {
        let mut held = Held::default();
        held.note(&button(1, true));
        held.note(&key("a", MOD_CTRL, true));
        held.note(&key("a", MOD_CTRL, true));
        assert!(held.releases(&button(1, false)));
        assert!(!held.releases(&button(1, true)));
        assert!(!held.releases(&button(2, false)));
        assert_eq!(held.keys, [("a".to_owned(), MOD_CTRL)]);
        held.note(&button(1, false));
        held.note(&key("a", 0, false));
        assert!(held.buttons.is_empty() && held.keys.is_empty());
    }

    #[test]
    fn input_without_a_stream_is_refused() {
        let remote = PcRemote::new();
        assert!(remote.apply(&button(1, true)).is_err());
        assert!(remote.apply(&button(1, false)).is_err());
        assert!(remote.held.lock().unwrap().buttons.is_empty());
    }

    #[test]
    fn stream_size_keeps_the_shape_and_scales_down() {
        assert_eq!(stream_size(1920, 1080, 1280), (1280, 720));
        assert_eq!(stream_size(1600, 900, 1280), (1280, 720));
        assert_eq!(stream_size(1280, 720, 1280), (1280, 720));
        assert_eq!(stream_size(1024, 768, 1280), (1024, 768));
        assert_eq!(stream_size(1080, 1920, 960), (540, 960));
        assert_eq!(stream_size(0, 0, 1280), (0, 0));
    }

    #[test]
    fn limits_clamp_requests_and_keep_defaults() {
        let defaults = StreamLimits::from_request(&PcScreenRequest::default());
        assert_eq!(
            defaults,
            StreamLimits {
                max_width: DEFAULT_MAX_WIDTH,
                quality: DEFAULT_QUALITY,
                max_fps: DEFAULT_MAX_FPS
            }
        );
        let huge = StreamLimits::from_request(&PcScreenRequest {
            stop: false,
            max_width: 9000,
            quality: 300,
            max_fps: 240,
            ..Default::default()
        });
        assert_eq!(huge, StreamLimits { max_width: 2560, quality: 90, max_fps: 30 });
        let tiny = StreamLimits::from_request(&PcScreenRequest {
            stop: false,
            max_width: 10,
            quality: 1,
            max_fps: 1,
            ..Default::default()
        });
        assert_eq!(tiny, StreamLimits { max_width: 640, quality: 30, max_fps: 1 });
    }

    #[tokio::test(start_paused = true)]
    async fn unconfirmed_pictures_hold_the_next_one_back() {
        let ack = |stream_id, seq| PcScreenAck { stream_id, seq };
        let confirmations = Arc::new(Confirmations::new(5));
        let started = tokio::time::Instant::now();
        confirmations.room_after(0).await;
        confirmations.room_after(1).await;
        assert_eq!(started.elapsed(), Duration::ZERO);

        let waiting = tokio::spawn({
            let confirmations = Arc::clone(&confirmations);
            async move { confirmations.room_after(2).await }
        });
        tokio::time::sleep(Duration::from_millis(300)).await;
        confirmations.note(&ack(4, 2));
        tokio::time::sleep(Duration::from_millis(100)).await;
        assert!(!waiting.is_finished(), "a confirmation of an old stream does not count");
        confirmations.note(&ack(5, 1));
        waiting.await.unwrap();
        assert_eq!(started.elapsed(), Duration::from_millis(400));

        // A lost confirmation delays the stream once and does not stop it.
        confirmations.room_after(3).await;
        assert_eq!(started.elapsed(), Duration::from_millis(400) + CONFIRM_TIMEOUT);
        confirmations.room_after(4).await;
        assert_eq!(started.elapsed(), Duration::from_millis(400) + CONFIRM_TIMEOUT);
    }

    #[test]
    fn a_picture_that_is_too_large_loses_quality() {
        let mut noise = 1u32;
        let image = image::RgbImage::from_fn(128, 128, |_, _| {
            noise = noise.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            image::Rgb([(noise >> 24) as u8, (noise >> 16) as u8, (noise >> 8) as u8])
        });
        let full = encode_jpeg(&image, 90, usize::MAX).unwrap();
        let smaller = encode_jpeg(&image, 90, full.len() - 1).unwrap();
        assert!(smaller.len() < full.len());
        assert_eq!(&smaller[..2], &[0xFF, 0xD8]);
        assert!(encode_jpeg(&image, 90, 100).is_err());
    }

    #[cfg(windows)]
    #[test]
    fn the_capture_leaves_the_thread_as_it_was() {
        use windows::Win32::UI::HiDpi::{AreDpiAwarenessContextsEqual, GetThreadDpiAwarenessContext};
        // SAFETY: reads the mode of this thread.
        let before = unsafe { GetThreadDpiAwarenessContext() };
        let _ = platform::screen_size();
        let _ = platform::capture_rgb();
        // SAFETY: as above.
        let same = unsafe { AreDpiAwarenessContextsEqual(before, GetThreadDpiAwarenessContext()) };
        assert!(same.as_bool());
    }

    #[test]
    fn absolute_mouse_positions_cover_the_screen() {
        assert_eq!(absolute_xy(0.0, 0.0), (0, 0));
        assert_eq!(absolute_xy(1.0, 1.0), (65535, 65535));
        assert_eq!(absolute_xy(0.5, 0.25), (32768, 16384));
        assert_eq!(absolute_xy(-1.0, 2.0), (0, 65535));
        assert_eq!(absolute_xy(f32::NAN, f32::NAN), (0, 0));
    }

    #[test]
    fn named_keys_map_to_windows_virtual_keys() {
        assert_eq!(named_key_vk("enter"), Some(0x0D));
        assert_eq!(named_key_vk("Backspace"), Some(0x08));
        assert_eq!(named_key_vk("esc"), Some(0x1B));
        assert_eq!(named_key_vk("tab"), Some(0x09));
        assert_eq!(named_key_vk("F5"), Some(0x74));
        assert_eq!(named_key_vk("f12"), Some(0x7B));
        assert_eq!(named_key_vk("a"), Some(0x41));
        assert_eq!(named_key_vk("7"), Some(0x37));
        assert_eq!(named_key_vk("win"), Some(0x5B));
        assert_eq!(named_key_vk("plus"), Some(0xBB));
        assert_eq!(named_key_vk("nope"), None);
    }

    #[test]
    fn shortcuts_parse_modifiers_and_key() {
        let copy = parse_combo("ctrl+c").unwrap();
        assert_eq!(copy, ParsedCombo { vk: 0x43, modifiers: MOD_CTRL });
        let tasks = parse_combo("ctrl+shift+esc").unwrap();
        assert_eq!(tasks, ParsedCombo { vk: 0x1B, modifiers: MOD_CTRL | MOD_SHIFT });
        let switch = parse_combo("alt+tab").unwrap();
        assert_eq!(switch, ParsedCombo { vk: 0x09, modifiers: MOD_ALT });
        let desktop = parse_combo("Win+D").unwrap();
        assert_eq!(desktop, ParsedCombo { vk: 0x44, modifiers: MOD_WIN });
        let start = parse_combo("win").unwrap();
        assert_eq!(start, ParsedCombo { vk: 0x5B, modifiers: 0 });
        let zoom = parse_combo("ctrl+plus").unwrap();
        assert_eq!(zoom, ParsedCombo { vk: 0xBB, modifiers: MOD_CTRL });
        assert!(parse_combo("hyper+c").is_err());
        assert!(parse_combo("ctrl+nope").is_err());
        assert!(parse_combo("").is_err());
    }

    #[test]
    fn refuses_bad_input_without_touching_the_system() {
        let bad_key = PcInput {
            kind: PcInputKind::Key as i32,
            key: "definitely-not-a-key".to_owned(),
            down: true,
            ..Default::default()
        };
        assert!(apply_input(&bad_key).is_err());
        let huge_text = PcInput {
            kind: PcInputKind::Text as i32,
            text: "x".repeat(MAX_TEXT_BYTES + 1),
            ..Default::default()
        };
        assert!(apply_input(&huge_text).is_err());
        let bad_button = PcInput {
            kind: PcInputKind::PointerButton as i32,
            button: 9,
            down: true,
            ..Default::default()
        };
        assert!(apply_input(&bad_button).is_err());
        let empty = PcInput::default();
        assert!(apply_input(&empty).is_ok());
    }

    #[cfg(windows)]
    #[test]
    #[ignore = "needs an interactive desktop session"]
    fn captures_the_real_screen_as_jpeg() {
        let (width, height, raw) = platform::capture_rgb().unwrap();
        assert!(width >= 640, "screen width {width}");
        assert!(height >= 480, "screen height {height}");
        assert_eq!(raw.len(), (width as usize) * (height as usize) * 3);
        let (sw, sh) = stream_size(width, height, 1280);
        let (_raw, jpeg) = encode_step(None, sw, sh, 65).unwrap();
        let jpeg = jpeg.unwrap();
        assert_eq!(&jpeg[..2], &[0xFF, 0xD8], "JPEG start marker");
        assert_eq!(&jpeg[jpeg.len() - 2..], &[0xFF, 0xD9], "JPEG end marker");
        assert!(jpeg.len() > 2_000, "JPEG is suspiciously small: {}", jpeg.len());
        let (next_raw, unchanged) = encode_step(Some(_raw), sw, sh, 65).unwrap();
        assert_eq!(next_raw.len(), raw.len());
        let _ = unchanged;
    }

    #[cfg(windows)]
    #[tokio::test]
    #[ignore = "needs an interactive desktop session"]
    async fn streams_the_real_screen_over_loopback() {
        use core_crypto::verifier::{CapturingClientVerifier, PinnedServerVerifier};
        use core_crypto::{DeviceIdentity, PairSecret};
        use core_net::endpoint::{client_endpoint, server_endpoint};
        use core_net::pc_channel::{PcScreenReceiver, PcStreamMessage};
        use core_net::session::{HandshakeOptions, PeerProfile, Session};
        use core_proto::{Capability, DeviceCapabilities, DeviceKind, Tier};
        use std::time::Duration;

        fn profile(identity: DeviceIdentity, kind: DeviceKind, name: &str) -> Arc<PeerProfile> {
            let capabilities = DeviceCapabilities {
                mask: Capability::PcRemote as u64,
                tier: Tier::Base as i32,
                capabilities: vec![Capability::PcRemote as i32],
                max_video_dimension: 1920,
                max_video_fps: 30,
                max_file_streams: 1,
                max_datagram_payload: 1200,
            };
            Arc::new(PeerProfile::new(identity, name, kind, 0, "0.1.9", capabilities))
        }

        let desktop = profile(
            DeviceIdentity::generate("Desk").unwrap(),
            DeviceKind::Desktop,
            "Desk",
        );
        let phone = profile(
            DeviceIdentity::generate("Phone").unwrap(),
            DeviceKind::Android,
            "Phone",
        );
        let secret = PairSecret::generate();
        let desktop_endpoint = server_endpoint(
            &desktop.identity,
            Arc::new(CapturingClientVerifier::new(None)),
            "127.0.0.1:0".parse().unwrap(),
        )
        .unwrap();
        let address = desktop_endpoint.local_addr().unwrap();
        let phone_endpoint = client_endpoint(
            &phone.identity,
            Arc::new(PinnedServerVerifier::new(desktop.identity.fingerprint())),
            "127.0.0.1:0".parse().unwrap(),
        )
        .unwrap();
        let server = tokio::spawn({
            let endpoint = desktop_endpoint.clone();
            let profile = Arc::clone(&desktop);
            let secret = secret.clone();
            async move {
                let incoming = endpoint.accept().await.unwrap();
                let connection = incoming.await.unwrap();
                Session::accept(
                    connection,
                    profile,
                    HandshakeOptions::pairing_unpinned(secret),
                )
                .await
                .unwrap()
            }
        });
        let client = Session::connect(
            &phone_endpoint,
            address,
            Arc::clone(&phone),
            HandshakeOptions::pairing(desktop.identity.fingerprint(), secret),
        )
        .await
        .unwrap();
        let server = server.await.unwrap();

        let remote = PcRemote::new();
        let request = PcScreenRequest {
            stop: false,
            max_width: 640,
            quality: 50,
            max_fps: 5,
            ack_frames: true,
            caret: false,
        };
        // Keep the desktop session alive like the daemon does: dropping it
        // ends the control channel and closes the connection.
        let server = Arc::new(server);
        let response = prepare(&server, &request).await.unwrap().launch(&remote, &server);
        let status = response.status.clone().unwrap();
        assert_eq!(status.code, ErrorCode::Ok as i32, "{}", status.message);
        assert!(response.stream_width >= 2 && response.stream_height >= 2);
        assert!(response.stream_width.max(response.stream_height) <= 640);

        let mut receiver = tokio::time::timeout(
            Duration::from_secs(10),
            PcScreenReceiver::accept(&client.connection, response.stream_id),
        )
        .await
        .unwrap()
        .unwrap();
        let message = tokio::time::timeout(Duration::from_secs(15), receiver.next_message())
            .await
            .unwrap()
            .unwrap()
            .unwrap();
        match message {
            PcStreamMessage::Frame(frame) => {
                assert_eq!(u32::from(frame.width), response.stream_width);
                assert_eq!(u32::from(frame.height), response.stream_height);
                assert_eq!(&frame.jpeg[..2], &[0xFF, 0xD8]);
                assert_eq!(&frame.jpeg[frame.jpeg.len() - 2..], &[0xFF, 0xD9]);
                assert!(frame.jpeg.len() > 2_000, "tiny JPEG: {}", frame.jpeg.len());
                assert_eq!(frame.seq, 1);
            }
            other => panic!("expected a frame, got {other:?}"),
        }
        remote.stop();
        assert!(!remote.running.lock().unwrap().is_some());
    }
}
