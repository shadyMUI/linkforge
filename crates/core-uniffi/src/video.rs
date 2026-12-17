//! Base Mode screen mirroring: the phone side of a display session.
//!
//! Kotlin captures the screen with MediaProjection and encodes it with
//! MediaCodec. It answers the desktop's `DisplaySessionRequest` with
//! [`crate::SessionHandle::reply_display`], opens a [`VideoStream`] with the
//! encoder's codec configuration, and pushes every encoded access unit into
//! it. A writer task on the shared runtime moves the frames to the QUIC video
//! uni-stream, so the encoder thread never blocks on the network.

use core_net::video_channel::VideoSender;
use core_proto::dataplane::{video_flags, VideoCodec, VideoConfig};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use tokio::sync::mpsc;

use crate::LinkError;

/// Frames queued between the encoder thread and the network writer.
///
/// About 130 ms at 60 fps. A full queue means the link is slower than the
/// encoder; dropping and asking for a keyframe keeps latency low.
const FRAME_QUEUE: usize = 8;

/// A display session request from the desktop.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct DisplayRequest {
    /// Package to show on a virtual display; empty for the full screen.
    pub app_package: String,
    /// Requested width in pixels; 0 lets the phone choose.
    pub width: u32,
    /// Requested height in pixels; 0 lets the phone choose.
    pub height: u32,
    /// Requested density; 0 lets the phone choose.
    pub dpi: u32,
    /// Frame-rate ceiling.
    pub max_fps: u32,
    /// `h264` or `hevc`.
    pub codec: String,
    /// Target bitrate in kbit/s.
    pub bitrate_kbps: u32,
    /// The desktop prefers the Pro path when it is available.
    pub prefer_prompt_free: bool,
    /// Pro only: token for the UID 2000 shell socket.
    pub shell_token: String,
}

/// The phone's answer to a [`DisplayRequest`].
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct DisplayReply {
    /// New display session id.
    pub session_id: String,
    /// Encoded width in pixels.
    pub width: u32,
    /// Encoded height in pixels.
    pub height: u32,
    /// Frame-rate ceiling the encoder uses.
    pub fps: u32,
    /// `None` on success; otherwise the reason shown on the desktop.
    pub error: Option<String>,
}

/// One second of phone-side mirror measurements.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct EncoderStatsReport {
    /// Display session id.
    pub session_id: String,
    /// Frames sent in the last second.
    pub fps: u32,
    /// Encoded bitrate in kbit/s.
    pub bitrate_kbps: u32,
    /// Frames dropped because the link was slower than the encoder.
    pub dropped_frames: u32,
    /// Mean time from screen composition to encoded output, in ms.
    pub encode_latency_ms: u32,
}

/// Encoder settings sent once as `VIDEO_CONFIG`.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct VideoStreamConfig {
    /// Encoded width in pixels.
    pub width: u32,
    /// Encoded height in pixels.
    pub height: u32,
    /// Frame-rate ceiling.
    pub fps: u32,
    /// Display rotation divided by 90 (0..=3).
    pub rotation_quarter_turns: u32,
    /// Target bitrate in kbit/s.
    pub bitrate_kbps: u32,
    /// MediaCodec `BUFFER_FLAG_CODEC_CONFIG` bytes: Annex-B SPS and PPS.
    pub csd_annex_b: Vec<u8>,
}

/// One item for the network writer, in stream order.
enum Queued {
    Frame {
        pts_us: u64,
        flags: u32,
        data: Vec<u8>,
    },
    /// New encoder settings after a rotation; the next frame is a keyframe.
    Config(VideoConfig),
}

/// Encoded video on its way to the desktop.
#[derive(uniffi::Object)]
pub struct VideoStream {
    queue: Mutex<Option<mpsc::Sender<Queued>>>,
    open: Arc<AtomicBool>,
    waiting_for_keyframe: AtomicBool,
    /// When true every frame carries `VIDEO_NAL` flag `SCREEN_OFF`.
    screen_off: Arc<AtomicBool>,
}

impl std::fmt::Debug for VideoStream {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("VideoStream")
            .field("open", &self.open.load(Ordering::Relaxed))
            .finish_non_exhaustive()
    }
}

#[uniffi::export]
impl VideoStream {
    /// Queue one encoded access unit without blocking.
    ///
    /// Returns `false` when the frame was dropped. The caller must then ask the
    /// encoder for a sync frame: frames after a gap are dropped until the next
    /// keyframe, because the desktop cannot decode them.
    pub fn push_frame(&self, pts_us: u64, keyframe: bool, data: Vec<u8>) -> bool {
        if !keyframe && self.waiting_for_keyframe.load(Ordering::Relaxed) {
            return false;
        }
        let Ok(slot) = self.queue.lock() else {
            return false;
        };
        let Some(queue) = slot.as_ref() else {
            return false;
        };
        let flags = if keyframe { video_flags::KEYFRAME } else { 0 };
        match queue.try_send(Queued::Frame {
            pts_us,
            flags,
            data,
        }) {
            Ok(()) => {
                if keyframe {
                    self.waiting_for_keyframe.store(false, Ordering::Relaxed);
                }
                true
            }
            Err(_) => {
                self.waiting_for_keyframe.store(true, Ordering::Relaxed);
                false
            }
        }
    }

    /// Send new encoder settings, for example after the screen rotated.
    ///
    /// Waits for queue space instead of dropping: the desktop cannot decode
    /// the new frames without it. Frames are dropped until the next keyframe.
    pub async fn reconfigure(&self, config: VideoStreamConfig) -> Result<(), LinkError> {
        let wire = wire_config(&config)?;
        let queue = self
            .queue
            .lock()
            .map_err(|_| LinkError::Closed)?
            .clone()
            .ok_or(LinkError::Closed)?;
        self.waiting_for_keyframe.store(true, Ordering::Relaxed);
        queue
            .send(Queued::Config(wire))
            .await
            .map_err(|_| LinkError::Closed)
    }

    /// Mark the frames as sent while the phone display is off.
    ///
    /// The desktop dims the picture and keeps the window controls usable.
    pub fn set_screen_off(&self, off: bool) {
        self.screen_off.store(off, Ordering::Relaxed);
    }

    /// False once the desktop closed the stream or [`Self::finish`] ran.
    #[must_use]
    pub fn is_open(&self) -> bool {
        self.open.load(Ordering::Relaxed)
    }

    /// End the stream. The writer sends `VIDEO_EOS` after the queued frames.
    pub fn finish(&self) {
        if let Ok(mut slot) = self.queue.lock() {
            slot.take();
        }
    }
}

/// Open the uni-stream, send `VIDEO_CONFIG`, and start the writer task.
pub(crate) async fn open(
    connection: &quinn::Connection,
    config: VideoStreamConfig,
) -> Result<Arc<VideoStream>, LinkError> {
    let wire = wire_config(&config)?;
    let mut sender = VideoSender::open(connection)
        .await
        .map_err(LinkError::from)?;
    sender.send_config(&wire).await.map_err(LinkError::from)?;

    let (queue, mut frames) = mpsc::channel::<Queued>(FRAME_QUEUE);
    let open = Arc::new(AtomicBool::new(true));
    let writer_open = Arc::clone(&open);
    let screen_off = Arc::new(AtomicBool::new(false));
    let writer_screen_off = Arc::clone(&screen_off);
    tokio::spawn(async move {
        let mut failed = false;
        while let Some(item) = frames.recv().await {
            let sent = match item {
                Queued::Frame {
                    pts_us,
                    mut flags,
                    data,
                } => {
                    if writer_screen_off.load(Ordering::Relaxed) {
                        flags |= video_flags::SCREEN_OFF;
                    }
                    sender.send_frame(pts_us, flags, &data).await
                }
                Queued::Config(config) => sender.send_config(&config).await,
            };
            if let Err(error) = sent {
                tracing::info!(%error, "video stream closed by the desktop");
                failed = true;
                break;
            }
        }
        writer_open.store(false, Ordering::Relaxed);
        if !failed {
            let _ = sender.finish(0).await;
        }
    });

    Ok(Arc::new(VideoStream {
        queue: Mutex::new(Some(queue)),
        open,
        // The first frame after the config must be a keyframe.
        waiting_for_keyframe: AtomicBool::new(true),
        screen_off,
    }))
}

fn wire_config(config: &VideoStreamConfig) -> Result<VideoConfig, LinkError> {
    let nals = split_annex_b(&config.csd_annex_b);
    let sps = nals
        .iter()
        .find(|nal| nal.first().map(|byte| byte & 0x1F) == Some(7))
        .ok_or_else(|| LinkError::InvalidArgument("codec config has no SPS".into()))?;
    let pps = nals
        .iter()
        .find(|nal| nal.first().map(|byte| byte & 0x1F) == Some(8))
        .ok_or_else(|| LinkError::InvalidArgument("codec config has no PPS".into()))?;
    let csd = VideoConfig::h264_csd(sps, pps)
        .map_err(|error| LinkError::InvalidArgument(error.to_string()))?;
    let narrow = |value: u32, field: &str| {
        u16::try_from(value).map_err(|_| LinkError::InvalidArgument(format!("{field} too large")))
    };
    Ok(VideoConfig {
        codec: VideoCodec::H264,
        profile_idc: sps.get(1).copied().unwrap_or(0),
        width: narrow(config.width, "width")?,
        height: narrow(config.height, "height")?,
        fps: u8::try_from(config.fps.min(u32::from(u8::MAX))).unwrap_or(u8::MAX),
        rotation_quarter_turns: u8::try_from(config.rotation_quarter_turns % 4).unwrap_or(0),
        bitrate_kbps: config.bitrate_kbps,
        csd,
    })
}

/// Split an Annex-B byte stream into NAL units without start codes.
fn split_annex_b(bytes: &[u8]) -> Vec<&[u8]> {
    let mut starts = Vec::new();
    let mut index = 0;
    while index + 3 <= bytes.len() {
        if bytes[index] == 0 && bytes[index + 1] == 0 && bytes[index + 2] == 1 {
            starts.push(index + 3);
            index += 3;
        } else {
            index += 1;
        }
    }
    let mut nals = Vec::with_capacity(starts.len());
    for (position, &start) in starts.iter().enumerate() {
        let mut end = starts
            .get(position + 1)
            .map_or(bytes.len(), |next| next - 3);
        // A four-byte start code leaves one extra zero before the next NAL.
        while end > start && bytes[end - 1] == 0 && starts.get(position + 1).is_some() {
            end -= 1;
        }
        if end > start {
            nals.push(&bytes[start..end]);
        }
    }
    nals
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn splits_three_and_four_byte_start_codes() {
        let stream = [0, 0, 0, 1, 0x67, 0x42, 0x0A, 0, 0, 0, 1, 0x68, 0xCE];
        let nals = split_annex_b(&stream);
        assert_eq!(nals, vec![&[0x67, 0x42, 0x0A][..], &[0x68, 0xCE][..]]);
    }

    #[test]
    fn builds_wire_config_from_media_codec_csd() {
        let config = VideoStreamConfig {
            width: 864,
            height: 1920,
            fps: 60,
            rotation_quarter_turns: 0,
            bitrate_kbps: 8_000,
            csd_annex_b: vec![0, 0, 0, 1, 0x67, 0x64, 0x00, 0x2A, 0, 0, 0, 1, 0x68, 0xEE],
        };
        let wire = wire_config(&config).unwrap();
        assert_eq!(wire.profile_idc, 0x64);
        assert_eq!((wire.width, wire.height, wire.fps), (864, 1920, 60));
        let parts = wire.split_csd().unwrap();
        assert_eq!(
            parts,
            vec![&[0x67, 0x64, 0x00, 0x2A][..], &[0x68, 0xEE][..]]
        );
    }

    #[test]
    fn rejects_config_without_pps() {
        let config = VideoStreamConfig {
            width: 720,
            height: 1280,
            fps: 30,
            rotation_quarter_turns: 0,
            bitrate_kbps: 4_000,
            csd_annex_b: vec![0, 0, 0, 1, 0x67, 0x42],
        };
        assert!(wire_config(&config).is_err());
    }
}
