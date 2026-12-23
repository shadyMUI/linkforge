//! Phone side of the phone-controlled PC.
//!
//! The phone asks the desktop for its screen with `PcScreenRequest`. The
//! desktop answers with `PcScreenResponse` and opens a uni-stream of JPEG
//! pictures (`core_net::pc_channel`). A background task keeps only the newest
//! picture and confirms each one with `PcScreenAck`, so that the desktop does not
//! send faster than the link. Kotlin takes it with `next_pc_frame`. Mouse and keyboard input go
//! back as `PcInput` envelopes.

use core_net::pc_channel::{PcFrame, PcScreenReceiver, PcStreamMessage};
use core_net::Session;
use core_proto::{
    envelope, Envelope, ErrorCode, PcInput, PcInputKind, PcModifier, PcScreenAck, PcScreenRequest,
};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;
use tokio::sync::watch;
use tokio::task::JoinHandle;

use crate::LinkError;

/// How long the desktop may take to open the screen stream.
const ACCEPT_TIMEOUT: Duration = Duration::from_secs(15);

/// How long the desktop may take to answer the start or stop request.
const REPLY_TIMEOUT: Duration = Duration::from_secs(20);

/// Longest text typed in one message.
const MAX_TEXT_BYTES: usize = 4096;

/// The desktop screen as shown on the phone.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct PcScreenInfo {
    /// Desktop screen width in pixels.
    pub width: u32,
    /// Desktop screen height in pixels.
    pub height: u32,
    /// Width of the pictures sent over the stream.
    pub stream_width: u32,
    /// Height of the pictures sent over the stream.
    pub stream_height: u32,
    /// Frame-rate ceiling promised by the desktop.
    pub max_fps: u32,
    /// Number of the stream; `PcCaret` events carry the same one.
    pub stream_id: u32,
    /// The desktop reports where its text cursor is.
    pub caret: bool,
}

/// One JPEG picture of the desktop screen.
#[derive(Debug, Clone, uniffi::Record)]
pub struct PcScreenFrame {
    /// Increments with every new picture.
    pub seq: u32,
    /// Width of the picture in pixels.
    pub width: u32,
    /// Height of the picture in pixels.
    pub height: u32,
    /// JPEG bytes.
    pub jpeg: Vec<u8>,
}

/// Shared slots between the stream reader task and `next_pc_frame`.
#[derive(Clone)]
pub(crate) struct PcStream {
    latest: Arc<Mutex<Option<PcFrame>>>,
    ended: Arc<AtomicBool>,
    changed: watch::Sender<u64>,
}

impl std::fmt::Debug for PcStream {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("PcStream")
            .field("ended", &self.ended.load(Ordering::Relaxed))
            .finish_non_exhaustive()
    }
}

impl PcStream {
    /// Newest picture not yet taken, or `None` after `timeout_ms`.
    ///
    /// `Err(Closed)` means the desktop ended the stream.
    pub(crate) async fn wait_frame(&self, timeout_ms: u32) -> Result<Option<PcScreenFrame>, LinkError> {
        // Subscribe before looking at the slots, so a picture stored in
        // between still wakes the wait below.
        let mut changed = self.changed.subscribe();
        let duration = Duration::from_millis(u64::from(timeout_ms.max(1)));
        let deadline = tokio::time::Instant::now() + duration;
        loop {
            if let Some(frame) = self.latest.lock().ok().and_then(|mut slot| slot.take()) {
                return Ok(Some(PcScreenFrame {
                    seq: frame.seq,
                    width: u32::from(frame.width),
                    height: u32::from(frame.height),
                    jpeg: frame.jpeg,
                }));
            }
            if self.ended.load(Ordering::Relaxed) {
                return Err(LinkError::Closed);
            }
            let remaining = deadline.saturating_duration_since(tokio::time::Instant::now());
            if remaining.is_zero() {
                return Ok(None);
            }
            match tokio::time::timeout(remaining, changed.changed()).await {
                Ok(Ok(())) => {}
                Ok(Err(_)) => return Err(LinkError::Closed),
                Err(_) => return Ok(None),
            }
        }
    }
}

/// One running screen stream: the shared slots and its reader task.
pub(crate) struct PcReceiver {
    stream: PcStream,
    task: JoinHandle<()>,
}

impl std::fmt::Debug for PcReceiver {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("PcReceiver")
            .field("stream", &self.stream)
            .finish_non_exhaustive()
    }
}

impl Drop for PcReceiver {
    fn drop(&mut self) {
        self.task.abort();
    }
}

/// Ask the desktop to stream its screen. Replaces any earlier stream.
pub(crate) async fn start(
    session: &Arc<Session>,
    slot: &Mutex<Option<PcReceiver>>,
    max_width: u32,
    quality: u32,
    max_fps: u32,
    caret: bool,
) -> Result<PcScreenInfo, LinkError> {
    if let Ok(mut current) = slot.lock() {
        current.take();
    }
    let request = Envelope {
        msg_id: 0,
        reply_to: 0,
        status: None,
        body: Some(envelope::Body::PcScreenRequest(PcScreenRequest {
            stop: false,
            max_width,
            quality,
            max_fps,
            ack_frames: true,
            caret,
        })),
    };
    let reply = session
        .control
        .request_with_timeout(request, REPLY_TIMEOUT)
        .await
        .map_err(LinkError::from)?;
    let response = match reply.body {
        Some(envelope::Body::PcScreenResponse(response)) => response,
        _ => {
            return Err(LinkError::Transport(
                "the desktop sent an unexpected PC screen reply".into(),
            ))
        }
    };
    if let Some(status) = response.status {
        if status.code != ErrorCode::Ok as i32 {
            let message = if status.message.is_empty() {
                "The PC cannot share its screen.".to_owned()
            } else {
                status.message
            };
            return Err(LinkError::Transport(message));
        }
    }
    if response.stream_width == 0 || response.stream_height == 0 {
        return Err(LinkError::Transport(
            "The PC sent an empty screen stream.".into(),
        ));
    }

    let stream = PcStream {
        latest: Arc::new(Mutex::new(None)),
        ended: Arc::new(AtomicBool::new(false)),
        changed: watch::channel(0u64).0,
    };
    let connection = session.connection.clone();
    let stream_id = response.stream_id;
    let reader = stream.clone();
    let confirm = response.ack_frames.then(|| Arc::downgrade(session));
    let task = tokio::spawn(async move {
        let mut version = 0u64;
        let accepted = tokio::time::timeout(ACCEPT_TIMEOUT, PcScreenReceiver::accept(&connection, stream_id)).await;
        let mut receiver = match accepted {
            Ok(Ok(receiver)) => receiver,
            _ => {
                reader.ended.store(true, Ordering::Relaxed);
                let _ = reader.changed.send(version.wrapping_add(1));
                return;
            }
        };
        loop {
            match receiver.next_message().await {
                Ok(Some(PcStreamMessage::Frame(frame))) => {
                    let seq = frame.seq;
                    if let Ok(mut latest) = reader.latest.lock() {
                        *latest = Some(frame);
                    }
                    version = version.wrapping_add(1);
                    let _ = reader.changed.send(version);
                    if let Some(session) = confirm.as_ref().and_then(std::sync::Weak::upgrade) {
                        let _ = session.control.send(confirmation(stream_id, seq)).await;
                    }
                }
                Ok(Some(PcStreamMessage::End { .. })) | Ok(None) => break,
                Err(_) => break,
            }
        }
        reader.ended.store(true, Ordering::Relaxed);
        let _ = reader.changed.send(version.wrapping_add(1));
    });
    if let Ok(mut current) = slot.lock() {
        *current = Some(PcReceiver { stream, task });
    }
    Ok(PcScreenInfo {
        width: response.width,
        height: response.height,
        stream_width: response.stream_width,
        stream_height: response.stream_height,
        max_fps: response.max_fps,
        stream_id: response.stream_id,
        caret: response.caret,
    })
}

/// Tell the desktop that a picture arrived.
fn confirmation(stream_id: u32, seq: u32) -> Envelope {
    Envelope {
        msg_id: 0,
        reply_to: 0,
        status: None,
        body: Some(envelope::Body::PcScreenAck(PcScreenAck { stream_id, seq })),
    }
}

/// Take the stream out and ask the desktop to stop sending.
pub(crate) async fn stop(session: &Arc<Session>, slot: &Mutex<Option<PcReceiver>>) -> Result<(), LinkError> {
    if let Ok(mut current) = slot.lock() {
        current.take();
    }
    let request = Envelope {
        msg_id: 0,
        reply_to: 0,
        status: None,
        body: Some(envelope::Body::PcScreenRequest(PcScreenRequest {
            stop: true,
            ..Default::default()
        })),
    };
    let _ = session
        .control
        .request_with_timeout(request, Duration::from_secs(5))
        .await;
    Ok(())
}

/// Copy a receiver handle out of the slot without holding the lock across an
/// await.
pub(crate) fn stream_of(slot: &Mutex<Option<PcReceiver>>) -> Option<PcStream> {
    slot.lock().ok().and_then(|current| current.as_ref().map(|receiver| receiver.stream.clone()))
}

fn send(input: PcInput) -> Envelope {
    Envelope {
        msg_id: 0,
        reply_to: 0,
        status: None,
        body: Some(envelope::Body::PcInput(input)),
    }
}

pub(crate) async fn pointer_move(session: &Arc<Session>, x: f32, y: f32) -> Result<(), LinkError> {
    let envelope = send(PcInput {
        kind: PcInputKind::PointerMove as i32,
        x,
        y,
        ..Default::default()
    });
    session.control.send(envelope).await.map_err(LinkError::from)
}

pub(crate) async fn pointer_button(
    session: &Arc<Session>,
    x: f32,
    y: f32,
    button: u32,
    down: bool,
    tap: u32,
) -> Result<(), LinkError> {
    let envelope = send(PcInput {
        kind: PcInputKind::PointerButton as i32,
        x,
        y,
        button: button.clamp(1, 3),
        down,
        tap,
        ..Default::default()
    });
    session.control.send(envelope).await.map_err(LinkError::from)
}

pub(crate) async fn wheel(
    session: &Arc<Session>,
    x: f32,
    y: f32,
    wheel: f32,
) -> Result<(), LinkError> {
    let envelope = send(PcInput {
        kind: PcInputKind::PointerWheel as i32,
        x,
        y,
        wheel: wheel.clamp(-50.0, 50.0),
        ..Default::default()
    });
    session.control.send(envelope).await.map_err(LinkError::from)
}

pub(crate) async fn key(
    session: &Arc<Session>,
    key: String,
    down: bool,
    modifiers: u32,
) -> Result<(), LinkError> {
    let key = key.trim().to_owned();
    if key.is_empty() || key.len() > 32 {
        return Err(LinkError::InvalidArgument("key name is not valid".into()));
    }
    let allowed = PcModifier::Ctrl as u32
        | PcModifier::Shift as u32
        | PcModifier::Alt as u32
        | PcModifier::Win as u32;
    let envelope = send(PcInput {
        kind: PcInputKind::Key as i32,
        key,
        down,
        modifiers: modifiers & allowed,
        ..Default::default()
    });
    session.control.send(envelope).await.map_err(LinkError::from)
}

pub(crate) async fn text(session: &Arc<Session>, text: String) -> Result<(), LinkError> {
    if text.len() > MAX_TEXT_BYTES {
        return Err(LinkError::InvalidArgument("text is too large".into()));
    }
    if text.is_empty() {
        return Ok(());
    }
    let envelope = send(PcInput {
        kind: PcInputKind::Text as i32,
        text,
        ..Default::default()
    });
    session.control.send(envelope).await.map_err(LinkError::from)
}

pub(crate) async fn shortcut(session: &Arc<Session>, combo: String) -> Result<(), LinkError> {
    let combo = combo.trim().to_owned();
    if combo.is_empty() || combo.len() > 64 {
        return Err(LinkError::InvalidArgument("shortcut is not valid".into()));
    }
    let envelope = send(PcInput {
        kind: PcInputKind::Shortcut as i32,
        combo,
        ..Default::default()
    });
    session.control.send(envelope).await.map_err(LinkError::from)
}
