//! PC screen stream (PC to phone).
//!
//! The desktop opens one unidirectional stream per control session and writes
//! `PC_SCREEN_FRAME` frames: an 8-byte header (width, height, sequence) and
//! one JPEG picture. `PC_SCREEN_EOS` ends the stream. The timestamp field of
//! the frame header holds the stream id from `PcScreenResponse`.

use crate::error::NetError;
use crate::stream_io::read_frame;
use core_proto::dataplane::{FrameHeader, MsgType, HEADER_SIZE};
use core_proto::MAX_VIDEO_PAYLOAD;
use quinn::Connection;

/// Bytes before the JPEG data in a `PC_SCREEN_FRAME` payload.
pub const FRAME_HEADER: usize = 8;

/// One picture of the PC screen.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PcFrame {
    /// Increments with every new picture.
    pub seq: u32,
    /// Picture width in pixels.
    pub width: u16,
    /// Picture height in pixels.
    pub height: u16,
    /// JPEG bytes.
    pub jpeg: Vec<u8>,
}

/// One message of the PC screen stream.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PcStreamMessage {
    /// One picture of the PC screen.
    Frame(PcFrame),
    /// End of the stream.
    End {
        /// Reason flags from the sender.
        flags: u32,
    },
}

/// Serialize the payload of one `PC_SCREEN_FRAME`.
pub fn encode_frame(frame: &PcFrame) -> Result<Vec<u8>, NetError> {
    if frame.width == 0 || frame.height == 0 {
        return Err(NetError::InvalidField("pc frame size"));
    }
    if frame.jpeg.is_empty() || frame.jpeg.len() > MAX_VIDEO_PAYLOAD - FRAME_HEADER {
        return Err(NetError::InvalidField("pc frame payload"));
    }
    let mut out = Vec::with_capacity(FRAME_HEADER + frame.jpeg.len());
    out.extend_from_slice(&frame.width.to_le_bytes());
    out.extend_from_slice(&frame.height.to_le_bytes());
    out.extend_from_slice(&frame.seq.to_le_bytes());
    out.extend_from_slice(&frame.jpeg);
    Ok(out)
}

/// Parse the payload of one `PC_SCREEN_FRAME`.
pub fn decode_frame(payload: &[u8]) -> Result<PcFrame, NetError> {
    if payload.len() <= FRAME_HEADER {
        return Err(NetError::UnexpectedMessage("pc screen frame is too short"));
    }
    let width = u16::from_le_bytes([payload[0], payload[1]]);
    let height = u16::from_le_bytes([payload[2], payload[3]]);
    let seq = u32::from_le_bytes([payload[4], payload[5], payload[6], payload[7]]);
    if width == 0 || height == 0 {
        return Err(NetError::UnexpectedMessage("pc screen frame has no size"));
    }
    Ok(PcFrame {
        seq,
        width,
        height,
        jpeg: payload[FRAME_HEADER..].to_vec(),
    })
}

/// Writes the PC screen to the phone.
#[derive(Debug)]
pub struct PcScreenSender {
    send: quinn::SendStream,
    stream_id: u32,
}

impl PcScreenSender {
    /// Open the PC screen uni-stream. Every frame carries `stream_id`.
    pub async fn open(connection: &Connection, stream_id: u32) -> Result<Self, NetError> {
        let send = connection.open_uni().await.map_err(NetError::Connection)?;
        // Replies and the text cursor go before a large picture.
        let _ = send.set_priority(-1);
        Ok(Self { send, stream_id })
    }

    /// Id that the phone uses to recognise this stream.
    #[must_use]
    pub fn stream_id(&self) -> u32 {
        self.stream_id
    }

    /// Send one picture.
    pub async fn send_frame(&mut self, frame: &PcFrame) -> Result<(), NetError> {
        let payload = encode_frame(frame)?;
        let mut header = FrameHeader::new(MsgType::PcScreenFrame, u64::from(self.stream_id), 0);
        header.payload_len =
            u32::try_from(payload.len()).map_err(|_| NetError::InvalidField("payload_len"))?;
        let mut buffer = Vec::with_capacity(HEADER_SIZE + payload.len());
        buffer.extend_from_slice(&header.encode());
        buffer.extend_from_slice(&payload);
        self.send.write_chunk(bytes::Bytes::from(buffer)).await?;
        Ok(())
    }

    /// Signal the end of the stream and close it.
    pub async fn finish(mut self) -> Result<(), NetError> {
        let header = FrameHeader::new(MsgType::PcScreenEos, 0, 0);
        self.send.write_all(&header.encode()).await?;
        self.send.finish().map_err(|_| NetError::ChannelClosed)?;
        Ok(())
    }
}

/// Reads the PC screen on the phone.
#[derive(Debug)]
pub struct PcScreenReceiver {
    recv: quinn::RecvStream,
    first: Option<PcFrame>,
}

impl PcScreenReceiver {
    /// Accept the PC's screen uni-stream with this id and wait for its first
    /// picture.
    ///
    /// Streams arrive in the order they were opened. One that belongs to an
    /// earlier request, or that ended without a picture, is skipped: taking it
    /// would leave the phone one stream behind until it reconnects. An id of 0
    /// comes from a desktop that does not send ids, and accepts any stream.
    pub async fn accept(connection: &Connection, stream_id: u32) -> Result<Self, NetError> {
        loop {
            let mut recv = connection.accept_uni().await.map_err(NetError::Connection)?;
            let (header, payload) = match read_frame(&mut recv).await {
                Ok(frame) => frame,
                Err(NetError::Read(quinn::ReadError::ConnectionLost(error))) => {
                    return Err(NetError::Connection(error));
                }
                Err(_) => continue,
            };
            let ours = stream_id == 0 || header.pts_us == u64::from(stream_id);
            if header.msg_type == MsgType::PcScreenFrame && ours {
                let first = Some(decode_frame(&payload)?);
                return Ok(Self { recv, first });
            }
        }
    }

    /// Read the next message, or `None` at a clean end of stream.
    pub async fn next_message(&mut self) -> Result<Option<PcStreamMessage>, NetError> {
        if let Some(frame) = self.first.take() {
            return Ok(Some(PcStreamMessage::Frame(frame)));
        }
        let (header, payload) = match read_frame(&mut self.recv).await {
            Ok(frame) => frame,
            Err(NetError::ReadExact) => return Ok(None),
            Err(err) => return Err(err),
        };
        match header.msg_type {
            MsgType::PcScreenFrame => {
                Ok(Some(PcStreamMessage::Frame(decode_frame(&payload)?)))
            }
            MsgType::PcScreenEos => Ok(Some(PcStreamMessage::End {
                flags: header.flags,
            })),
            _ => Err(NetError::UnexpectedMessage("expected pc screen frame")),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample() -> PcFrame {
        PcFrame {
            seq: 7,
            width: 1280,
            height: 720,
            jpeg: vec![0xFF, 0xD8, 0xFF, 0xE0, 1, 2, 3, 0xFF, 0xD9],
        }
    }

    #[test]
    fn frame_round_trips() {
        let frame = sample();
        let payload = encode_frame(&frame).unwrap();
        assert_eq!(&payload[..8], &[0x00, 0x05, 0xD0, 0x02, 0x07, 0x00, 0x00, 0x00]);
        assert_eq!(decode_frame(&payload).unwrap(), frame);
    }

    #[test]
    fn rejects_bad_frames() {
        assert!(encode_frame(&PcFrame { width: 0, height: 10, seq: 0, jpeg: vec![1] }).is_err());
        assert!(encode_frame(&PcFrame { width: 10, height: 10, seq: 0, jpeg: Vec::new() }).is_err());
        assert!(decode_frame(&[1, 2, 3]).is_err());
        assert!(decode_frame(&[0; FRAME_HEADER]).is_err());
        let mut zero = encode_frame(&sample()).unwrap();
        zero[0] = 0;
        zero[1] = 0;
        assert!(decode_frame(&zero).is_err());
    }

    #[test]
    fn data_plane_header_accepts_a_pc_frame() {
        let frame = sample();
        let payload = encode_frame(&frame).unwrap();
        let mut header = FrameHeader::new(MsgType::PcScreenFrame, 0, 0);
        header.payload_len = u32::try_from(payload.len()).unwrap();
        let decoded = FrameHeader::decode(&header.encode()).unwrap();
        assert_eq!(decoded.msg_type, MsgType::PcScreenFrame);
        assert_eq!(decoded.payload_len as usize, payload.len());
    }
}
