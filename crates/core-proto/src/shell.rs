//! UID 2000 shell socket framing (ARCHITECTURE §7.5).
//!
//! ```text
//! u32 LE body_len | u8 frame_type | body[body_len - 1]
//! ```
//!
//! The first frame must be a [`ShellFrameType::Message`] carrying
//! `ShellMessage.hello`; [`ShellFrame::is_hello`] checks that before the
//! companion forwards anything else.

use crate::{MAX_SHELL_BODY, MAX_VIDEO_PAYLOAD};
use bytes::{BufMut, BytesMut};
use prost::Message;

/// Frame kinds used on the abstract `linkforge_shell` socket.
#[repr(u8)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ShellFrameType {
    /// `ShellMessage` protobuf, including the mandatory hello.
    Message = 0x01,
    /// `VideoConfig` layout from §7.2.
    VideoConfig = 0x02,
    /// `u64 pts_us | u32 flags | u32 len | NAL bytes`.
    VideoNal = 0x03,
    /// Raw `InputPacket` payload, no 17-byte header.
    InputPacket = 0x04,
    /// `u32 fps | u32 bitrate_kbps | u32 dropped | u32 encode_ms`.
    Stats = 0x05,
    /// Clipboard event only.
    Clipboard = 0x06,
    /// Empty keepalive.
    Keepalive = 0x7F,
}

impl ShellFrameType {
    /// Parse a raw byte.
    pub fn from_u8(value: u8) -> Option<Self> {
        Some(match value {
            0x01 => Self::Message,
            0x02 => Self::VideoConfig,
            0x03 => Self::VideoNal,
            0x04 => Self::InputPacket,
            0x05 => Self::Stats,
            0x06 => Self::Clipboard,
            0x7F => Self::Keepalive,
            _ => return None,
        })
    }
}

/// One decoded shell frame.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ShellFrame {
    /// Frame kind.
    pub frame_type: ShellFrameType,
    /// Frame body (without the type byte).
    pub body: Vec<u8>,
}

impl ShellFrame {
    /// Build a frame.
    pub fn new(frame_type: ShellFrameType, body: Vec<u8>) -> Self {
        Self { frame_type, body }
    }

    /// Encode into `u32 LE body_len | type | body`.
    pub fn encode(&self) -> Result<Vec<u8>, ShellFrameError> {
        let body_len = self
            .body
            .len()
            .checked_add(1)
            .ok_or(ShellFrameError::TooLarge(usize::MAX))?;
        if body_len > MAX_SHELL_BODY {
            return Err(ShellFrameError::TooLarge(self.body.len()));
        }
        let mut out = BytesMut::with_capacity(4 + body_len);
        out.put_u32_le(body_len as u32);
        out.put_u8(self.frame_type as u8);
        out.extend_from_slice(&self.body);
        Ok(out.to_vec())
    }

    /// Decode one complete encoded frame. Extra trailing bytes are an error:
    /// the socket reader owns the boundary.
    pub fn decode(bytes: &[u8]) -> Result<Self, ShellFrameError> {
        if bytes.len() < 5 {
            return Err(ShellFrameError::Truncated {
                needed: 5,
                available: bytes.len(),
            });
        }
        let body_len = u32::from_le_bytes([bytes[0], bytes[1], bytes[2], bytes[3]]) as usize;
        if body_len == 0 {
            return Err(ShellFrameError::Empty);
        }
        if body_len > MAX_SHELL_BODY {
            return Err(ShellFrameError::TooLarge(body_len));
        }
        if bytes.len() != 4 + body_len {
            return Err(ShellFrameError::Truncated {
                needed: 4 + body_len,
                available: bytes.len(),
            });
        }
        let frame_type =
            ShellFrameType::from_u8(bytes[4]).ok_or(ShellFrameError::UnknownType(bytes[4]))?;
        Ok(Self {
            frame_type,
            body: bytes[5..].to_vec(),
        })
    }

    /// Read the `u32 LE` body length from the start of a buffer without
    /// consuming it. The caller then waits for `4 + len` bytes.
    pub fn peek_body_len(bytes: &[u8]) -> Result<usize, ShellFrameError> {
        if bytes.len() < 4 {
            return Err(ShellFrameError::Truncated {
                needed: 4,
                available: bytes.len(),
            });
        }
        let body_len = u32::from_le_bytes([bytes[0], bytes[1], bytes[2], bytes[3]]) as usize;
        if body_len == 0 {
            return Err(ShellFrameError::Empty);
        }
        if body_len > MAX_SHELL_BODY {
            return Err(ShellFrameError::TooLarge(body_len));
        }
        Ok(body_len)
    }

    /// True when this frame is the mandatory `ShellMessage.hello`.
    pub fn is_hello(&self) -> bool {
        if self.frame_type != ShellFrameType::Message {
            return false;
        }
        crate::ShellMessage::decode(self.body.as_slice())
            .map(|message| matches!(message.body, Some(crate::shell_message::Body::Hello(_))))
            .unwrap_or(false)
    }
}

/// Encode a `ShellMessage` into a message frame.
pub fn encode_shell_message(message: &crate::ShellMessage) -> Result<Vec<u8>, ShellFrameError> {
    let body = message.encode_to_vec();
    ShellFrame::new(ShellFrameType::Message, body).encode()
}

/// Encode a `VIDEO_NAL` shell frame body (`u64 pts | u32 flags | u32 len | NAL`).
pub fn encode_video_nal(pts_us: u64, flags: u32, nal: &[u8]) -> Result<Vec<u8>, ShellFrameError> {
    if nal.len() > MAX_VIDEO_PAYLOAD {
        return Err(ShellFrameError::TooLarge(nal.len()));
    }
    let mut out = BytesMut::with_capacity(16 + nal.len());
    out.put_u64_le(pts_us);
    out.put_u32_le(flags);
    out.put_u32_le(nal.len() as u32);
    out.extend_from_slice(nal);
    Ok(out.to_vec())
}

/// Decode a `VIDEO_NAL` shell frame body.
pub fn decode_video_nal(body: &[u8]) -> Result<(u64, u32, &[u8]), ShellFrameError> {
    if body.len() < 16 {
        return Err(ShellFrameError::Truncated {
            needed: 16,
            available: body.len(),
        });
    }
    let pts_us =
        u64::from_le_bytes(
            body[0..8]
                .try_into()
                .map_err(|_| ShellFrameError::Truncated {
                    needed: 8,
                    available: body.len(),
                })?,
        );
    let flags =
        u32::from_le_bytes(
            body[8..12]
                .try_into()
                .map_err(|_| ShellFrameError::Truncated {
                    needed: 12,
                    available: body.len(),
                })?,
        );
    let len =
        u32::from_le_bytes(
            body[12..16]
                .try_into()
                .map_err(|_| ShellFrameError::Truncated {
                    needed: 16,
                    available: body.len(),
                })?,
        ) as usize;
    let end = 16usize
        .checked_add(len)
        .ok_or(ShellFrameError::TooLarge(usize::MAX))?;
    if body.len() != end {
        return Err(ShellFrameError::Truncated {
            needed: end,
            available: body.len(),
        });
    }
    Ok((pts_us, flags, &body[16..]))
}

/// Shell framing errors.
#[derive(Debug, thiserror::Error)]
pub enum ShellFrameError {
    /// Fewer bytes than the header or the declared body.
    #[error("truncated shell frame: need {needed} bytes, have {available}")]
    Truncated {
        /// Bytes needed.
        needed: usize,
        /// Bytes available.
        available: usize,
    },
    /// Declared body is zero.
    #[error("shell frame has an empty body")]
    Empty,
    /// Body exceeds [`MAX_SHELL_BODY`].
    #[error("shell frame body of {0} bytes exceeds the limit")]
    TooLarge(usize),
    /// Unknown frame type byte.
    #[error("unknown shell frame type 0x{0:02x}")]
    UnknownType(u8),
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::shell_message::Body as ShellBody;
    use crate::{ShellHello, ShellMessage};

    fn hello_frame() -> ShellFrame {
        let message = ShellMessage {
            body: Some(ShellBody::Hello(ShellHello {
                token: "a".repeat(64),
                companion_fp: "b".repeat(64),
                transport: "abstract".to_owned(),
                protocol_version: 1,
            })),
        };
        ShellFrame::new(ShellFrameType::Message, message.encode_to_vec())
    }

    #[test]
    fn round_trip_frame() {
        let frame = hello_frame();
        let encoded = frame.encode().unwrap();
        let announced = u32::from_le_bytes(encoded[0..4].try_into().unwrap()) as usize;
        assert_eq!(announced, encoded.len() - 4);
        assert_eq!(ShellFrame::decode(&encoded).unwrap(), frame);
        assert!(ShellFrame::decode(&encoded).unwrap().is_hello());
        assert_eq!(ShellFrame::peek_body_len(&encoded).unwrap(), announced);
    }

    #[test]
    fn keepalive_is_empty_but_valid() {
        let frame = ShellFrame::new(ShellFrameType::Keepalive, Vec::new());
        let encoded = frame.encode().unwrap();
        assert_eq!(encoded.len(), 5);
        assert_eq!(ShellFrame::decode(&encoded).unwrap(), frame);
        assert!(!frame.is_hello());
    }

    #[test]
    fn rejects_unknown_type() {
        let mut encoded = ShellFrame::new(ShellFrameType::Keepalive, Vec::new())
            .encode()
            .unwrap();
        encoded[4] = 0xAA;
        assert!(matches!(
            ShellFrame::decode(&encoded),
            Err(ShellFrameError::UnknownType(0xAA))
        ));
    }

    #[test]
    fn video_nal_roundtrip() {
        let body = encode_video_nal(1_234, 1, &[0, 0, 0, 1, 0x65]).unwrap();
        let (pts, flags, nal) = decode_video_nal(&body).unwrap();
        assert_eq!(pts, 1_234);
        assert_eq!(flags, 1);
        assert_eq!(nal, &[0, 0, 0, 1, 0x65]);
    }

    #[test]
    fn encode_shell_message_wraps_message_frame() {
        let message = ShellMessage {
            body: Some(ShellBody::Ping(crate::ShellPing { sent_at_unix_ms: 5 })),
        };
        let encoded = encode_shell_message(&message).unwrap();
        let frame = ShellFrame::decode(&encoded).unwrap();
        assert_eq!(frame.frame_type, ShellFrameType::Message);
        assert!(!frame.is_hello());
        assert_eq!(
            ShellMessage::decode(frame.body.as_slice()).unwrap(),
            message
        );
    }
}
