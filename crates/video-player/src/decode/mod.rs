//! Video decode: the platform decoder trait, the NV12 frame type and the
//! late-drop ring that keeps the newest frames only.
//!
//! The phone sends Annex-B H.264/HEVC frames (`VIDEO_NAL`, ARCHITECTURE §7.2).
//! A decoder turns one access unit into one NV12 frame; the renderer uploads
//! the two planes to the GPU and converts them to RGB in a fragment shader.

use bytes::Bytes;
use core_proto::dataplane::{VideoCodec, VideoConfig};
use std::collections::VecDeque;
use thiserror::Error;

#[cfg(all(target_os = "linux", feature = "ffmpeg"))]
pub mod linux;
#[cfg(windows)]
pub mod windows;

/// Four-byte Annex-B start code.
pub const START_CODE: [u8; 4] = [0x00, 0x00, 0x00, 0x01];

/// One event from the video channel.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum VideoEvent {
    /// New encoder configuration; applies to every later frame.
    Config(VideoConfig),
    /// One encoded access unit.
    Frame(VideoFrame),
    /// The stream ended; the payload is the `VIDEO_EOS` reason flags.
    End(u32),
}

/// One encoded access unit from the phone.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VideoFrame {
    /// Encoder presentation timestamp in microseconds.
    pub pts_us: u64,
    /// `video_flags` bits from the data-plane header.
    pub flags: u32,
    /// Annex-B byte stream.
    pub data: Bytes,
    /// When the daemon read the frame from the network, for latency stats.
    pub received_at: std::time::Instant,
}

/// One decoded frame in NV12 layout.
///
/// `y` holds `height` rows of `y_stride` bytes; the first `width` bytes of each
/// row are visible. `uv` holds `height / 2` rows of `uv_stride` bytes with
/// interleaved U and V samples.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Nv12Frame {
    /// Visible width in pixels.
    pub width: u32,
    /// Visible height in pixels.
    pub height: u32,
    /// Luma plane.
    pub y: Vec<u8>,
    /// Luma row stride in bytes.
    pub y_stride: u32,
    /// Interleaved chroma plane.
    pub uv: Vec<u8>,
    /// Chroma row stride in bytes.
    pub uv_stride: u32,
}

impl Nv12Frame {
    /// Allocate a tightly packed frame.
    pub fn new(width: u32, height: u32) -> Self {
        let y_stride = width;
        let uv_stride = width;
        Self {
            width,
            height,
            y: vec![0; (y_stride as usize).saturating_mul(height as usize)],
            y_stride,
            uv: vec![0; (uv_stride as usize).saturating_mul((height / 2) as usize)],
            uv_stride,
        }
    }
}

/// One decoded frame with its timestamp.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DecodedFrame {
    /// Encoder presentation timestamp in microseconds.
    pub pts_us: u64,
    /// Decoded pixels.
    pub nv12: Nv12Frame,
}

/// Decoder failures. Every variant is a real runtime condition; none of them
/// is a placeholder.
#[derive(Debug, Error)]
pub enum DecodeError {
    /// This build has no decoder for the codec on this platform.
    #[error("no {0:?} decoder is available on this platform")]
    Unsupported(VideoCodec),
    /// `decode` ran before `configure`.
    #[error("decoder is not configured")]
    NotConfigured,
    /// The platform decoder rejected the stream.
    #[error("decoder rejected the stream: {0}")]
    Rejected(String),
    /// A platform API call failed.
    #[error("platform decoder error: {0}")]
    Platform(String),
    /// The decoder produced a frame smaller than its declared size.
    #[error("decoded frame is smaller than its declared size")]
    ShortFrame,
}

/// One platform decoder.
///
/// The trait is not `Send`: a decoder owns GPU/COM handles and lives on the
/// window thread only.
pub trait Decoder {
    /// Apply a `VIDEO_CONFIG` payload. Called once per session and again on
    /// every encoder reconfiguration.
    fn configure(&mut self, config: &VideoConfig) -> Result<(), DecodeError>;

    /// Decode one access unit. Returns `None` when the decoder needs more
    /// input before it can produce a frame.
    fn decode(&mut self, frame: &VideoFrame) -> Result<Option<DecodedFrame>, DecodeError>;

    /// Drain frames that are still buffered inside the decoder.
    fn flush(&mut self) -> Result<Vec<DecodedFrame>, DecodeError>;
}

/// Build the platform decoder: Media Foundation on Windows, ffmpeg on Linux.
pub fn create_decoder() -> Result<Box<dyn Decoder>, DecodeError> {
    #[cfg(windows)]
    {
        Ok(Box::new(windows::MfDecoder::new()?))
    }
    #[cfg(all(target_os = "linux", feature = "ffmpeg"))]
    {
        Ok(Box::new(linux::FfmpegDecoder::new()?))
    }
    #[cfg(all(target_os = "linux", not(feature = "ffmpeg")))]
    {
        Err(DecodeError::Platform(
            "Linux decode needs the `ffmpeg` feature and the FFmpeg development libraries"
                .to_owned(),
        ))
    }
    #[cfg(not(any(windows, target_os = "linux")))]
    {
        Err(DecodeError::Platform(
            "this operating system has no mirroring decoder".to_owned(),
        ))
    }
}

/// Prefix every length-prefixed CSD part with an Annex-B start code.
///
/// The phone sends SPS/PPS (H.264) or VPS/SPS/PPS (HEVC) as a length-prefixed
/// block in `VIDEO_CONFIG`; both platform decoders want start codes.
pub fn annex_b_csd(config: &VideoConfig) -> Result<Vec<u8>, DecodeError> {
    let parts = config
        .split_csd()
        .map_err(|error| DecodeError::Rejected(error.to_string()))?;
    let mut out = Vec::with_capacity(parts.iter().map(|part| part.len() + 4).sum());
    for part in parts {
        out.extend_from_slice(&START_CODE);
        out.extend_from_slice(part);
    }
    Ok(out)
}

/// A bounded ring of decoded frames.
///
/// The renderer only ever shows the newest frame, so a slow window must not
/// grow an unbounded queue. `push` drops the oldest frame when the ring is
/// full.
#[derive(Debug)]
pub struct FrameRing {
    capacity: usize,
    frames: VecDeque<DecodedFrame>,
}

impl FrameRing {
    /// Create a ring that keeps at most `capacity` frames (minimum 1).
    pub fn new(capacity: usize) -> Self {
        Self {
            capacity: capacity.max(1),
            frames: VecDeque::with_capacity(capacity.max(1)),
        }
    }

    /// Add a frame, dropping the oldest one when the ring is full.
    pub fn push(&mut self, frame: DecodedFrame) {
        while self.frames.len() >= self.capacity {
            self.frames.pop_front();
        }
        self.frames.push_back(frame);
    }

    /// The newest frame, if any.
    pub fn latest(&self) -> Option<&DecodedFrame> {
        self.frames.back()
    }

    /// Number of frames currently held.
    pub fn len(&self) -> usize {
        self.frames.len()
    }

    /// True when no frame is held.
    pub fn is_empty(&self) -> bool {
        self.frames.is_empty()
    }

    /// Drop every frame.
    pub fn clear(&mut self) {
        self.frames.clear();
    }
}

/// Late-drop filter for `pts_us` (ARCHITECTURE §7.2).
///
/// Frames arrive on an ordered QUIC stream, but a decoder can still emit an
/// older timestamp after a reconfiguration. The gate accepts strictly newer
/// timestamps only.
#[derive(Debug, Default)]
pub struct PtsGate {
    newest: Option<u64>,
}

impl PtsGate {
    /// Accept `pts_us` when it is newer than the newest accepted value.
    pub fn accept(&mut self, pts_us: u64) -> bool {
        match self.newest {
            Some(newest) if pts_us <= newest => false,
            _ => {
                self.newest = Some(pts_us);
                true
            }
        }
    }

    /// Forget the newest timestamp, for example after a new `VIDEO_CONFIG`.
    pub fn reset(&mut self) {
        self.newest = None;
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;
    use core_proto::dataplane::VideoCodec;

    fn frame(pts_us: u64) -> DecodedFrame {
        DecodedFrame {
            pts_us,
            nv12: Nv12Frame::new(4, 2),
        }
    }

    /// Five white 320x240 frames, written by ffmpeg with one access unit
    /// delimiter per frame and the parameter sets inside the first frame.
    #[cfg(any(windows, all(target_os = "linux", feature = "ffmpeg")))]
    #[test]
    fn the_platform_decoder_shows_a_real_stream() {
        const STREAM: &[u8] = include_bytes!("white-320x240.h264");
        const DELIMITER: [u8; 5] = [0, 0, 0, 1, 9];

        let mut starts: Vec<usize> = (0..STREAM.len())
            .filter(|at| STREAM[*at..].starts_with(&DELIMITER))
            .collect();
        assert_eq!(starts.len(), 5);
        starts.push(STREAM.len());

        let mut decoder = create_decoder().unwrap();
        decoder
            .configure(&VideoConfig {
                codec: VideoCodec::H264,
                profile_idc: 66,
                width: 320,
                height: 240,
                fps: 30,
                rotation_quarter_turns: 0,
                bitrate_kbps: 500,
                csd: Vec::new(),
            })
            .unwrap();
        let mut shown = Vec::new();
        for (index, range) in starts.windows(2).enumerate() {
            let frame = VideoFrame {
                pts_us: (index as u64 + 1) * 33_000,
                flags: 0,
                data: Bytes::from_static(&STREAM[range[0]..range[1]]),
                received_at: std::time::Instant::now(),
            };
            shown.extend(decoder.decode(&frame).unwrap());
        }
        shown.extend(decoder.flush().unwrap());

        let last = shown.last().unwrap();
        assert_eq!((last.nv12.width, last.nv12.height), (320, 240));
        // Limited range: white is 235 with neutral colour.
        assert!(last.nv12.y[320 * 100 + 160] > 225);
        assert!(last.nv12.uv[160].abs_diff(128) < 4);
        // The window drops a frame that is not newer than the last one.
        let mut gate = PtsGate::default();
        assert!(shown.iter().all(|frame| gate.accept(frame.pts_us)));
    }

    #[test]
    fn ring_keeps_the_newest_frames() {
        let mut ring = FrameRing::new(2);
        ring.push(frame(1));
        ring.push(frame(2));
        ring.push(frame(3));
        assert_eq!(ring.len(), 2);
        assert_eq!(ring.latest().map(|f| f.pts_us), Some(3));
    }

    #[test]
    fn ring_capacity_is_at_least_one() {
        let mut ring = FrameRing::new(0);
        ring.push(frame(7));
        assert_eq!(ring.len(), 1);
        assert!(!ring.is_empty());
        ring.clear();
        assert!(ring.is_empty());
    }

    #[test]
    fn pts_gate_drops_late_frames() {
        let mut gate = PtsGate::default();
        assert!(gate.accept(10));
        assert!(!gate.accept(10));
        assert!(!gate.accept(9));
        assert!(gate.accept(11));
        gate.reset();
        assert!(gate.accept(1));
    }

    #[test]
    fn csd_gets_start_codes() {
        let config = VideoConfig {
            codec: VideoCodec::H264,
            profile_idc: 100,
            width: 1920,
            height: 1080,
            fps: 60,
            rotation_quarter_turns: 0,
            bitrate_kbps: 12_000,
            csd: VideoConfig::h264_csd(&[0x67, 0x42], &[0x68, 0xCE]).unwrap(),
        };
        let annex_b = annex_b_csd(&config).unwrap();
        assert_eq!(
            annex_b,
            vec![0, 0, 0, 1, 0x67, 0x42, 0, 0, 0, 1, 0x68, 0xCE]
        );
    }

    #[test]
    fn nv12_plane_sizes_match_the_layout() {
        let frame = Nv12Frame::new(6, 4);
        assert_eq!(frame.y.len(), 24);
        assert_eq!(frame.uv.len(), 12);
        assert_eq!(frame.y_stride, 6);
        assert_eq!(frame.uv_stride, 6);
    }
}
