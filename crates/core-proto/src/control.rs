//! Control-plane framing: `u32` big-endian length + protobuf `Envelope`.
//!
//! One control bi-stream carries every request, response and event for the
//! lifetime of a connection (ARCHITECTURE §5.2, §5.3).

use crate::{Envelope, MAX_CONTROL_MESSAGE};
use prost::Message;
use tokio::io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt};

/// Errors raised while reading or writing control frames.
#[derive(Debug, thiserror::Error)]
pub enum FrameError {
    /// The underlying stream failed.
    #[error("control stream I/O failed: {0}")]
    Io(#[from] std::io::Error),
    /// The peer announced a frame larger than [`MAX_CONTROL_MESSAGE`].
    #[error("control frame of {0} bytes exceeds the {MAX_CONTROL_MESSAGE} byte limit")]
    TooLarge(usize),
    /// The peer announced a zero-length frame.
    #[error("control frame has an empty body")]
    Empty,
    /// The protobuf body could not be decoded.
    #[error("control frame protobuf decode failed: {0}")]
    Decode(#[from] prost::DecodeError),
    /// The envelope could not be encoded.
    #[error("control frame protobuf encode failed: {0}")]
    Encode(#[from] prost::EncodeError),
}

/// Encode an envelope and write it as one length-prefixed frame.
pub async fn write_envelope<W>(writer: &mut W, envelope: &Envelope) -> Result<(), FrameError>
where
    W: AsyncWrite + Unpin,
{
    let body_len = envelope.encoded_len();
    if body_len == 0 {
        return Err(FrameError::Empty);
    }
    if body_len > MAX_CONTROL_MESSAGE {
        return Err(FrameError::TooLarge(body_len));
    }

    let mut frame = Vec::with_capacity(4 + body_len);
    frame.extend_from_slice(&(body_len as u32).to_be_bytes());
    envelope.encode(&mut frame)?;

    writer.write_all(&frame).await?;
    writer.flush().await?;
    Ok(())
}

/// Read exactly one length-prefixed envelope.
///
/// A clean EOF *before* any length byte maps to `Ok(None)`; an EOF in the
/// middle of a frame is an [`FrameError::Io`] error with
/// [`std::io::ErrorKind::UnexpectedEof`], because a half frame is a protocol
/// violation.
pub async fn read_envelope<R>(reader: &mut R) -> Result<Option<Envelope>, FrameError>
where
    R: AsyncRead + Unpin,
{
    let mut len_buf = [0u8; 4];
    let first = reader.read(&mut len_buf).await?;
    if first == 0 {
        return Ok(None);
    }
    reader.read_exact(&mut len_buf[first..]).await?;

    let body_len = u32::from_be_bytes(len_buf) as usize;
    if body_len == 0 {
        return Err(FrameError::Empty);
    }
    if body_len > MAX_CONTROL_MESSAGE {
        return Err(FrameError::TooLarge(body_len));
    }

    let mut body = vec![0u8; body_len];
    reader.read_exact(&mut body).await?;
    Ok(Some(Envelope::decode(body.as_slice())?))
}

/// Write an envelope to an in-memory buffer (used by tests and by the shell
/// facade). Returns the framed bytes.
pub fn encode_envelope(envelope: &Envelope) -> Result<Vec<u8>, FrameError> {
    let body_len = envelope.encoded_len();
    if body_len == 0 {
        return Err(FrameError::Empty);
    }
    if body_len > MAX_CONTROL_MESSAGE {
        return Err(FrameError::TooLarge(body_len));
    }
    let mut frame = Vec::with_capacity(4 + body_len);
    frame.extend_from_slice(&(body_len as u32).to_be_bytes());
    envelope.encode(&mut frame)?;
    Ok(frame)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{AuthProof, Ping, Status};

    fn sample_envelope() -> Envelope {
        Envelope {
            msg_id: 7,
            reply_to: 0,
            status: Some(Status {
                code: crate::ErrorCode::Ok as i32,
                message: "fine".to_owned(),
            }),
            body: Some(crate::envelope::Body::Ping(Ping {
                sent_at_unix_ms: 1_700_000_000_000,
            })),
        }
    }

    #[test]
    fn encode_has_big_endian_length_prefix() {
        let frame = encode_envelope(&sample_envelope()).unwrap();
        let announced = u32::from_be_bytes(frame[0..4].try_into().unwrap()) as usize;
        assert_eq!(announced, frame.len() - 4);
    }

    #[tokio::test]
    async fn round_trip_through_duplex() {
        let (mut a, mut b) = tokio::io::duplex(4096);
        let sent = sample_envelope();
        let writer = tokio::spawn(async move { write_envelope(&mut a, &sent).await });
        let received = read_envelope(&mut b).await.unwrap().unwrap();
        writer.await.unwrap().unwrap();
        assert_eq!(received.msg_id, 7);
        assert!(matches!(
            received.body,
            Some(crate::envelope::Body::Ping(_))
        ));
    }

    #[tokio::test]
    async fn rejects_empty_frame() {
        let (mut a, mut b) = tokio::io::duplex(64);
        a.write_all(&0u32.to_be_bytes()).await.unwrap();
        let err = read_envelope(&mut b).await.unwrap_err();
        assert!(matches!(err, FrameError::Empty));
    }

    #[tokio::test]
    async fn rejects_oversized_frame_before_allocating() {
        let (mut a, mut b) = tokio::io::duplex(64);
        let announced = (MAX_CONTROL_MESSAGE as u32 + 1).to_be_bytes();
        a.write_all(&announced).await.unwrap();
        let err = read_envelope(&mut b).await.unwrap_err();
        assert!(matches!(err, FrameError::TooLarge(_)));
    }

    #[test]
    fn auth_proof_roundtrip() {
        let envelope = Envelope {
            msg_id: 1,
            reply_to: 0,
            status: None,
            body: Some(crate::envelope::Body::AuthProof(AuthProof {
                proof: vec![9u8; 32],
                peer_id: "0011aabb".to_owned(),
            })),
        };
        let frame = encode_envelope(&envelope).unwrap();
        let body = &frame[4..];
        let decoded = Envelope::decode(body).unwrap();
        assert_eq!(decoded, envelope);
    }
}
