//! Small helpers for reading fixed-size data-plane frames.

use crate::error::NetError;
use core_proto::dataplane::{FrameHeader, HEADER_SIZE};

/// Fill `buffer` completely or fail.
pub(crate) async fn read_exact(
    recv: &mut quinn::RecvStream,
    buffer: &mut [u8],
) -> Result<(), NetError> {
    let mut filled = 0usize;
    while filled < buffer.len() {
        let chunk = recv
            .read_chunk(buffer.len() - filled, true)
            .await?
            .ok_or(NetError::ReadExact)?;
        let bytes = chunk.bytes.as_ref();
        if bytes.len() > buffer.len() - filled {
            return Err(NetError::InvalidField("over-long chunk"));
        }
        buffer[filled..filled + bytes.len()].copy_from_slice(bytes);
        filled += bytes.len();
    }
    Ok(())
}

/// Read one complete data-plane frame.
pub(crate) async fn read_frame(
    recv: &mut quinn::RecvStream,
) -> Result<(FrameHeader, Vec<u8>), NetError> {
    let mut header_buf = [0u8; HEADER_SIZE];
    read_exact(recv, &mut header_buf).await?;
    let header = FrameHeader::decode(&header_buf)?;
    let mut payload = vec![0u8; header.payload_len as usize];
    read_exact(recv, &mut payload).await?;
    Ok((header, payload))
}
