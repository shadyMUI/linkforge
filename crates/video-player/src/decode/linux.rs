//! Linux H.264/HEVC decode through FFmpeg.
//!
//! This module is built only with the `ffmpeg` feature, because it needs the
//! FFmpeg development libraries at build time. FFmpeg picks the hardware
//! path (VAAPI or Vulkan Video) when the device is available and falls back
//! to software decode otherwise. The output is converted to NV12, which is
//! the format the wgpu renderer uploads.

use super::{annex_b_csd, DecodeError, DecodedFrame, Decoder, Nv12Frame, VideoFrame};
use core_proto::dataplane::{video_flags, VideoCodec, VideoConfig};
use ffmpeg_next as ffmpeg;
use ffmpeg::util::format::pixel::Pixel;
use ffmpeg::software::scaling::{context::Context as Scaler, flag::Flags};
use ffmpeg::util::frame::video::Video as FfmpegFrame;

/// FFmpeg decoder.
pub struct FfmpegDecoder {
    decoder: ffmpeg::decoder::Video,
    scaler: Option<Scaler>,
    width: u32,
    height: u32,
    configured: bool,
    pending_csd: Vec<u8>,
    sent_csd: bool,
}

impl std::fmt::Debug for FfmpegDecoder {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("FfmpegDecoder")
            .field("width", &self.width)
            .field("height", &self.height)
            .field("configured", &self.configured)
            .finish_non_exhaustive()
    }
}

impl FfmpegDecoder {
    /// Open the FFmpeg H.264 decoder.
    pub fn new() -> Result<Self, DecodeError> {
        ffmpeg::init().map_err(platform)?;
        let codec = ffmpeg::codec::decoder::find(ffmpeg::codec::Id::H264)
            .ok_or(DecodeError::Unsupported(VideoCodec::H264))?;
        let mut context = ffmpeg::codec::context::Context::new_with_codec(codec);
        // Show every picture as soon as it is complete.
        context.set_flags(ffmpeg::codec::flag::Flags::LOW_DELAY);
        let decoder = context
            .decoder()
            .video()
            .map_err(platform)?;
        Ok(Self {
            decoder,
            scaler: None,
            width: 0,
            height: 0,
            configured: false,
            pending_csd: Vec::new(),
            sent_csd: false,
        })
    }

    /// The converter for pictures like `decoded`; a rotated phone changes their
    /// size in the middle of a session.
    fn scaler_for(&mut self, decoded: &FfmpegFrame) -> Result<&mut Scaler, DecodeError> {
        let (format, width, height) = (decoded.format(), decoded.width(), decoded.height());
        let fits = self.scaler.as_ref().is_some_and(|scaler| {
            let input = scaler.input();
            (input.format, input.width, input.height) == (format, width, height)
        });
        if !fits {
            self.scaler = Some(
                Scaler::get(
                    format,
                    width,
                    height,
                    Pixel::NV12,
                    width,
                    height,
                    Flags::BILINEAR,
                )
                .map_err(platform)?,
            );
        }
        self.scaler
            .as_mut()
            .ok_or_else(|| DecodeError::Platform("no NV12 scaler".to_owned()))
    }

    fn receive(&mut self) -> Result<Option<DecodedFrame>, DecodeError> {
        let mut latest = None;
        loop {
            let mut decoded = FfmpegFrame::empty();
            match self.decoder.receive_frame(&mut decoded) {
                Ok(()) => {
                    let frame = self.convert(&decoded)?;
                    latest = Some(frame);
                }
                Err(ffmpeg::Error::Other {
                    errno: ffmpeg::util::error::EAGAIN,
                }) => break,
                Err(ffmpeg::Error::Eof) => break,
                Err(error) => return Err(platform(error)),
            }
        }
        Ok(latest)
    }

    fn convert(&mut self, decoded: &FfmpegFrame) -> Result<DecodedFrame, DecodeError> {
        let pts_us = decoded
            .pts()
            .and_then(|pts| u64::try_from(pts).ok())
            .unwrap_or(0);
        let width = decoded.width();
        let height = decoded.height();
        if width == 0 || height == 0 {
            return Err(DecodeError::ShortFrame);
        }
        let mut frame = Nv12Frame::new(width, height);
        if decoded.format() == Pixel::NV12 {
            copy_plane(
                decoded,
                0,
                &mut frame.y,
                frame.y_stride as usize,
                width,
                height,
            );
            copy_plane(
                decoded,
                1,
                &mut frame.uv,
                frame.uv_stride as usize,
                width,
                height / 2,
            );
        } else {
            let mut converted = FfmpegFrame::empty();
            self.scaler_for(decoded)?
                .run(decoded, &mut converted)
                .map_err(platform)?;
            copy_plane(
                &converted,
                0,
                &mut frame.y,
                frame.y_stride as usize,
                width,
                height,
            );
            copy_plane(
                &converted,
                1,
                &mut frame.uv,
                frame.uv_stride as usize,
                width,
                height / 2,
            );
        }
        Ok(DecodedFrame {
            pts_us,
            nv12: frame,
        })
    }
}

fn copy_plane(
    source: &FfmpegFrame,
    plane: usize,
    destination: &mut [u8],
    destination_stride: usize,
    width: u32,
    height: u32,
) {
    let source_stride = source.stride(plane);
    let data = source.data(plane);
    let row_bytes = width as usize;
    for row in 0..height as usize {
        let source_start = row * source_stride;
        let destination_start = row * destination_stride;
        if source_start + row_bytes > data.len()
            || destination_start + row_bytes > destination.len()
        {
            break;
        }
        destination[destination_start..destination_start + row_bytes]
            .copy_from_slice(&data[source_start..source_start + row_bytes]);
    }
}

impl Decoder for FfmpegDecoder {
    fn configure(&mut self, config: &VideoConfig) -> Result<(), DecodeError> {
        if config.codec != VideoCodec::H264 {
            return Err(DecodeError::Unsupported(config.codec));
        }
        self.width = u32::from(config.width);
        self.height = u32::from(config.height);
        self.pending_csd = annex_b_csd(config)?;
        self.sent_csd = false;
        self.scaler = None;
        self.configured = true;
        Ok(())
    }

    fn decode(&mut self, frame: &VideoFrame) -> Result<Option<DecodedFrame>, DecodeError> {
        if !self.configured {
            return Err(DecodeError::NotConfigured);
        }
        let mut data = frame.data.to_vec();
        let contains_csd = frame.flags & video_flags::CONTAINS_CSD != 0;
        if !self.sent_csd && !contains_csd && !self.pending_csd.is_empty() {
            let mut joined = Vec::with_capacity(self.pending_csd.len() + data.len());
            joined.extend_from_slice(&self.pending_csd);
            joined.extend_from_slice(&data);
            data = joined;
            self.sent_csd = true;
        }
        if contains_csd {
            self.sent_csd = true;
        }
        let mut packet = ffmpeg::packet::Packet::copy(&data);
        // The window drops pictures that are not newer than the last one.
        packet.set_pts(i64::try_from(frame.pts_us).ok());
        let mut pending = self.receive()?;
        if let Err(error) = self.decoder.send_packet(&packet) {
            if !matches!(
                error,
                ffmpeg::Error::Other {
                    errno: ffmpeg::util::error::EAGAIN
                }
            ) {
                return Err(platform(error));
            }
            if let Some(newer) = self.receive()? {
                pending = Some(newer);
            }
            self.decoder.send_packet(&packet).map_err(platform)?;
        }
        if let Some(newer) = self.receive()? {
            pending = Some(newer);
        }
        Ok(pending)
    }

    fn flush(&mut self) -> Result<Vec<DecodedFrame>, DecodeError> {
        if !self.configured {
            return Ok(Vec::new());
        }
        let _ = self.decoder.send_eof();
        Ok(self.receive()?.into_iter().collect())
    }
}

fn platform(error: ffmpeg::Error) -> DecodeError {
    DecodeError::Platform(error.to_string())
}
