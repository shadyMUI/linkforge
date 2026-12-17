//! Input datagrams and the reliable fallback (ARCHITECTURE §7.4).

use crate::error::NetError;
use core_proto::dataplane::{crc16, InputPacket};
use core_proto::{envelope, Envelope, KeyAction, KeyInput, ReliableInput, TextInput};
use quinn::Connection;

/// Session tag embedded in every input packet.
#[must_use]
pub fn session_tag(session_id: &str) -> u16 {
    crc16(session_id.as_bytes())
}

/// Send a touch/scroll/rotate datagram. Drops are acceptable: the next packet
/// supersedes a lost one.
pub fn send_input(connection: &Connection, packet: &InputPacket) -> Result<(), NetError> {
    let datagram = packet.to_datagram()?;
    connection
        .send_datagram(datagram)
        .map_err(|err| NetError::Crypto(format!("datagram send failed: {err}")))
}

/// Receive the next input datagram (phone side).
pub async fn recv_input(connection: &Connection) -> Result<InputPacket, NetError> {
    let datagram = connection.read_datagram().await?;
    Ok(InputPacket::from_datagram(datagram.as_ref())?)
}

/// Envelope for a key press that must not be lost.
///
/// `session_tag` is `crc16(display_session_id)` so the phone can route the key
/// to the right window; 0 means the full-screen session.
#[must_use]
pub fn key_envelope(
    session_tag: u16,
    keycode: u32,
    action: KeyAction,
    meta_state: u32,
    seq: u32,
) -> Envelope {
    Envelope {
        msg_id: 0,
        reply_to: 0,
        status: None,
        body: Some(envelope::Body::ReliableInput(ReliableInput {
            kind: Some(core_proto::reliable_input::Kind::Key(KeyInput {
                keycode,
                action: action as i32,
                meta_state,
                repeat: 0,
            })),
            seq,
            session_tag: u32::from(session_tag),
        })),
    }
}

/// Envelope for an IME commit on one display session.
#[must_use]
pub fn text_envelope(session_tag: u16, text: &str, seq: u32) -> Envelope {
    Envelope {
        msg_id: 0,
        reply_to: 0,
        status: None,
        body: Some(envelope::Body::ReliableInput(ReliableInput {
            kind: Some(core_proto::reliable_input::Kind::Text(TextInput {
                text: text.to_owned(),
            })),
            seq,
            session_tag: u32::from(session_tag),
        })),
    }
}

/// Envelope for a scroll gesture that must not be lost (discrete wheel steps).
#[must_use]
pub fn scroll_envelope(
    session_tag: u16,
    x: f32,
    y: f32,
    dx: f32,
    dy: f32,
    seq: u32,
) -> Envelope {
    Envelope {
        msg_id: 0,
        reply_to: 0,
        status: None,
        body: Some(envelope::Body::ReliableInput(ReliableInput {
            kind: Some(core_proto::reliable_input::Kind::Scroll(
                core_proto::ScrollInput { x, y, dx, dy },
            )),
            seq,
            session_tag: u32::from(session_tag),
        })),
    }
}
