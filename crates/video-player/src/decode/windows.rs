//! Windows H.264 decode through Media Foundation.
//!
//! The decoder is the inbox `CLSID_CMSH264DecoderMFT` transform. It accepts an
//! Annex-B byte stream and produces NV12 frames. The transform runs on the
//! window thread; Media Foundation starts with the decoder and shuts down when
//! the decoder is dropped.

use super::{annex_b_csd, DecodeError, DecodedFrame, Decoder, Nv12Frame, VideoFrame};
use core_proto::dataplane::{video_flags, VideoCodec, VideoConfig};
use std::mem::ManuallyDrop;
use std::ptr;
use windows::core::{Interface, GUID};
use windows::Win32::Media::MediaFoundation::{
    IMF2DBuffer, IMFMediaType, IMFSample, IMFTransform, MFCreate2DMediaBuffer, MFCreateMediaType,
    MFCreateMemoryBuffer, MFCreateSample, MFMediaType_Video, MFShutdown, MFStartup,
    MFVideoFormat_H264, MFVideoFormat_NV12, MFVideoInterlace_Progressive, MFSTARTUP_FULL,
    MFT_OUTPUT_DATA_BUFFER, MFT_OUTPUT_STREAM_PROVIDES_SAMPLES, MF_E_TRANSFORM_NEED_MORE_INPUT,
    MF_E_TRANSFORM_STREAM_CHANGE, MF_MT_FRAME_RATE, MF_MT_FRAME_SIZE, MF_MT_INTERLACE_MODE,
    MF_MT_MAJOR_TYPE, MF_MT_MPEG2_PROFILE, MF_MT_MPEG_SEQUENCE_HEADER, MF_MT_SUBTYPE, MF_VERSION,
};
use windows::Win32::System::Com::{
    CoCreateInstance, CoInitializeEx, CoUninitialize, CLSCTX_INPROC_SERVER, COINIT_MULTITHREADED,
};

/// `CLSID_CMSH264DecoderMFT` — the inbox H.264 decoder.
const CLSID_CMSH264_DECODER: GUID = GUID::from_u128(0x62ce7e72_4c71_4d20_b15d_452831a87d9d);

/// `MF_LOW_LATENCY` (`mfapi.h`).
///
/// Without it the inbox H.264 decoder buffers many frames before it emits the
/// first one, which added about three seconds to the mirror in the device
/// test. The attribute is documented for decoder MFTs and is read when
/// streaming starts.
const MF_LOW_LATENCY: GUID = GUID::from_u128(0x9c27891a_ed7a_40e1_88e8_b22727a024ee);

/// Media Foundation H.264 decoder.
pub struct MfDecoder {
    transform: IMFTransform,
    output_sample: Option<IMFSample>,
    output_buffer_size: u32,
    width: u32,
    height: u32,
    output_width: u32,
    output_height: u32,
    fps: u32,
    configured: bool,
    pending_csd: Vec<u8>,
    sent_csd: bool,
    // Declared last so it drops after the transform and the samples. The
    // field is never read; its `Drop` balances the platform startup.
    _platform: PlatformGuard,
}

/// Balances `MFStartup` and `CoInitializeEx` for one decoder.
struct PlatformGuard {
    com_initialized: bool,
}

impl Drop for PlatformGuard {
    fn drop(&mut self) {
        // SAFETY: this guard is created only after `MFStartup` succeeds, and
        // `com_initialized` is true only when `CoInitializeEx` returned a
        // success code. The transform and samples are dropped before it.
        unsafe {
            let _ = MFShutdown();
            if self.com_initialized {
                CoUninitialize();
            }
        }
    }
}

impl std::fmt::Debug for MfDecoder {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("MfDecoder")
            .field("width", &self.width)
            .field("height", &self.height)
            .field("fps", &self.fps)
            .field("configured", &self.configured)
            .finish_non_exhaustive()
    }
}

impl MfDecoder {
    /// Start Media Foundation and create the H.264 transform.
    pub fn new() -> Result<Self, DecodeError> {
        // SAFETY: every call below is a documented Media Foundation or COM
        // entry point. `CoInitializeEx` may return `RPC_E_CHANGED_MODE` when
        // the thread is already initialized with another apartment model;
        // that is not fatal for the decoder, so only a success is balanced by
        // `CoUninitialize`. `MFStartup` is reference counted by Media
        // Foundation and is balanced by `PlatformGuard`.
        unsafe {
            let com = CoInitializeEx(None, COINIT_MULTITHREADED);
            MFStartup(MF_VERSION, MFSTARTUP_FULL).map_err(platform)?;
            let platform_guard = PlatformGuard {
                com_initialized: com.is_ok(),
            };
            let transform: IMFTransform =
                CoCreateInstance(&CLSID_CMSH264_DECODER, None, CLSCTX_INPROC_SERVER)
                    .map_err(platform)?;
            let attributes = transform.GetAttributes().map_err(platform)?;
            attributes
                .SetUINT32(&MF_LOW_LATENCY, 1)
                .map_err(platform)?;

            Ok(Self {
                transform,
                output_sample: None,
                output_buffer_size: 0,
                width: 0,
                height: 0,
                output_width: 0,
                output_height: 0,
                fps: 30,
                configured: false,
                pending_csd: Vec::new(),
                sent_csd: false,
                _platform: platform_guard,
            })
        }
    }

    fn apply_output_type(&mut self, media_type: &IMFMediaType) -> Result<(), DecodeError> {
        // SAFETY: `media_type` is a live Media Foundation media type and the
        // attribute keys are the documented `MF_MT_*` GUIDs.
        unsafe {
            // Use the decoder's own output type as offered. Overriding its
            // frame size made the inbox H.264 decoder produce one picture and
            // then no more when the coded width was padded.
            self.transform
                .SetOutputType(0, media_type, 0)
                .map_err(platform)?;
            let size = media_type.GetUINT64(&MF_MT_FRAME_SIZE).unwrap_or(
                (u64::from(self.width) << 32) | u64::from(self.height),
            );
            self.output_width = (size >> 32) as u32;
            self.output_height = (size & 0xFFFF_FFFF) as u32;
            let info = self.transform.GetOutputStreamInfo(0).map_err(platform)?;
            let minimum = self
                .output_width
                .saturating_mul(self.output_height)
                .saturating_mul(3)
                / 2;
            self.output_buffer_size = info.cbSize.max(minimum);
            if info.dwFlags & MFT_OUTPUT_STREAM_PROVIDES_SAMPLES.0 as u32 == 0 {
                self.output_sample = Some(create_nv12_sample(
                    self.output_width,
                    self.output_height,
                )?);
            } else {
                self.output_sample = None;
            }
        }
        Ok(())
    }

    fn select_output_type(&mut self) -> Result<(), DecodeError> {
        // SAFETY: `GetOutputAvailableType` is called with the fixed output
        // stream id 0 and increasing type indices until Media Foundation
        // reports that no more types exist.
        unsafe {
            let mut index = 0u32;
            loop {
                match self.transform.GetOutputAvailableType(0, index) {
                    Ok(media_type) => {
                        let subtype = media_type.GetGUID(&MF_MT_SUBTYPE).map_err(platform)?;
                        if subtype == MFVideoFormat_NV12 {
                            return self.apply_output_type(&media_type);
                        }
                        index += 1;
                    }
                    Err(_) => {
                        return Err(DecodeError::Platform(
                            "H.264 decoder offers no NV12 output type".to_owned(),
                        ))
                    }
                }
            }
        }
    }

    fn drain(&mut self) -> Result<Option<DecodedFrame>, DecodeError> {
        let mut latest = None;
        loop {
            // A decoder that does not provide its own samples keeps a
            // reference to the sample it was given. Reusing one sample here
            // made the inbox H.264 decoder stop after the first frame, so
            // every ProcessOutput call gets a fresh sample.
            let sample = if self.output_sample.is_some() {
                Some(create_nv12_sample(self.output_width, self.output_height)?)
            } else {
                None
            };
            let mut output = MFT_OUTPUT_DATA_BUFFER {
                dwStreamID: 0,
                pSample: ManuallyDrop::new(sample),
                dwStatus: 0,
                pEvents: ManuallyDrop::new(None),
            };
            let mut status = 0u32;
            // SAFETY: `output` is a valid single-element output buffer array.
            // The MFT either fills the sample we supplied or replaces it with
            // one of its own; `ManuallyDrop::take` below releases exactly the
            // reference that the call returned.
            let result = unsafe {
                self.transform
                    .ProcessOutput(0, std::slice::from_mut(&mut output), &mut status)
            };
            // SAFETY: `pSample` is a `ManuallyDrop` field that this function
            // owns; taking it prevents a leak and never double-releases.
            let produced = unsafe { ManuallyDrop::take(&mut output.pSample) };
            match result {
                Ok(()) => {
                    if let Some(sample) = produced {
                        if let Some(frame) = self.read_sample(&sample)? {
                            latest = Some(frame);
                        }
                    }
                }
                Err(error) if error.code() == MF_E_TRANSFORM_NEED_MORE_INPUT => break,
                Err(error) if error.code() == MF_E_TRANSFORM_STREAM_CHANGE => {
                    self.select_output_type()?;
                }
                Err(error) => return Err(platform(error)),
            }
        }
        Ok(latest)
    }

    fn read_sample(&self, sample: &IMFSample) -> Result<Option<DecodedFrame>, DecodeError> {
        let pts_us = {
            // SAFETY: `sample` is a live Media Foundation sample.
            let time = unsafe { sample.GetSampleTime() }.map_err(platform)?;
            (time / 10).max(0) as u64
        };
        // SAFETY: `ConvertToContiguousBuffer` returns a live buffer that owns
        // the decoded pixels for the lifetime of `sample`.
        let buffer = unsafe { sample.ConvertToContiguousBuffer() }.map_err(platform)?;
        let mut frame = Nv12Frame::new(self.output_width, self.output_height);

        // SAFETY: the 2-D buffer path is used when the decoder exposes a
        // pitched surface. `scanline` points at the first luma byte and
        // `pitch` is the row stride in bytes. Both are valid until
        // `Unlock2D`. The copy stays inside the buffer because the frame was
        // allocated with the decoder's own width and height.
        unsafe {
            if let Ok(buffer_2d) = buffer.cast::<IMF2DBuffer>() {
                let mut scanline: *mut u8 = ptr::null_mut();
                let mut pitch = 0i32;
                buffer_2d
                    .Lock2D(&mut scanline, &mut pitch)
                    .map_err(platform)?;
                if scanline.is_null() || pitch <= 0 {
                    let _ = buffer_2d.Unlock2D();
                    return Err(DecodeError::ShortFrame);
                }
                let y_stride = pitch as usize;
                let uv_stride = pitch as usize;
                let height = self.output_height as usize;
                let width = self.output_width as usize;
                let y_len = y_stride.saturating_mul(height);
                let uv_len = uv_stride.saturating_mul(height / 2);
                frame.y_stride = y_stride as u32;
                frame.uv_stride = uv_stride as u32;
                frame.y.resize(y_len, 0);
                frame.uv.resize(uv_len, 0);
                for row in 0..height {
                    let source = scanline.add(row * y_stride);
                    ptr::copy_nonoverlapping(
                        source,
                        frame.y.as_mut_ptr().add(row * y_stride),
                        width,
                    );
                }
                let chroma = scanline.add(y_len);
                for row in 0..height / 2 {
                    let source = chroma.add(row * uv_stride);
                    ptr::copy_nonoverlapping(
                        source,
                        frame.uv.as_mut_ptr().add(row * uv_stride),
                        width,
                    );
                }
                buffer_2d.Unlock2D().map_err(platform)?;
                return Ok(Some(DecodedFrame {
                    pts_us,
                    nv12: frame,
                }));
            }
        }

        // SAFETY: the contiguous fallback locks the buffer for reading. The
        // declared length must cover a tightly packed NV12 frame.
        unsafe {
            let mut data: *mut u8 = ptr::null_mut();
            let mut length = 0u32;
            buffer
                .Lock(&mut data, None, Some(&mut length))
                .map_err(platform)?;
            let width = self.output_width as usize;
            let height = self.output_height as usize;
            let needed = width.saturating_mul(height).saturating_mul(3) / 2;
            if data.is_null() || (length as usize) < needed {
                let _ = buffer.Unlock();
                return Err(DecodeError::ShortFrame);
            }
            frame.y_stride = width as u32;
            frame.uv_stride = width as u32;
            ptr::copy_nonoverlapping(data, frame.y.as_mut_ptr(), width * height);
            ptr::copy_nonoverlapping(
                data.add(width * height),
                frame.uv.as_mut_ptr(),
                width * (height / 2),
            );
            buffer.Unlock().map_err(platform)?;
        }
        Ok(Some(DecodedFrame {
            pts_us,
            nv12: frame,
        }))
    }
}

impl Decoder for MfDecoder {
    fn configure(&mut self, config: &VideoConfig) -> Result<(), DecodeError> {
        if config.codec != VideoCodec::H264 {
            return Err(DecodeError::Unsupported(config.codec));
        }
        if config.width == 0 || config.height == 0 {
            return Err(DecodeError::Rejected(
                "encoder reported a zero frame size".to_owned(),
            ));
        }
        self.width = u32::from(config.width);
        self.height = u32::from(config.height);
        self.fps = u32::from(config.fps.max(1));
        self.pending_csd = annex_b_csd(config)?;
        self.sent_csd = false;
        self.output_sample = None;

        // SAFETY: the media type is created by Media Foundation and every
        // attribute key below is a documented `MF_MT_*` GUID. The transform
        // accepts the type or returns an error that is mapped to
        // `DecodeError`.
        unsafe {
            let input = MFCreateMediaType().map_err(platform)?;
            input
                .SetGUID(&MF_MT_MAJOR_TYPE, &MFMediaType_Video)
                .map_err(platform)?;
            input
                .SetGUID(&MF_MT_SUBTYPE, &MFVideoFormat_H264)
                .map_err(platform)?;
            input
                .SetUINT64(
                    &MF_MT_FRAME_SIZE,
                    (u64::from(self.width) << 32) | u64::from(self.height),
                )
                .map_err(platform)?;
            input
                .SetUINT64(&MF_MT_FRAME_RATE, (u64::from(self.fps) << 32) | 1)
                .map_err(platform)?;
            input
                .SetUINT32(&MF_MT_INTERLACE_MODE, MFVideoInterlace_Progressive.0 as u32)
                .map_err(platform)?;
            input
                .SetUINT32(&MF_MT_MPEG2_PROFILE, u32::from(config.profile_idc))
                .map_err(platform)?;
            if !self.pending_csd.is_empty() {
                input
                    .SetBlob(&MF_MT_MPEG_SEQUENCE_HEADER, &self.pending_csd)
                    .map_err(platform)?;
            }
            self.transform
                .SetInputType(0, &input, 0)
                .map_err(platform)?;
        }
        self.select_output_type()?;
        self.configured = true;
        Ok(())
    }

    fn decode(&mut self, frame: &VideoFrame) -> Result<Option<DecodedFrame>, DecodeError> {
        if !self.configured {
            return Err(DecodeError::NotConfigured);
        }
        let mut data = frame.data.clone();
        let contains_csd = frame.flags & video_flags::CONTAINS_CSD != 0;
        if !self.sent_csd && !contains_csd && !self.pending_csd.is_empty() {
            let mut joined = Vec::with_capacity(self.pending_csd.len() + data.len());
            joined.extend_from_slice(&self.pending_csd);
            joined.extend_from_slice(&data);
            data = joined.into();
            // The config carries the sequence header on its own; without
            // this, every frame got SPS/PPS again and the decoder stalled
            // after the first picture.
            self.sent_csd = true;
        }
        if contains_csd {
            self.sent_csd = true;
        }

        let length = u32::try_from(data.len())
            .map_err(|_| DecodeError::Rejected("frame is larger than 4 GiB".to_owned()))?;
        let sample = create_sample(length)?;
        // SAFETY: the buffer is locked for writing, `data` is a live slice of
        // `length` bytes, and the copy stays inside the buffer that was
        // allocated with exactly that length.
        unsafe {
            let buffer = sample.GetBufferByIndex(0).map_err(platform)?;
            let mut destination: *mut u8 = ptr::null_mut();
            buffer
                .Lock(&mut destination, None, None)
                .map_err(platform)?;
            if destination.is_null() {
                let _ = buffer.Unlock();
                return Err(DecodeError::Platform(
                    "Media Foundation returned a null buffer".to_owned(),
                ));
            }
            ptr::copy_nonoverlapping(data.as_ptr(), destination, data.len());
            buffer.Unlock().map_err(platform)?;
            buffer.SetCurrentLength(length).map_err(platform)?;
            sample
                .SetSampleTime((frame.pts_us as i64).saturating_mul(10))
                .map_err(platform)?;
            sample
                .SetSampleDuration(10_000_000 / i64::from(self.fps))
                .map_err(platform)?;
        }

        // A decoder that still holds output rejects new input. Drain first,
        // then retry once before reporting the error. A stream change is not
        // an error: apply the new output type and feed the sample again.
        let mut pending = self.drain()?;
        // SAFETY: `sample` is a live sample that owns its buffer.
        if let Err(error) = unsafe { self.transform.ProcessInput(0, &sample, 0) } {
            if error.code() == MF_E_TRANSFORM_STREAM_CHANGE {
                self.select_output_type()?;
            } else {
                if let Some(newer) = self.drain()? {
                    pending = Some(newer);
                }
            }
            // SAFETY: same live sample and transform as above.
            unsafe { self.transform.ProcessInput(0, &sample, 0) }.map_err(platform)?;
        }
        if let Some(newer) = self.drain()? {
            pending = Some(newer);
        }
        Ok(pending)
    }

    fn flush(&mut self) -> Result<Vec<DecodedFrame>, DecodeError> {
        if !self.configured {
            return Ok(Vec::new());
        }
        Ok(self.drain()?.into_iter().collect())
    }
}

fn create_sample(length: u32) -> Result<IMFSample, DecodeError> {
    // SAFETY: both calls create new Media Foundation objects with no external
    // pointers. The buffer is attached to the sample, which keeps it alive.
    unsafe {
        let sample = MFCreateSample().map_err(platform)?;
        let buffer = MFCreateMemoryBuffer(length).map_err(platform)?;
        sample.AddBuffer(&buffer).map_err(platform)?;
        Ok(sample)
    }
}

/// Output sample with a 2-D NV12 buffer, so the decoder writes with a pitch it
/// can query instead of guessing the layout of a flat buffer.
fn create_nv12_sample(width: u32, height: u32) -> Result<IMFSample, DecodeError> {
    // SAFETY: both calls create new Media Foundation objects with no external
    // pointers. The buffer is attached to the sample, which keeps it alive.
    unsafe {
        let sample = MFCreateSample().map_err(platform)?;
        let buffer = MFCreate2DMediaBuffer(width, height, MFVideoFormat_NV12.data1, false)
            .map_err(platform)?;
        sample.AddBuffer(&buffer).map_err(platform)?;
        Ok(sample)
    }
}

fn platform(error: windows::core::Error) -> DecodeError {
    DecodeError::Platform(format!("{} (0x{:08X})", error.message(), error.code().0))
}
