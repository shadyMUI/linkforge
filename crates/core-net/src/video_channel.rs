//! Video uni-stream (ARCHITECTURE §7.2).
//!
//! The phone opens one unidirectional stream per display session and writes a
//! `VIDEO_CONFIG` frame followed by `VIDEO_NAL` frames. The desktop only reads.

use crate::error::NetError;
use crate::stream_io::read_frame;
use core_proto::dataplane::{video_flags, FrameHeader, MsgType, VideoConfig};
use core_proto::MAX_VIDEO_PAYLOAD;
use quinn::Connection;

/// One decoded video message.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum VideoMessage {
    /// Encoder configuration for the session.
    Config(VideoConfig),
    /// One Annex-B access unit.
    Frame {
        /// Presentation timestamp in microseconds.
        pts_us: u64,
        /// `video_flags` bits.
        flags: u32,
        /// Annex-B NAL bytes.
        nal: Vec<u8>,
    },
    /// End of the stream with a reason code.
    End {
        /// Reason flags from the sender.
        flags: u32,
    },
}

/// Writes a display session's video to the desktop.
#[derive(Debug)]
pub struct VideoSender {
    send: quinn::SendStream,
    config_sent: bool,
}

impl VideoSender {
    /// Open the video uni-stream.
    pub async fn open(connection: &Connection) -> Result<Self, NetError> {
        let send = connection.open_uni().await.map_err(NetError::Connection)?;
        Ok(Self {
            send,
            config_sent: false,
        })
    }

    /// Send the session's codec configuration. Must be the first frame.
    pub async fn send_config(&mut self, config: &VideoConfig) -> Result<(), NetError> {
        let payload = config.encode()?;
        self.write_frame(MsgType::VideoConfig, 0, 0, &payload).await?;
        self.config_sent = true;
        Ok(())
    }

    /// Send one frame.
    pub async fn send_frame(
        &mut self,
        pts_us: u64,
        flags: u32,
        nal: &[u8],
    ) -> Result<(), NetError> {
        if !self.config_sent {
            return Err(NetError::UnexpectedMessage("send VIDEO_CONFIG first"));
        }
        if nal.len() > MAX_VIDEO_PAYLOAD {
            return Err(NetError::InvalidField("video frame payload"));
        }
        self.write_frame(MsgType::VideoNal, pts_us, flags, nal).await
    }

    /// Signal the end of the session and close the stream.
    pub async fn finish(mut self, reason_flags: u32) -> Result<(), NetError> {
        let header = FrameHeader {
            msg_type: MsgType::VideoEos,
            pts_us: 0,
            flags: reason_flags | video_flags::END_OF_STREAM,
            payload_len: 0,
        };
        self.send.write_all(&header.encode()).await?;
        self.send.finish().map_err(|_| NetError::ChannelClosed)?;
        Ok(())
    }

    async fn write_frame(
        &mut self,
        msg_type: MsgType,
        pts_us: u64,
        flags: u32,
        payload: &[u8],
    ) -> Result<(), NetError> {
        let mut header = FrameHeader::new(msg_type, pts_us, flags);
        header.payload_len =
            u32::try_from(payload.len()).map_err(|_| NetError::InvalidField("payload_len"))?;
        let mut buffer = Vec::with_capacity(core_proto::dataplane::HEADER_SIZE + payload.len());
        buffer.extend_from_slice(&header.encode());
        buffer.extend_from_slice(payload);
        self.send.write_chunk(bytes::Bytes::from(buffer)).await?;
        Ok(())
    }
}

/// Reads a phone's display session.
#[derive(Debug)]
pub struct VideoReceiver {
    recv: quinn::RecvStream,
}

impl VideoReceiver {
    /// Drop the streams that wait in the queue, and return how many there were.
    ///
    /// Call this before a display request: a stream that nobody accepted, for
    /// example after a timeout, would be taken for the new one. Dropping it
    /// also tells the phone to stop sending.
    pub fn discard_waiting(connection: &Connection) -> usize {
        let mut context = std::task::Context::from_waker(std::task::Waker::noop());
        let mut discarded = 0;
        loop {
            let accept = std::pin::pin!(connection.accept_uni());
            match std::future::Future::poll(accept, &mut context) {
                std::task::Poll::Ready(Ok(_)) => discarded += 1,
                _ => return discarded,
            }
        }
    }

    /// Accept the phone's video uni-stream.
    pub async fn accept(connection: &Connection) -> Result<Self, NetError> {
        let recv = connection.accept_uni().await.map_err(NetError::Connection)?;
        Ok(Self { recv })
    }

    /// Read the next message, or `None` at a clean end of stream.
    pub async fn next_message(&mut self) -> Result<Option<VideoMessage>, NetError> {
        let (header, payload) = match read_frame(&mut self.recv).await {
            Ok(frame) => frame,
            Err(NetError::ReadExact) => return Ok(None),
            Err(err) => return Err(err),
        };
        match header.msg_type {
            MsgType::VideoConfig => Ok(Some(VideoMessage::Config(VideoConfig::decode(&payload)?))),
            MsgType::VideoNal => Ok(Some(VideoMessage::Frame {
                pts_us: header.pts_us,
                flags: header.flags,
                nal: payload,
            })),
            MsgType::VideoEos => Ok(Some(VideoMessage::End {
                flags: header.flags,
            })),
            _ => Err(NetError::UnexpectedMessage("expected video frame")),
        }
    }
}
