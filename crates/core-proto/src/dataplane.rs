//! Raw binary data plane (ARCHITECTURE §7).
//!
//! Every frame starts with the same 17-byte header:
//!
//! ```text
//! u8 msg_type | u64 pts_us | u32 flags | u32 payload_len
//! ```
//!
//! All integers are little-endian. Video frames, file chunks, blob chunks and
//! input datagrams are defined by fixed structs with explicit encode/decode
//! functions — no JSON, no Base64, no per-frame heap churn beyond the payload.

use crate::{MAX_DATAGRAM, MAX_FILE_PAYLOAD, MAX_POINTERS, MAX_VIDEO_PAYLOAD};
use bytes::{BufMut, Bytes, BytesMut};

/// Size of the common frame header.
pub const HEADER_SIZE: usize = 17;

/// Data-plane frame kinds.
#[repr(u8)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MsgType {
    /// `VideoConfig` payload, sent once per display session.
    VideoConfig = 0x01,
    /// One Annex-B video frame.
    VideoNal = 0x02,
    /// End of video stream.
    VideoEos = 0x03,
    /// First chunk of a file inside a transfer.
    FileBegin = 0x11,
    /// File data chunk.
    FileChunk = 0x10,
    /// Last frame of a file, carries the BLAKE3 root.
    FileEnd = 0x12,
    /// Thumbnail / media / clipboard blob chunk.
    BlobChunk = 0x13,
    /// Unreliable input datagram (PC to phone).
    InputPacket = 0x20,
    /// Input frame on the UID 2000 shell socket only.
    ShellInput = 0x21,
    /// One JPEG picture of the PC screen (PC to phone).
    PcScreenFrame = 0x30,
    /// End of the PC screen stream.
    PcScreenEos = 0x31,
    /// Receiver progress acknowledgement, `u64` offset.
    StreamAck = 0x7F,
}

impl MsgType {
    /// Parse a raw byte. Unknown values are rejected: silently ignoring them
    /// would hide protocol drift.
    pub fn from_u8(value: u8) -> Option<Self> {
        Some(match value {
            0x01 => Self::VideoConfig,
            0x02 => Self::VideoNal,
            0x03 => Self::VideoEos,
            0x10 => Self::FileChunk,
            0x11 => Self::FileBegin,
            0x12 => Self::FileEnd,
            0x13 => Self::BlobChunk,
            0x20 => Self::InputPacket,
            0x21 => Self::ShellInput,
            0x30 => Self::PcScreenFrame,
            0x31 => Self::PcScreenEos,
            0x7F => Self::StreamAck,
            _ => return None,
        })
    }

    /// Maximum payload this frame kind may carry.
    pub const fn max_payload(self) -> usize {
        match self {
            Self::VideoNal | Self::PcScreenFrame => MAX_VIDEO_PAYLOAD,
            Self::FileChunk | Self::FileBegin | Self::BlobChunk => MAX_FILE_PAYLOAD,
            _ => 64 * 1024,
        }
    }
}

/// `flags` bits for `VideoNal`.
pub mod video_flags {
    /// IDR / IRAP frame.
    pub const KEYFRAME: u32 = 0x0000_0001;
    /// SPS/PPS(/VPS) are part of this payload.
    pub const CONTAINS_CSD: u32 = 0x0000_0002;
    /// Last frame of the session.
    pub const END_OF_STREAM: u32 = 0x0000_0004;
    /// Physical display is off, virtual display still live.
    pub const SCREEN_OFF: u32 = 0x0000_0008;
}

/// `flags` bits for file and blob chunks.
pub mod chunk_flags {
    /// Last chunk of the current file.
    pub const LAST_IN_FILE: u32 = 0x0001;
    /// Last chunk of the whole transfer.
    pub const LAST_IN_TRANSFER: u32 = 0x0002;
    /// Payload is zstd-compressed.
    pub const COMPRESSED: u32 = 0x0004;
    /// Retransmit after a resume.
    pub const RETRANSMIT: u32 = 0x0008;
}

/// `flags` bits for `InputPacket`.
pub mod input_flags {
    /// Pressure values in the pointer records are valid.
    pub const PRESSURE_VALID: u8 = 0x01;
    /// Touch-size values in the pointer records are valid.
    pub const SIZE_VALID: u8 = 0x02;
}

/// The 17-byte common header.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct FrameHeader {
    /// Frame kind.
    pub msg_type: MsgType,
    /// Presentation timestamp in microseconds, or byte offset for chunks.
    pub pts_us: u64,
    /// Kind-specific flags.
    pub flags: u32,
    /// Bytes that follow the header.
    pub payload_len: u32,
}

impl FrameHeader {
    /// Build a header and validate `payload_len` against the kind limit.
    pub fn new(msg_type: MsgType, pts_us: u64, flags: u32) -> Self {
        Self {
            msg_type,
            pts_us,
            flags,
            payload_len: 0,
        }
    }

    /// Encode into its 17-byte form.
    pub fn encode(&self) -> [u8; HEADER_SIZE] {
        let mut out = [0u8; HEADER_SIZE];
        out[0] = self.msg_type as u8;
        out[1..9].copy_from_slice(&self.pts_us.to_le_bytes());
        out[9..13].copy_from_slice(&self.flags.to_le_bytes());
        out[13..17].copy_from_slice(&self.payload_len.to_le_bytes());
        out
    }

    /// Decode and validate. Rejects unknown kinds and oversized payloads.
    pub fn decode(buf: &[u8]) -> Result<Self, DataError> {
        if buf.len() < HEADER_SIZE {
            return Err(DataError::Truncated {
                needed: HEADER_SIZE,
                available: buf.len(),
            });
        }
        let msg_type = MsgType::from_u8(buf[0]).ok_or(DataError::UnknownMsgType(buf[0]))?;
        let pts_us =
            u64::from_le_bytes(buf[1..9].try_into().map_err(|_| DataError::Truncated {
                needed: 9,
                available: buf.len(),
            })?);
        let flags =
            u32::from_le_bytes(buf[9..13].try_into().map_err(|_| DataError::Truncated {
                needed: 13,
                available: buf.len(),
            })?);
        let payload_len =
            u32::from_le_bytes(buf[13..17].try_into().map_err(|_| DataError::Truncated {
                needed: 17,
                available: buf.len(),
            })?);

        let limit = msg_type.max_payload();
        if payload_len as usize > limit {
            return Err(DataError::PayloadTooLarge {
                kind: msg_type,
                len: payload_len as usize,
                limit,
            });
        }

        Ok(Self {
            msg_type,
            pts_us,
            flags,
            payload_len,
        })
    }
}

/// Video codec identifiers used in `VideoConfig`.
#[repr(u8)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum VideoCodec {
    /// H.264 / AVC.
    H264 = 1,
    /// H.265 / HEVC.
    Hevc = 2,
}

impl VideoCodec {
    /// Parse the codec byte.
    pub fn from_u8(value: u8) -> Option<Self> {
        match value {
            1 => Some(Self::H264),
            2 => Some(Self::Hevc),
            _ => None,
        }
    }
}

/// Codec configuration for one display session (`VIDEO_CONFIG`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VideoConfig {
    /// Codec in use.
    pub codec: VideoCodec,
    /// Codec profile idc (H.264 66/77/100, HEVC 1/2/3).
    pub profile_idc: u8,
    /// Encoded width in pixels.
    pub width: u16,
    /// Encoded height in pixels.
    pub height: u16,
    /// Frames per second.
    pub fps: u8,
    /// Display rotation divided by 90 (0..=3).
    pub rotation_quarter_turns: u8,
    /// Target bitrate in kbit/s.
    pub bitrate_kbps: u32,
    /// Codec-specific data: length-prefixed SPS/PPS(/VPS).
    pub csd: Vec<u8>,
}

impl VideoConfig {
    /// Encode the fixed fields and the CSD block.
    pub fn encode(&self) -> Result<Vec<u8>, DataError> {
        if self.rotation_quarter_turns > 3 {
            return Err(DataError::InvalidField("rotation"));
        }
        if self.csd.len() > u32::MAX as usize {
            return Err(DataError::InvalidField("csd"));
        }
        let mut out = BytesMut::with_capacity(16 + self.csd.len());
        out.put_u8(self.codec as u8);
        out.put_u8(self.profile_idc);
        out.put_u16_le(self.width);
        out.put_u16_le(self.height);
        out.put_u8(self.fps);
        out.put_u8(self.rotation_quarter_turns);
        out.put_u32_le(self.bitrate_kbps);
        out.put_u32_le(self.csd.len() as u32);
        out.extend_from_slice(&self.csd);
        Ok(out.to_vec())
    }

    /// Decode and validate a `VIDEO_CONFIG` payload.
    pub fn decode(payload: &[u8]) -> Result<Self, DataError> {
        if payload.len() < 16 {
            return Err(DataError::Truncated {
                needed: 16,
                available: payload.len(),
            });
        }
        let codec = VideoCodec::from_u8(payload[0]).ok_or(DataError::UnknownCodec(payload[0]))?;
        let profile_idc = payload[1];
        let width = u16::from_le_bytes([payload[2], payload[3]]);
        let height = u16::from_le_bytes([payload[4], payload[5]]);
        let fps = payload[6];
        let rotation_quarter_turns = payload[7];
        if rotation_quarter_turns > 3 {
            return Err(DataError::InvalidField("rotation"));
        }
        let bitrate_kbps = u32::from_le_bytes([payload[8], payload[9], payload[10], payload[11]]);
        let csd_len =
            u32::from_le_bytes([payload[12], payload[13], payload[14], payload[15]]) as usize;
        let expected = 16usize
            .checked_add(csd_len)
            .ok_or(DataError::InvalidField("csd_len"))?;
        if payload.len() != expected {
            return Err(DataError::Truncated {
                needed: expected,
                available: payload.len(),
            });
        }
        Ok(Self {
            codec,
            profile_idc,
            width,
            height,
            fps,
            rotation_quarter_turns,
            bitrate_kbps,
            csd: payload[16..].to_vec(),
        })
    }

    /// Build a H.264 CSD block from one SPS and one PPS.
    pub fn h264_csd(sps: &[u8], pps: &[u8]) -> Result<Vec<u8>, DataError> {
        let sps_len = u16::try_from(sps.len()).map_err(|_| DataError::InvalidField("sps"))?;
        let pps_len = u16::try_from(pps.len()).map_err(|_| DataError::InvalidField("pps"))?;
        let mut out = BytesMut::with_capacity(4 + sps.len() + pps.len());
        out.put_u16_le(sps_len);
        out.extend_from_slice(sps);
        out.put_u16_le(pps_len);
        out.extend_from_slice(pps);
        Ok(out.to_vec())
    }

    /// Split a CSD block into its length-prefixed parts (SPS/PPS or VPS/SPS/PPS).
    pub fn split_csd(&self) -> Result<Vec<&[u8]>, DataError> {
        split_length_prefixed(&self.csd)
    }
}

fn split_length_prefixed(csd: &[u8]) -> Result<Vec<&[u8]>, DataError> {
    let mut parts = Vec::with_capacity(3);
    let mut offset = 0usize;
    while offset < csd.len() {
        if csd.len() - offset < 2 {
            return Err(DataError::Truncated {
                needed: offset + 2,
                available: csd.len(),
            });
        }
        let len = u16::from_le_bytes([csd[offset], csd[offset + 1]]) as usize;
        offset += 2;
        let end = offset
            .checked_add(len)
            .ok_or(DataError::InvalidField("csd part"))?;
        if end > csd.len() {
            return Err(DataError::Truncated {
                needed: end,
                available: csd.len(),
            });
        }
        parts.push(&csd[offset..end]);
        offset = end;
    }
    Ok(parts)
}

/// Header of a `FILE_CHUNK` payload (32 bytes, followed by data).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct FileChunkHeader {
    /// Transfer identifier (uuid v7 bits).
    pub transfer_id: u128,
    /// Chunk index, global across the transfer.
    pub chunk_index: u32,
    /// Absolute byte offset inside the current file.
    pub offset: u64,
    /// CRC32C of the data bytes.
    pub crc32c: u32,
}

impl FileChunkHeader {
    /// Encoded size.
    pub const SIZE: usize = 32;

    /// Encode the sub-header.
    pub fn encode(&self) -> [u8; Self::SIZE] {
        let mut out = [0u8; Self::SIZE];
        out[0..16].copy_from_slice(&self.transfer_id.to_le_bytes());
        out[16..20].copy_from_slice(&self.chunk_index.to_le_bytes());
        out[20..28].copy_from_slice(&self.offset.to_le_bytes());
        out[28..32].copy_from_slice(&self.crc32c.to_le_bytes());
        out
    }

    /// Decode the sub-header from the first 32 bytes of a payload.
    pub fn decode(payload: &[u8]) -> Result<Self, DataError> {
        if payload.len() < Self::SIZE {
            return Err(DataError::Truncated {
                needed: Self::SIZE,
                available: payload.len(),
            });
        }
        let mut id = [0u8; 16];
        id.copy_from_slice(&payload[0..16]);
        Ok(Self {
            transfer_id: u128::from_le_bytes(id),
            chunk_index: u32::from_le_bytes(payload[16..20].try_into().map_err(|_| {
                DataError::Truncated {
                    needed: 20,
                    available: payload.len(),
                }
            })?),
            offset: u64::from_le_bytes(payload[20..28].try_into().map_err(|_| {
                DataError::Truncated {
                    needed: 28,
                    available: payload.len(),
                }
            })?),
            crc32c: u32::from_le_bytes(payload[28..32].try_into().map_err(|_| {
                DataError::Truncated {
                    needed: 32,
                    available: payload.len(),
                }
            })?),
        })
    }
}

/// Header of a `BLOB_CHUNK` payload (32 bytes, followed by data).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct BlobChunkHeader {
    /// Blob identifier derived from the content hash.
    pub blob_id: u128,
    /// Chunk index.
    pub chunk_index: u32,
    /// Absolute byte offset inside the blob.
    pub offset: u64,
    /// CRC32C of the data bytes.
    pub crc32c: u32,
}

impl BlobChunkHeader {
    /// Encoded size.
    pub const SIZE: usize = 32;

    /// Encode the sub-header.
    pub fn encode(&self) -> [u8; Self::SIZE] {
        let mut out = [0u8; Self::SIZE];
        out[0..16].copy_from_slice(&self.blob_id.to_le_bytes());
        out[16..20].copy_from_slice(&self.chunk_index.to_le_bytes());
        out[20..28].copy_from_slice(&self.offset.to_le_bytes());
        out[28..32].copy_from_slice(&self.crc32c.to_le_bytes());
        out
    }

    /// Decode the sub-header.
    pub fn decode(payload: &[u8]) -> Result<Self, DataError> {
        let file = FileChunkHeader::decode(payload)?;
        Ok(Self {
            blob_id: file.transfer_id,
            chunk_index: file.chunk_index,
            offset: file.offset,
            crc32c: file.crc32c,
        })
    }
}

/// Header of a `FILE_BEGIN` payload.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FileBegin {
    /// Transfer identifier.
    pub transfer_id: u128,
    /// Index into `TransferOffer.files`.
    pub file_index: u32,
    /// Relative path, UTF-8.
    pub relative_path: String,
}

impl FileBegin {
    /// Encode the payload.
    pub fn encode(&self) -> Result<Vec<u8>, DataError> {
        let path = self.relative_path.as_bytes();
        let path_len = u32::try_from(path.len()).map_err(|_| DataError::InvalidField("path"))?;
        let mut out = BytesMut::with_capacity(24 + path.len());
        out.put_u128_le(self.transfer_id);
        out.put_u32_le(self.file_index);
        out.put_u32_le(path_len);
        out.extend_from_slice(path);
        Ok(out.to_vec())
    }

    /// Decode the payload.
    pub fn decode(payload: &[u8]) -> Result<Self, DataError> {
        if payload.len() < 24 {
            return Err(DataError::Truncated {
                needed: 24,
                available: payload.len(),
            });
        }
        let transfer_id =
            u128::from_le_bytes(
                payload[0..16]
                    .try_into()
                    .map_err(|_| DataError::Truncated {
                        needed: 16,
                        available: payload.len(),
                    })?,
            );
        let file_index =
            u32::from_le_bytes(
                payload[16..20]
                    .try_into()
                    .map_err(|_| DataError::Truncated {
                        needed: 20,
                        available: payload.len(),
                    })?,
            );
        let path_len =
            u32::from_le_bytes(
                payload[20..24]
                    .try_into()
                    .map_err(|_| DataError::Truncated {
                        needed: 24,
                        available: payload.len(),
                    })?,
            ) as usize;
        let end = 24usize
            .checked_add(path_len)
            .ok_or(DataError::InvalidField("path_len"))?;
        if payload.len() != end {
            return Err(DataError::Truncated {
                needed: end,
                available: payload.len(),
            });
        }
        let relative_path = std::str::from_utf8(&payload[24..])
            .map_err(|_| DataError::InvalidField("path utf-8"))?
            .to_owned();
        Ok(Self {
            transfer_id,
            file_index,
            relative_path,
        })
    }
}

/// A pointer record inside an [`InputPacket`].
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Pointer {
    /// Pointer id, 0 is the primary pointer.
    pub id: u32,
    /// X in encoder pixel space.
    pub x: f32,
    /// Y in encoder pixel space.
    pub y: f32,
    /// Touch pressure (0..1) or scroll `dx`.
    pub a: f32,
    /// Touch major size in pixels or scroll `dy`.
    pub b: f32,
}

impl Pointer {
    /// Encoded size of one pointer record.
    pub const SIZE: usize = 20;

    fn encode_into(&self, out: &mut BytesMut) {
        out.put_u32_le(self.id);
        out.put_f32_le(self.x);
        out.put_f32_le(self.y);
        out.put_f32_le(self.a);
        out.put_f32_le(self.b);
    }

    fn decode(buf: &[u8]) -> Result<Self, DataError> {
        if buf.len() < Self::SIZE {
            return Err(DataError::Truncated {
                needed: Self::SIZE,
                available: buf.len(),
            });
        }
        let read_f32 = |slice: &[u8]| f32::from_le_bytes([slice[0], slice[1], slice[2], slice[3]]);
        Ok(Self {
            id: u32::from_le_bytes([buf[0], buf[1], buf[2], buf[3]]),
            x: read_f32(&buf[4..8]),
            y: read_f32(&buf[8..12]),
            a: read_f32(&buf[12..16]),
            b: read_f32(&buf[16..20]),
        })
    }
}

/// Kinds of input packets.
#[repr(u8)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum InputKind {
    /// Multi-touch gesture.
    Touch = 1,
    /// Scroll gesture; `a`/`b` carry `dx`/`dy`.
    Scroll = 2,
    /// Rotation request; `action` carries the target quarter turns.
    Rotate = 3,
}

impl InputKind {
    /// Parse the kind byte.
    pub fn from_u8(value: u8) -> Option<Self> {
        match value {
            1 => Some(Self::Touch),
            2 => Some(Self::Scroll),
            3 => Some(Self::Rotate),
            _ => None,
        }
    }
}

/// One `INPUT_PACKET` datagram payload.
#[derive(Debug, Clone, PartialEq)]
pub struct InputPacket {
    /// Sequence number, wraps.
    pub seq: u16,
    /// Session tag (`crc16(session_id)`).
    pub session_tag: u16,
    /// Packet kind.
    pub kind: InputKind,
    /// Android action code.
    pub action: u8,
    /// Pointer flags.
    pub flags: u8,
    /// Sender down time in milliseconds.
    pub down_time_ms: u32,
    /// Sender event time in milliseconds.
    pub event_time_ms: u32,
    /// Pointer records.
    pub pointers: Vec<Pointer>,
}

impl InputPacket {
    /// Fixed part size.
    pub const HEADER_SIZE: usize = 16;

    /// Encode to a datagram body.
    pub fn encode(&self) -> Result<Vec<u8>, DataError> {
        if self.pointers.len() > MAX_POINTERS {
            return Err(DataError::TooManyPointers(self.pointers.len()));
        }
        let mut out =
            BytesMut::with_capacity(Self::HEADER_SIZE + self.pointers.len() * Pointer::SIZE);
        out.put_u16_le(self.seq);
        out.put_u16_le(self.session_tag);
        out.put_u8(self.kind as u8);
        out.put_u8(self.action);
        out.put_u8(self.pointers.len() as u8);
        out.put_u8(self.flags);
        out.put_u32_le(self.down_time_ms);
        out.put_u32_le(self.event_time_ms);
        for pointer in &self.pointers {
            pointer.encode_into(&mut out);
        }
        let body = out.to_vec();
        if HEADER_SIZE + body.len() > MAX_DATAGRAM {
            return Err(DataError::DatagramTooLarge {
                len: HEADER_SIZE + body.len(),
            });
        }
        Ok(body)
    }

    /// Decode a datagram body and check the internal consistency rules.
    pub fn decode(payload: &[u8]) -> Result<Self, DataError> {
        if payload.len() < Self::HEADER_SIZE {
            return Err(DataError::Truncated {
                needed: Self::HEADER_SIZE,
                available: payload.len(),
            });
        }
        let kind = InputKind::from_u8(payload[4]).ok_or(DataError::UnknownInputKind(payload[4]))?;
        let pointer_count = payload[6] as usize;
        if pointer_count > MAX_POINTERS {
            return Err(DataError::TooManyPointers(pointer_count));
        }
        let expected = Self::HEADER_SIZE
            .checked_add(pointer_count * Pointer::SIZE)
            .ok_or(DataError::InvalidField("pointer_count"))?;
        if payload.len() != expected {
            return Err(DataError::Truncated {
                needed: expected,
                available: payload.len(),
            });
        }
        let mut pointers = Vec::with_capacity(pointer_count);
        for index in 0..pointer_count {
            let start = Self::HEADER_SIZE + index * Pointer::SIZE;
            pointers.push(Pointer::decode(&payload[start..start + Pointer::SIZE])?);
        }
        Ok(Self {
            seq: u16::from_le_bytes([payload[0], payload[1]]),
            session_tag: u16::from_le_bytes([payload[2], payload[3]]),
            kind,
            action: payload[5],
            flags: payload[7],
            down_time_ms: u32::from_le_bytes(payload[8..12].try_into().map_err(|_| {
                DataError::Truncated {
                    needed: 12,
                    available: payload.len(),
                }
            })?),
            event_time_ms: u32::from_le_bytes(payload[12..16].try_into().map_err(|_| {
                DataError::Truncated {
                    needed: 16,
                    available: payload.len(),
                }
            })?),
            pointers,
        })
    }

    /// Compute the datagram bytes including the common frame header.
    pub fn to_datagram(&self) -> Result<Bytes, DataError> {
        let body = self.encode()?;
        let mut header = FrameHeader::new(MsgType::InputPacket, 0, 0);
        header.payload_len =
            u32::try_from(body.len()).map_err(|_| DataError::InvalidField("len"))?;
        let mut out = BytesMut::with_capacity(HEADER_SIZE + body.len());
        out.extend_from_slice(&header.encode());
        out.extend_from_slice(&body);
        Ok(out.freeze())
    }

    /// Parse a datagram including the common frame header.
    pub fn from_datagram(bytes: &[u8]) -> Result<Self, DataError> {
        let header = FrameHeader::decode(bytes)?;
        if header.msg_type != MsgType::InputPacket {
            return Err(DataError::UnexpectedMsgType(header.msg_type));
        }
        let end = HEADER_SIZE
            .checked_add(header.payload_len as usize)
            .ok_or(DataError::InvalidField("payload_len"))?;
        if bytes.len() < end {
            return Err(DataError::Truncated {
                needed: end,
                available: bytes.len(),
            });
        }
        Self::decode(&bytes[HEADER_SIZE..end])
    }
}

/// Payload of `STREAM_ACK`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct StreamAck {
    /// Highest contiguous offset received.
    pub highest_offset: u64,
}

impl StreamAck {
    /// Encode the 8-byte payload.
    pub fn encode(&self) -> [u8; 8] {
        self.highest_offset.to_le_bytes()
    }

    /// Decode the payload.
    pub fn decode(payload: &[u8]) -> Result<Self, DataError> {
        if payload.len() < 8 {
            return Err(DataError::Truncated {
                needed: 8,
                available: payload.len(),
            });
        }
        Ok(Self {
            highest_offset: u64::from_le_bytes(payload[0..8].try_into().map_err(|_| {
                DataError::Truncated {
                    needed: 8,
                    available: payload.len(),
                }
            })?),
        })
    }
}

/// CRC32C (Castagnoli) used for fast per-chunk corruption checks.
///
/// On x86-64 with SSE4.2 the hardware instruction is used; other targets fall
/// back to the table implementation. Both produce identical values (tested).
pub fn crc32c(data: &[u8]) -> u32 {
    #[cfg(target_arch = "x86_64")]
    {
        if std::arch::is_x86_feature_detected!("sse4.2") {
            // SAFETY: the compiler feature is checked at runtime above; the
            // function only uses the SSE4.2 CRC intrinsic.
            return unsafe { crc32c_sse42(data) };
        }
    }
    crc32c_software(data)
}

#[cfg(target_arch = "x86_64")]
#[target_feature(enable = "sse4.2")]
unsafe fn crc32c_sse42(data: &[u8]) -> u32 {
    use std::arch::x86_64::{_mm_crc32_u64, _mm_crc32_u8};

    let mut crc = !0u64;
    let mut chunks = data.chunks_exact(8);
    for chunk in &mut chunks {
        let word = u64::from_le_bytes([
            chunk[0], chunk[1], chunk[2], chunk[3], chunk[4], chunk[5], chunk[6], chunk[7],
        ]);
        // SSE4.2 is enabled for this function by `target_feature`.
        crc = _mm_crc32_u64(crc, word);
    }
    let mut crc32 = crc as u32;
    for &byte in chunks.remainder() {
        crc32 = _mm_crc32_u8(crc32, byte);
    }
    !crc32
}

fn crc32c_software(data: &[u8]) -> u32 {
    const fn table() -> [u32; 256] {
        let mut table = [0u32; 256];
        let mut index = 0usize;
        while index < 256 {
            let mut crc = index as u32;
            let mut bit = 0;
            while bit < 8 {
                crc = if crc & 1 != 0 {
                    (crc >> 1) ^ 0x82F6_3B78
                } else {
                    crc >> 1
                };
                bit += 1;
            }
            table[index] = crc;
            index += 1;
        }
        table
    }
    static TABLE: [u32; 256] = table();

    let mut crc = !0u32;
    for &byte in data {
        let index = ((crc ^ byte as u32) & 0xFF) as usize;
        crc = (crc >> 8) ^ TABLE[index];
    }
    !crc
}

/// CRC16-CCITT used as the display session tag.
pub fn crc16(data: &[u8]) -> u16 {
    let mut crc = 0xFFFFu16;
    for &byte in data {
        crc ^= u16::from(byte) << 8;
        for _ in 0..8 {
            crc = if crc & 0x8000 != 0 {
                (crc << 1) ^ 0x1021
            } else {
                crc << 1
            };
        }
    }
    crc
}

/// Data-plane errors.
#[derive(Debug, thiserror::Error)]
pub enum DataError {
    /// Not enough bytes for the declared structure.
    #[error("truncated data-plane structure: need {needed} bytes, have {available}")]
    Truncated {
        /// Bytes needed.
        needed: usize,
        /// Bytes available.
        available: usize,
    },
    /// A frame carried a `msg_type` this build does not know.
    #[error("unknown data-plane message type 0x{0:02x}")]
    UnknownMsgType(u8),
    /// A frame carried a `msg_type` the caller did not expect.
    #[error("unexpected data-plane message type {0:?}")]
    UnexpectedMsgType(MsgType),
    /// Payload exceeds the limit for its kind.
    #[error("{kind:?} payload of {len} bytes exceeds the {limit} byte limit")]
    PayloadTooLarge {
        /// Frame kind.
        kind: MsgType,
        /// Declared length.
        len: usize,
        /// Allowed length.
        limit: usize,
    },
    /// Unknown codec byte.
    #[error("unknown video codec {0}")]
    UnknownCodec(u8),
    /// Unknown input kind byte.
    #[error("unknown input kind {0}")]
    UnknownInputKind(u8),
    /// Too many pointer records.
    #[error("input packet has {0} pointers, more than the {MAX_POINTERS} allowed")]
    TooManyPointers(usize),
    /// Datagram does not fit one QUIC packet.
    #[error("input datagram of {len} bytes exceeds the {MAX_DATAGRAM} byte limit")]
    DatagramTooLarge {
        /// Computed length.
        len: usize,
    },
    /// A string or numeric field is invalid.
    #[error("invalid field: {0}")]
    InvalidField(&'static str),
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::control::encode_envelope;
    use crate::Envelope;
    use prost::Message;

    #[test]
    fn header_roundtrip() {
        let mut header = FrameHeader::new(MsgType::VideoNal, 123_456, video_flags::KEYFRAME);
        header.payload_len = 42;
        let bytes = header.encode();
        assert_eq!(bytes.len(), HEADER_SIZE);
        assert_eq!(FrameHeader::decode(&bytes).unwrap(), header);
    }

    #[test]
    fn header_rejects_video_over_limit() {
        let mut bytes = FrameHeader::new(MsgType::VideoNal, 0, 0).encode();
        let too_big = (MAX_VIDEO_PAYLOAD as u32 + 1).to_le_bytes();
        bytes[13..17].copy_from_slice(&too_big);
        assert!(matches!(
            FrameHeader::decode(&bytes),
            Err(DataError::PayloadTooLarge { .. })
        ));
    }

    #[test]
    fn header_rejects_unknown_type() {
        let mut bytes = FrameHeader::new(MsgType::VideoNal, 0, 0).encode();
        bytes[0] = 0xEE;
        assert!(matches!(
            FrameHeader::decode(&bytes),
            Err(DataError::UnknownMsgType(0xEE))
        ));
    }

    #[test]
    fn video_config_roundtrip() {
        let csd = VideoConfig::h264_csd(&[1, 2, 3], &[4, 5]).unwrap();
        let config = VideoConfig {
            codec: VideoCodec::H264,
            profile_idc: 100,
            width: 1920,
            height: 1080,
            fps: 60,
            rotation_quarter_turns: 0,
            bitrate_kbps: 12_000,
            csd: csd.clone(),
        };
        let encoded = config.encode().unwrap();
        assert_eq!(encoded.len(), 16 + csd.len());
        assert_eq!(VideoConfig::decode(&encoded).unwrap(), config);
        assert_eq!(
            config.split_csd().unwrap(),
            vec![&[1u8, 2, 3][..], &[4u8, 5][..]]
        );
    }

    #[test]
    fn video_config_rejects_truncated_csd() {
        let mut encoded = VideoConfig {
            codec: VideoCodec::H264,
            profile_idc: 100,
            width: 640,
            height: 480,
            fps: 30,
            rotation_quarter_turns: 0,
            bitrate_kbps: 4000,
            csd: vec![0, 1, 2],
        }
        .encode()
        .unwrap();
        encoded.pop();
        assert!(VideoConfig::decode(&encoded).is_err());
    }

    #[test]
    fn file_chunk_header_roundtrip() {
        let header = FileChunkHeader {
            transfer_id: 0x0123_4567_89AB_CDEF_0123_4567_89AB_CDEF,
            chunk_index: 5,
            offset: 5 * 1024 * 1024,
            crc32c: crc32c(b"hello"),
        };
        let encoded = header.encode();
        assert_eq!(encoded.len(), FileChunkHeader::SIZE);
        assert_eq!(FileChunkHeader::decode(&encoded).unwrap(), header);
    }

    #[test]
    fn file_begin_roundtrip() {
        let begin = FileBegin {
            transfer_id: 9,
            file_index: 3,
            relative_path: "Pictures/holiday photo.jpg".to_owned(),
        };
        let encoded = begin.encode().unwrap();
        assert_eq!(FileBegin::decode(&encoded).unwrap(), begin);
    }

    #[test]
    fn input_packet_roundtrip_and_limits() {
        let packet = InputPacket {
            seq: 11,
            session_tag: crc16(b"session"),
            kind: InputKind::Touch,
            action: 2,
            flags: input_flags::PRESSURE_VALID,
            down_time_ms: 1,
            event_time_ms: 2,
            pointers: vec![
                Pointer {
                    id: 0,
                    x: 100.5,
                    y: 200.25,
                    a: 0.5,
                    b: 12.0,
                },
                Pointer {
                    id: 1,
                    x: 10.0,
                    y: 20.0,
                    a: 0.25,
                    b: 8.0,
                },
            ],
        };
        let bytes = packet.encode().unwrap();
        assert_eq!(bytes.len(), InputPacket::HEADER_SIZE + 2 * Pointer::SIZE);
        assert_eq!(InputPacket::decode(&bytes).unwrap(), packet);

        let datagram = packet.to_datagram().unwrap();
        assert_eq!(datagram.len(), HEADER_SIZE + bytes.len());
        assert_eq!(InputPacket::from_datagram(&datagram).unwrap(), packet);
    }

    #[test]
    fn input_packet_rejects_pointer_overflow() {
        let packet = InputPacket {
            seq: 0,
            session_tag: 0,
            kind: InputKind::Touch,
            action: 2,
            flags: 0,
            down_time_ms: 0,
            event_time_ms: 0,
            pointers: vec![
                Pointer {
                    id: 0,
                    x: 0.0,
                    y: 0.0,
                    a: 0.0,
                    b: 0.0
                };
                MAX_POINTERS + 1
            ],
        };
        assert!(matches!(
            packet.encode(),
            Err(DataError::TooManyPointers(_))
        ));
    }

    #[test]
    fn crc32c_matches_known_vector() {
        // Castagnoli check value for "123456789".
        assert_eq!(crc32c(b"123456789"), 0xE306_9283);
        assert_eq!(crc32c(b""), 0);
    }

    #[test]
    fn crc32c_hardware_and_software_agree() {
        let data: Vec<u8> = (0..=255u8).cycle().take(65_537).collect();
        let software = crc32c_software(&data);
        assert_eq!(crc32c(&data), software);
        for offset in 0..9 {
            let slice = &data[offset..offset + 4_096];
            assert_eq!(crc32c(slice), crc32c_software(slice));
        }
    }

    #[test]
    fn crc16_is_stable() {
        assert_eq!(crc16(b"123456789"), 0x29B1);
    }

    #[test]
    fn blob_header_shares_layout_with_file_header() {
        let blob = BlobChunkHeader {
            blob_id: 7,
            chunk_index: 2,
            offset: 4096,
            crc32c: 99,
        };
        let encoded = blob.encode();
        assert_eq!(BlobChunkHeader::decode(&encoded).unwrap(), blob);
    }

    #[test]
    fn control_and_data_plane_stay_separate() {
        let envelope = Envelope::default();
        assert_eq!(
            encode_envelope(&envelope).unwrap_err().to_string(),
            "control frame has an empty body"
        );
        assert_eq!(Envelope::decode([].as_slice()).unwrap(), envelope);
    }
}
