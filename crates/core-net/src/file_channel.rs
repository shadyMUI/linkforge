//! File and blob transfers over ephemeral bi-streams (ARCHITECTURE §5.5, §7.3).
//!
//! Each file owns one bi-stream: `FILE_BEGIN`, N × `FILE_CHUNK`, `FILE_END`.
//! Every chunk carries a CRC32C for fast corruption detection; the file root is
//! a BLAKE3 hash sent in `FILE_END` and checked by the receiver.

use crate::error::NetError;
use crate::stream_io::read_frame;
use core_crypto::{IntegrityCheck, IntegrityHasher};
use core_proto::dataplane::{
    chunk_flags, crc32c, BlobChunkHeader, FileBegin, FileChunkHeader, FrameHeader, MsgType,
};
use core_proto::{MAX_CLIPBOARD_IMAGE_BYTES, MAX_FILE_PAYLOAD};
use quinn::Connection;
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::Arc;

/// Default chunk size: 1 MiB of data plus a 32-byte sub-header.
pub const DEFAULT_CHUNK_SIZE: usize = 1024 * 1024;

/// Max chunk size that still fits [`MAX_FILE_PAYLOAD`].
pub const MAX_CHUNK_SIZE: usize = MAX_FILE_PAYLOAD - FileChunkHeader::SIZE;

/// Largest file [`accept_file`] keeps in memory.
pub const MAX_FILE_BYTES: usize = 256 * 1024 * 1024;

/// Sends files of one transfer, possibly on several streams in parallel.
#[derive(Debug, Clone)]
pub struct FileSender {
    connection: Connection,
    transfer_id: u128,
    chunk_size: usize,
    chunk_counter: Arc<AtomicU32>,
}

impl FileSender {
    /// Create a sender for one transfer.
    #[must_use]
    pub fn new(connection: Connection, transfer_id: u128) -> Self {
        Self {
            connection,
            transfer_id,
            chunk_size: DEFAULT_CHUNK_SIZE,
            chunk_counter: Arc::new(AtomicU32::new(0)),
        }
    }

    /// Override the chunk size (clamped to 64 KiB..=1 MiB).
    #[must_use]
    pub fn with_chunk_size(mut self, chunk_size: usize) -> Self {
        self.chunk_size = chunk_size.clamp(64 * 1024, MAX_CHUNK_SIZE);
        self
    }

    /// Transfer identifier.
    #[must_use]
    pub const fn transfer_id(&self) -> u128 {
        self.transfer_id
    }

    /// Send one file on its own stream and return its integrity root.
    pub async fn send_file(
        &self,
        file_index: u32,
        relative_path: &str,
        data: &[u8],
    ) -> Result<IntegrityCheck, NetError> {
        let (mut send, _recv) = self.connection.open_bi().await.map_err(NetError::Connection)?;

        let begin = FileBegin {
            transfer_id: self.transfer_id,
            file_index,
            relative_path: relative_path.to_owned(),
        }
        .encode()?;
        write_frame(&mut send, MsgType::FileBegin, 0, 0, &begin).await?;

        let mut hasher = IntegrityHasher::new();
        let mut offset = 0usize;
        while offset < data.len() {
            let end = (offset + self.chunk_size).min(data.len());
            let chunk = &data[offset..end];
            hasher.update(chunk);

            let is_last = end == data.len();
            let flags = if is_last {
                chunk_flags::LAST_IN_FILE | chunk_flags::LAST_IN_TRANSFER
            } else {
                0
            };
            let chunk_index = self.chunk_counter.fetch_add(1, Ordering::Relaxed);
            let sub = FileChunkHeader {
                transfer_id: self.transfer_id,
                chunk_index,
                offset: offset as u64,
                crc32c: crc32c(chunk),
            };

            let mut payload = Vec::with_capacity(FileChunkHeader::SIZE + chunk.len());
            payload.extend_from_slice(&sub.encode());
            payload.extend_from_slice(chunk);
            write_frame(&mut send, MsgType::FileChunk, offset as u64, flags, &payload).await?;
            offset = end;
        }

        let integrity = hasher.finalize();
        let mut end_payload = Vec::with_capacity(2 + 32);
        end_payload.extend_from_slice(&(file_index as u16).to_le_bytes());
        end_payload.extend_from_slice(
            &hex::decode(&integrity.root_hex)
                .map_err(|_| NetError::InvalidField("integrity root"))?,
        );
        write_frame(&mut send, MsgType::FileEnd, 0, 0, &end_payload).await?;
        send.finish().map_err(|_| NetError::ChannelClosed)?;
        Ok(integrity)
    }

    /// Send a blob (thumbnail, full media, clipboard image).
    pub async fn send_blob(&self, blob_id: u128, data: &[u8]) -> Result<IntegrityCheck, NetError> {
        let (mut send, _recv) = self.connection.open_bi().await.map_err(NetError::Connection)?;
        let mut hasher = IntegrityHasher::new();
        let mut offset = 0usize;
        let mut chunk_index = 0u32;
        while offset < data.len() {
            let end = (offset + self.chunk_size).min(data.len());
            let chunk = &data[offset..end];
            hasher.update(chunk);
            let flags = if end == data.len() {
                chunk_flags::LAST_IN_TRANSFER
            } else {
                0
            };
            let sub = BlobChunkHeader {
                blob_id,
                chunk_index,
                offset: offset as u64,
                crc32c: crc32c(chunk),
            };
            let mut payload = Vec::with_capacity(BlobChunkHeader::SIZE + chunk.len());
            payload.extend_from_slice(&sub.encode());
            payload.extend_from_slice(chunk);
            write_frame(&mut send, MsgType::BlobChunk, offset as u64, flags, &payload).await?;
            offset = end;
            chunk_index += 1;
        }
        send.finish().map_err(|_| NetError::ChannelClosed)?;
        Ok(hasher.finalize())
    }
}

/// A file received from the peer.
#[derive(Debug)]
pub struct ReceivedFile {
    /// Transfer identifier from `FILE_BEGIN`.
    pub transfer_id: u128,
    /// Index into the offer.
    pub file_index: u32,
    /// Relative path, UTF-8.
    pub relative_path: String,
    /// File bytes.
    pub data: Vec<u8>,
    /// Verified BLAKE3 root.
    pub integrity: IntegrityCheck,
}

/// Accept one file from the peer's next bi-stream.
pub async fn accept_file(connection: &Connection) -> Result<ReceivedFile, NetError> {
    let (_send, mut recv) = connection.accept_bi().await.map_err(NetError::Connection)?;

    let (header, begin_payload) = read_frame(&mut recv).await?;
    if header.msg_type != MsgType::FileBegin {
        return Err(NetError::UnexpectedMessage("expected FILE_BEGIN"));
    }
    let begin = FileBegin::decode(&begin_payload)?;

    let mut data = Vec::new();
    let mut hasher = IntegrityHasher::new();
    let mut expected_offset = 0u64;

    let (end_index, root) = loop {
        let (header, payload) = read_frame(&mut recv).await?;
        match header.msg_type {
            MsgType::FileChunk => {
                let sub = FileChunkHeader::decode(&payload)?;
                if sub.transfer_id != begin.transfer_id {
                    return Err(NetError::UnexpectedMessage("chunk for another transfer"));
                }
                if sub.offset != expected_offset {
                    return Err(NetError::InvalidField("non-contiguous chunk offset"));
                }
                let chunk = &payload[FileChunkHeader::SIZE..];
                if data.len().saturating_add(chunk.len()) > MAX_FILE_BYTES {
                    return Err(NetError::InvalidField("file too large"));
                }
                if crc32c(chunk) != sub.crc32c {
                    return Err(NetError::Integrity("chunk CRC32C mismatch".into()));
                }
                hasher.update(chunk);
                data.extend_from_slice(chunk);
                expected_offset += chunk.len() as u64;
            }
            MsgType::FileEnd => {
                if payload.len() != 34 {
                    return Err(NetError::UnexpectedMessage("malformed FILE_END"));
                }
                break (
                    u16::from_le_bytes([payload[0], payload[1]]),
                    hex::encode(&payload[2..]),
                );
            }
            other => {
                return Err(NetError::UnexpectedMessage(match other {
                    MsgType::VideoConfig => "unexpected video frame on file stream",
                    _ => "unexpected frame on file stream",
                }))
            }
        }
    };

    let integrity = hasher.finalize();
    integrity.verify(&root)?;
    if end_index != begin.file_index as u16 {
        return Err(NetError::UnexpectedMessage("FILE_END index mismatch"));
    }

    Ok(ReceivedFile {
        transfer_id: begin.transfer_id,
        file_index: begin.file_index,
        relative_path: begin.relative_path,
        data,
        integrity,
    })
}

/// Blob id derived from a BLAKE3 root: its first 16 bytes as a little-endian
/// u128.
#[must_use]
pub fn blob_id_from_root(root_hex: &str) -> Option<u128> {
    let bytes = hex::decode(root_hex).ok()?;
    let first: [u8; 16] = bytes.get(..16)?.try_into().ok()?;
    Some(u128::from_le_bytes(first))
}

/// Accept the blob `blob_id` of `expected_len` bytes.
///
/// A stream with another id belongs to an announcement that nobody waits for
/// any more, so it is skipped.
pub async fn accept_blob(
    connection: &Connection,
    blob_id: u128,
    expected_len: usize,
) -> Result<Vec<u8>, NetError> {
    if expected_len > MAX_CLIPBOARD_IMAGE_BYTES {
        return Err(NetError::InvalidField("blob length"));
    }
    loop {
        let (_send, mut recv) = connection.accept_bi().await.map_err(NetError::Connection)?;
        let (header, payload) = read_frame(&mut recv).await?;
        if header.msg_type != MsgType::BlobChunk {
            return Err(NetError::UnexpectedMessage("expected BLOB_CHUNK"));
        }
        if BlobChunkHeader::decode(&payload)?.blob_id == blob_id {
            return read_blob(&mut recv, blob_id, expected_len, payload).await;
        }
    }
}

/// Read the rest of a blob whose first chunk is `payload`.
async fn read_blob(
    recv: &mut quinn::RecvStream,
    blob_id: u128,
    expected_len: usize,
    mut payload: Vec<u8>,
) -> Result<Vec<u8>, NetError> {
    let mut data = Vec::with_capacity(expected_len);
    let mut expected_offset = 0u64;
    loop {
        let sub = BlobChunkHeader::decode(&payload)?;
        if sub.blob_id != blob_id {
            return Err(NetError::InvalidField("blob id"));
        }
        if sub.offset != expected_offset {
            return Err(NetError::InvalidField("non-contiguous blob offset"));
        }
        let chunk = &payload[BlobChunkHeader::SIZE..];
        if crc32c(chunk) != sub.crc32c {
            return Err(NetError::Integrity("blob CRC32C mismatch".into()));
        }
        data.extend_from_slice(chunk);
        expected_offset += chunk.len() as u64;
        if data.len() >= expected_len {
            break;
        }
        let (header, next) = read_frame(recv).await?;
        if header.msg_type != MsgType::BlobChunk {
            return Err(NetError::UnexpectedMessage("expected BLOB_CHUNK"));
        }
        payload = next;
    }
    if data.len() != expected_len {
        return Err(NetError::Integrity(format!(
            "blob length {} does not match offer {expected_len}",
            data.len()
        )));
    }
    Ok(data)
}

async fn write_frame(
    send: &mut quinn::SendStream,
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
    // `write_chunk` takes ownership of the buffer and avoids an extra copy
    // inside quinn.
    send.write_chunk(bytes::Bytes::from(buffer)).await?;
    Ok(())
}
