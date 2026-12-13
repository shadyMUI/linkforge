//! ADB shell v2 and host services.
//!
//! `shell,v2,raw:<command>` returns a stream of packets:
//!
//! ```text
//! u8 id | u32 LE length | payload
//! ```
//!
//! `id` 1 is stdout, 2 is stderr and 3 is the exit code.

use crate::error::AdbError;
use crate::AdbConnection;

/// One shell v2 packet.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ShellPacket {
    /// 1 stdout, 2 stderr, 3 exit.
    pub id: u8,
    /// Packet body.
    pub payload: Vec<u8>,
}

/// Result of a shell command.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ShellOutput {
    /// Standard output.
    pub stdout: Vec<u8>,
    /// Standard error.
    pub stderr: Vec<u8>,
    /// Exit code, 0 when the phone did not send one.
    pub exit_code: u8,
}

/// Service name for a shell v2 command.
pub fn command_service(command: &str) -> String {
    format!("shell,v2,raw:{command}")
}

/// Parse one packet from the front of `buffer`.
///
/// Returns the packet and the number of bytes consumed, or `None` when more
/// bytes are needed.
pub fn parse_packet(buffer: &[u8]) -> Result<Option<(ShellPacket, usize)>, AdbError> {
    if buffer.len() < 5 {
        return Ok(None);
    }
    let id = buffer[0];
    let length = u32::from_le_bytes([buffer[1], buffer[2], buffer[3], buffer[4]]) as usize;
    if length > 4 * 1024 * 1024 {
        return Err(AdbError::Protocol("shell packet is too large".into()));
    }
    let total = 5 + length;
    if buffer.len() < total {
        return Ok(None);
    }
    Ok(Some((
        ShellPacket {
            id,
            payload: buffer[5..total].to_vec(),
        },
        total,
    )))
}

/// Run a command and collect its output.
pub async fn exec(
    connection: &mut AdbConnection,
    command: &str,
) -> Result<ShellOutput, AdbError> {
    let stream = connection.open_stream(&command_service(command)).await?;
    let mut buffer = Vec::new();
    let mut stdout = Vec::new();
    let mut stderr = Vec::new();
    let mut exit_code = None;

    while let Some(payload) = connection.read_stream(&stream).await? {
        buffer.extend_from_slice(&payload);
        while let Some((packet, used)) = parse_packet(&buffer)? {
            buffer.drain(..used);
            match packet.id {
                1 => stdout.extend_from_slice(&packet.payload),
                2 => stderr.extend_from_slice(&packet.payload),
                3 => exit_code = packet.payload.first().copied(),
                _ => {}
            }
        }
    }
    connection.close_stream(&stream).await?;

    Ok(ShellOutput {
        stdout,
        stderr,
        exit_code: exit_code.unwrap_or(0),
    })
}

/// Ask the phone to restart adbd in TCP mode.
pub async fn activate_tcpip(connection: &mut AdbConnection, port: u16) -> Result<(), AdbError> {
    let service = format!("tcpip:{port}");
    let stream = connection.open_stream(&service).await?;
    let mut reply = Vec::new();
    while let Some(payload) = connection.read_stream(&stream).await? {
        reply.extend_from_slice(&payload);
    }
    connection.close_stream(&stream).await?;
    let text = String::from_utf8_lossy(&reply);
    if text.contains("cannot") || text.contains("error") {
        return Err(AdbError::Rejected(text.trim().to_string()));
    }
    Ok(())
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    #[test]
    fn service_name() {
        assert_eq!(command_service("id"), "shell,v2,raw:id");
    }

    #[test]
    fn parses_a_complete_packet() {
        let mut bytes = vec![1u8];
        bytes.extend_from_slice(&3u32.to_le_bytes());
        bytes.extend_from_slice(b"abc");
        let (packet, used) = parse_packet(&bytes).unwrap().unwrap();
        assert_eq!(packet.id, 1);
        assert_eq!(packet.payload, b"abc");
        assert_eq!(used, 8);
    }

    #[test]
    fn waits_for_more_bytes() {
        let bytes = [1u8, 5, 0, 0, 0, b'a'];
        assert!(parse_packet(&bytes).unwrap().is_none());
    }

    #[test]
    fn rejects_oversize_packet() {
        let mut bytes = vec![1u8];
        bytes.extend_from_slice(&(5u32 * 1024 * 1024).to_le_bytes());
        assert!(parse_packet(&bytes).is_err());
    }
}
