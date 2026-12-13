//! ADB message packet codec.
//!
//! Every ADB message is a 24-byte little-endian header followed by a payload:
//!
//! ```text
//! command | arg0 | arg1 | data_length | data_crc32 | magic
//! ```
//!
//! `magic` is the bitwise complement of `command` and the checksum is the
//! wrapping sum of the payload bytes.

use crate::error::AdbError;
use crate::transport::Transport;

/// Host opens the connection.
pub const A_CNXN: u32 = 0x4e58_4e43;
/// Authentication exchange.
pub const A_AUTH: u32 = 0x4854_5541;
/// Open a stream.
pub const A_OPEN: u32 = 0x4e45_504f;
/// Stream accepted.
pub const A_OKAY: u32 = 0x5941_4b4f;
/// Stream closed.
pub const A_CLSE: u32 = 0x4553_4c43;
/// Stream data.
pub const A_WRTE: u32 = 0x4554_5257;
/// Sync service banner (unused by this client).
pub const A_SYNC: u32 = 0x434e_5953;

/// ADB protocol version used by current phones.
pub const A_VERSION: u32 = 0x0100_0001;

/// Largest payload this client accepts. Newer phones negotiate 256 KiB.
pub const MAX_PAYLOAD: usize = 256 * 1024;

/// One ADB message.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Message {
    /// Message type, one of the `A_*` constants.
    pub command: u32,
    /// First argument; meaning depends on `command`.
    pub arg0: u32,
    /// Second argument; meaning depends on `command`.
    pub arg1: u32,
    /// Message body.
    pub payload: Vec<u8>,
}

impl Message {
    /// Build a message.
    pub fn new(command: u32, arg0: u32, arg1: u32, payload: Vec<u8>) -> Self {
        Self {
            command,
            arg0,
            arg1,
            payload,
        }
    }

    /// ADB checksum: wrapping sum of all payload bytes.
    pub fn checksum(payload: &[u8]) -> u32 {
        payload
            .iter()
            .fold(0u32, |sum, byte| sum.wrapping_add(u32::from(*byte)))
    }

    /// Encode the header and payload.
    pub fn encode(&self) -> Result<Vec<u8>, AdbError> {
        if self.payload.len() > MAX_PAYLOAD {
            return Err(AdbError::Protocol(format!(
                "payload of {} bytes exceeds the {} byte limit",
                self.payload.len(),
                MAX_PAYLOAD
            )));
        }
        let mut out = Vec::with_capacity(24 + self.payload.len());
        out.extend_from_slice(&self.command.to_le_bytes());
        out.extend_from_slice(&self.arg0.to_le_bytes());
        out.extend_from_slice(&self.arg1.to_le_bytes());
        out.extend_from_slice(&(self.payload.len() as u32).to_le_bytes());
        out.extend_from_slice(&Self::checksum(&self.payload).to_le_bytes());
        out.extend_from_slice(&(!self.command).to_le_bytes());
        out.extend_from_slice(&self.payload);
        Ok(out)
    }

    /// Decode a header and its payload.
    pub fn decode(header: &[u8; 24], payload: Vec<u8>) -> Result<Self, AdbError> {
        let command = read_u32(&header[0..4]);
        let arg0 = read_u32(&header[4..8]);
        let arg1 = read_u32(&header[8..12]);
        let length = read_u32(&header[12..16]) as usize;
        let checksum = read_u32(&header[16..20]);
        let magic = read_u32(&header[20..24]);

        if magic != !command {
            return Err(AdbError::Protocol("bad packet magic".into()));
        }
        if length != payload.len() {
            return Err(AdbError::Protocol(format!(
                "header says {length} bytes, got {}",
                payload.len()
            )));
        }
        // Current adbd versions send 0 in `data_check` for every packet: the
        // field is kept only for compatibility, and only older devices fill
        // it. Accept the computed sum when it is present, and 0 otherwise.
        let computed = Self::checksum(&payload);
        if checksum != 0 && checksum != computed {
            return Err(AdbError::Protocol("bad packet checksum".into()));
        }
        Ok(Self {
            command,
            arg0,
            arg1,
            payload,
        })
    }
}

fn read_u32(bytes: &[u8]) -> u32 {
    let mut value = [0u8; 4];
    value.copy_from_slice(bytes);
    u32::from_le_bytes(value)
}

/// Read one message from a transport.
pub async fn read_message(transport: &mut dyn Transport) -> Result<Message, AdbError> {
    let mut header = [0u8; 24];
    transport.read_exact(&mut header).await?;
    let length = read_u32(&header[12..16]) as usize;
    if length > MAX_PAYLOAD {
        return Err(AdbError::Protocol(format!(
            "peer announced {length} bytes, over the {MAX_PAYLOAD} byte limit"
        )));
    }
    let mut payload = vec![0u8; length];
    transport.read_exact(&mut payload).await?;
    Message::decode(&header, payload)
}

/// Write one message to a transport.
pub async fn write_message(
    transport: &mut dyn Transport,
    message: &Message,
) -> Result<(), AdbError> {
    transport.write_all(&message.encode()?).await?;
    Ok(())
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    #[test]
    fn round_trip() {
        let message = Message::new(A_OPEN, 7, 0, b"shell,v2,raw:id\0".to_vec());
        let bytes = message.encode().unwrap();
        assert_eq!(bytes.len(), 24 + message.payload.len());
        let mut header = [0u8; 24];
        header.copy_from_slice(&bytes[..24]);
        let decoded = Message::decode(&header, bytes[24..].to_vec()).unwrap();
        assert_eq!(decoded, message);
    }

    #[test]
    fn rejects_bad_magic() {
        let message = Message::new(A_OKAY, 1, 2, vec![]);
        let mut bytes = message.encode().unwrap();
        bytes[20] ^= 0xff;
        let mut header = [0u8; 24];
        header.copy_from_slice(&bytes[..24]);
        assert!(Message::decode(&header, vec![]).is_err());
    }

    #[test]
    fn rejects_bad_checksum() {
        let message = Message::new(A_WRTE, 1, 2, b"hello".to_vec());
        let mut bytes = message.encode().unwrap();
        bytes[16] ^= 0x01;
        let mut header = [0u8; 24];
        header.copy_from_slice(&bytes[..24]);
        assert!(Message::decode(&header, b"hello".to_vec()).is_err());
    }

    #[test]
    fn accepts_zero_checksum_from_current_adbd() {
        let message = Message::new(A_OKAY, 1, 2, b"hello".to_vec());
        let mut bytes = message.encode().unwrap();
        bytes[16..20].copy_from_slice(&0u32.to_le_bytes());
        let mut header = [0u8; 24];
        header.copy_from_slice(&bytes[..24]);
        let decoded = Message::decode(&header, b"hello".to_vec()).unwrap();
        assert_eq!(decoded, message);
    }

    #[test]
    fn rejects_oversize_payload() {
        let message = Message::new(A_WRTE, 1, 2, vec![0u8; MAX_PAYLOAD + 1]);
        assert!(message.encode().is_err());
    }
}
