//! ADB sync service: push files, stat and list.
//!
//! After `OPEN sync:` the stream carries a small binary protocol:
//!
//! ```text
//! SEND <len> <path>   DATA <len> <bytes>...   DONE <mtime>
//! OKAY <0>            FAIL <len> <message>
//! ```

use crate::error::AdbError;
use crate::AdbConnection;

/// Maximum bytes in one `DATA` chunk.
pub const SYNC_DATA_MAX: usize = 64 * 1024;

/// A remote file entry.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct FileStat {
    /// Unix mode bits.
    pub mode: u32,
    /// Size in bytes.
    pub size: u32,
    /// Modification time, seconds since the Unix epoch.
    pub mtime: u32,
}

/// File mode sent with `SEND`: regular file, owner read/write, others read.
pub const DEFAULT_MODE: u32 = 0o100_644;

/// `SEND` request header.
///
/// The spec is `<path>,<mode>` with no NUL byte. adbd splits it at the last
/// comma and reads the mode as decimal text. A spec without a comma is
/// rejected with `missing , in ID_SEND_V1`.
pub fn send_request(path: &str, mode: u32) -> Vec<u8> {
    let spec = format!("{path},{mode}");
    let mut out = Vec::with_capacity(8 + spec.len());
    out.extend_from_slice(b"SEND");
    out.extend_from_slice(&(spec.len() as u32).to_le_bytes());
    out.extend_from_slice(spec.as_bytes());
    out
}

/// `STAT` request header: the path alone, with no NUL byte.
pub fn stat_request(path: &str) -> Vec<u8> {
    let mut out = Vec::with_capacity(8 + path.len());
    out.extend_from_slice(b"STAT");
    out.extend_from_slice(&(path.len() as u32).to_le_bytes());
    out.extend_from_slice(path.as_bytes());
    out
}

/// One `DATA` chunk.
pub fn data_chunk(bytes: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(8 + bytes.len());
    out.extend_from_slice(b"DATA");
    out.extend_from_slice(&(bytes.len() as u32).to_le_bytes());
    out.extend_from_slice(bytes);
    out
}

/// `DONE` with the file modification time.
pub fn done(mtime: u32) -> Vec<u8> {
    let mut out = Vec::with_capacity(8);
    out.extend_from_slice(b"DONE");
    out.extend_from_slice(&mtime.to_le_bytes());
    out
}

/// Parse an `OKAY` or `FAIL` reply.
pub fn parse_status(reply: &[u8]) -> Result<(), AdbError> {
    if reply.len() >= 8 && &reply[..4] == b"OKAY" {
        return Ok(());
    }
    if reply.len() >= 8 && &reply[..4] == b"FAIL" {
        let length = u32::from_le_bytes([reply[4], reply[5], reply[6], reply[7]]) as usize;
        let end = (8 + length).min(reply.len());
        let message = String::from_utf8_lossy(&reply[8..end]).to_string();
        return Err(AdbError::Rejected(message));
    }
    Err(AdbError::Protocol("bad sync status reply".into()))
}

/// Parse a `STAT` reply.
pub fn parse_stat(reply: &[u8]) -> Result<FileStat, AdbError> {
    if reply.len() < 16 || &reply[..4] != b"STAT" {
        return Err(AdbError::Protocol("bad STAT reply".into()));
    }
    Ok(FileStat {
        mode: u32::from_le_bytes([reply[4], reply[5], reply[6], reply[7]]),
        size: u32::from_le_bytes([reply[8], reply[9], reply[10], reply[11]]),
        mtime: u32::from_le_bytes([reply[12], reply[13], reply[14], reply[15]]),
    })
}

/// Push `data` to `remote` over an open connection.
pub async fn push(
    connection: &mut AdbConnection,
    remote: &str,
    data: &[u8],
    mtime: u32,
) -> Result<(), AdbError> {
    let stream = connection.open_stream("sync:").await?;
    connection
        .write_stream(&stream, &send_request(remote, DEFAULT_MODE))
        .await?;
    for chunk in data.chunks(SYNC_DATA_MAX) {
        connection
            .write_stream(&stream, &data_chunk(chunk))
            .await?;
        // The phone speaks before the end only to report a failure.
        if connection.has_unread(&stream) {
            break;
        }
    }
    if !connection.has_unread(&stream) {
        connection.write_stream(&stream, &done(mtime)).await?;
    }

    let reply = read_status(connection, &stream).await?;
    connection.close_stream(&stream).await?;
    parse_status(&reply)
}

async fn read_status(
    connection: &mut AdbConnection,
    stream: &crate::Stream,
) -> Result<Vec<u8>, AdbError> {
    let mut reply = Vec::new();
    while reply.len() < 8 {
        match connection.read_stream(stream).await? {
            Some(payload) => reply.extend_from_slice(&payload),
            None => break,
        }
    }
    if reply.len() >= 8 && &reply[..4] == b"FAIL" {
        let length = u32::from_le_bytes([reply[4], reply[5], reply[6], reply[7]]) as usize;
        while reply.len() < 8 + length {
            match connection.read_stream(stream).await? {
                Some(payload) => reply.extend_from_slice(&payload),
                None => break,
            }
        }
    }
    Ok(reply)
}

/// Read the metadata of a remote file.
pub async fn stat(connection: &mut AdbConnection, remote: &str) -> Result<FileStat, AdbError> {
    let stream = connection.open_stream("sync:").await?;
    connection
        .write_stream(&stream, &stat_request(remote))
        .await?;
    let mut reply = Vec::new();
    while reply.len() < 16 {
        match connection.read_stream(&stream).await? {
            Some(payload) => reply.extend_from_slice(&payload),
            None => break,
        }
    }
    connection.close_stream(&stream).await?;
    parse_stat(&reply)
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    #[test]
    fn send_header_layout() {
        let header = send_request("/data/local/tmp/x.dex", DEFAULT_MODE);
        assert_eq!(&header[..4], b"SEND");
        let spec = "/data/local/tmp/x.dex,33188";
        assert_eq!(
            u32::from_le_bytes(header[4..8].try_into().unwrap()) as usize,
            spec.len()
        );
        assert_eq!(&header[8..], spec.as_bytes(), "path,mode and no NUL byte");
    }

    #[test]
    fn stat_header_holds_the_path_alone() {
        let header = stat_request("/data/local/tmp/x.dex");
        assert_eq!(&header[..4], b"STAT");
        assert_eq!(
            u32::from_le_bytes(header[4..8].try_into().unwrap()) as usize,
            "/data/local/tmp/x.dex".len()
        );
        assert_eq!(&header[8..], b"/data/local/tmp/x.dex");
    }

    #[test]
    fn data_chunk_layout() {
        let chunk = data_chunk(b"abc");
        assert_eq!(&chunk[..4], b"DATA");
        assert_eq!(u32::from_le_bytes(chunk[4..8].try_into().unwrap()), 3);
        assert_eq!(&chunk[8..], b"abc");
    }

    #[test]
    fn status_okay_and_fail() {
        parse_status(b"OKAY\0\0\0\0").unwrap();
        let mut fail = Vec::from(*b"FAIL");
        fail.extend_from_slice(&5u32.to_le_bytes());
        fail.extend_from_slice(b"nope!");
        assert!(parse_status(&fail).is_err());
    }

    #[test]
    fn stat_reply() {
        let mut reply = Vec::from(*b"STAT");
        reply.extend_from_slice(&0o100644u32.to_le_bytes());
        reply.extend_from_slice(&123u32.to_le_bytes());
        reply.extend_from_slice(&456u32.to_le_bytes());
        let stat = parse_stat(&reply).unwrap();
        assert_eq!(stat.mode, 0o100644);
        assert_eq!(stat.size, 123);
        assert_eq!(stat.mtime, 456);
    }
}
