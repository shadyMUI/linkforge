//! Remote input from the desktop mirror window (ARCHITECTURE §7.4).
//!
//! Touch and wheel events arrive as unreliable QUIC datagrams. This module
//! reads them, drops packets that arrive after a newer one for the same
//! display, and turns the rest into [`SessionEvent`]s for Kotlin. Keys and
//! text travel on the reliable control channel and are mapped in
//! `session_event`. Every event carries the display session tag so several
//! Pro Mode windows can share one phone session.

use core_net::input_channel::recv_input;
use core_net::Session;
use core_proto::dataplane::{InputKind, InputPacket};
use std::collections::HashMap;
use std::sync::Arc;

use crate::{SessionEvent, SessionListener};

/// Rejects datagrams that arrive after a newer one.
///
/// Sequence numbers are 16-bit and wrap, so "newer" means "less than half the
/// number space ahead". Each display session has its own sequence space.
#[derive(Debug, Default)]
pub(crate) struct SeqGate {
    last: HashMap<u16, u16>,
}

impl SeqGate {
    /// True when `seq` is newer than every sequence number seen so far for
    /// `tag`.
    pub(crate) fn accept(&mut self, tag: u16, seq: u16) -> bool {
        let newer = match self.last.get(&tag) {
            None => true,
            Some(&last) => {
                let ahead = seq.wrapping_sub(last);
                ahead != 0 && ahead < 0x8000
            }
        };
        if newer {
            self.last.insert(tag, seq);
        }
        newer
    }
}

/// Map one datagram to an event; `None` for packets Kotlin does not act on.
pub(crate) fn packet_event(packet: &InputPacket) -> Option<SessionEvent> {
    let pointer = packet.pointers.first();
    match packet.kind {
        InputKind::Touch => {
            if packet.pointers.is_empty() {
                return None;
            }
            Some(SessionEvent::Touch {
                session_tag: packet.session_tag,
                action: packet.action,
                pointers: packet
                    .pointers
                    .iter()
                    .map(|pointer| crate::TouchPoint {
                        id: pointer.id,
                        x: pointer.x,
                        y: pointer.y,
                    })
                    .collect(),
                event_time_ms: packet.event_time_ms,
            })
        }
        InputKind::Scroll => {
            let pointer = pointer?;
            Some(SessionEvent::Scroll {
                session_tag: packet.session_tag,
                x: pointer.x,
                y: pointer.y,
                dx: pointer.a,
                dy: pointer.b,
            })
        }
        // Rotation needs Pro Mode; Base Mode cannot rotate the display.
        InputKind::Rotate => None,
    }
}

/// Forward input datagrams to `listener` until the connection closes.
pub(crate) async fn pump(session: Arc<Session>, listener: Arc<dyn SessionListener>) {
    let mut gate = SeqGate::default();
    loop {
        let packet = match recv_input(&session.connection).await {
            Ok(packet) => packet,
            Err(core_net::NetError::Connection(_)) | Err(core_net::NetError::ChannelClosed) => {
                break;
            }
            Err(error) => {
                tracing::debug!(%error, "input datagram rejected");
                if session.control.is_closed() {
                    break;
                }
                continue;
            }
        };
        if !gate.accept(packet.session_tag, packet.seq) {
            continue;
        }
        if let Some(event) = packet_event(&packet) {
            listener.on_event(event);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use core_proto::dataplane::Pointer;

    #[test]
    fn gate_drops_late_and_duplicate_packets() {
        let mut gate = SeqGate::default();
        assert!(gate.accept(1, 10));
        assert!(gate.accept(1, 11));
        assert!(!gate.accept(1, 11));
        assert!(!gate.accept(1, 9));
        assert!(gate.accept(1, 20));
    }

    #[test]
    fn gate_keeps_one_sequence_space_per_display() {
        let mut gate = SeqGate::default();
        assert!(gate.accept(1, 10));
        assert!(gate.accept(2, 1));
        assert!(!gate.accept(2, 0));
        assert!(gate.accept(1, 11));
    }

    #[test]
    fn gate_accepts_wrap_around() {
        let mut gate = SeqGate::default();
        assert!(gate.accept(7, u16::MAX - 1));
        assert!(gate.accept(7, u16::MAX));
        assert!(gate.accept(7, 0));
        assert!(gate.accept(7, 1));
        assert!(!gate.accept(7, u16::MAX));
    }

    #[test]
    fn maps_touch_and_scroll() {
        let pointer = Pointer {
            id: 0,
            x: 100.0,
            y: 200.0,
            a: -3.0,
            b: 48.0,
        };
        let touch = InputPacket {
            seq: 1,
            session_tag: 7,
            kind: InputKind::Touch,
            action: 2,
            flags: 0,
            down_time_ms: 5,
            event_time_ms: 9,
            pointers: vec![pointer],
        };
        match packet_event(&touch) {
            Some(SessionEvent::Touch {
                session_tag,
                action,
                pointers,
                event_time_ms,
            }) => {
                assert_eq!((session_tag, action, event_time_ms), (7, 2, 9));
                assert_eq!(pointers.len(), 1);
                assert_eq!(pointers[0].id, 0);
                assert!(
                    (pointers[0].x - 100.0).abs() < f32::EPSILON
                        && (pointers[0].y - 200.0).abs() < f32::EPSILON
                );
            }
            other => panic!("unexpected {other:?}"),
        }
        let scroll = InputPacket {
            kind: InputKind::Scroll,
            ..touch.clone()
        };
        match packet_event(&scroll) {
            Some(SessionEvent::Scroll {
                session_tag,
                dx,
                dy,
                ..
            }) => {
                assert_eq!(session_tag, 7);
                assert!((dx + 3.0).abs() < f32::EPSILON && (dy - 48.0).abs() < f32::EPSILON);
            }
            other => panic!("unexpected {other:?}"),
        }
        let rotate = InputPacket {
            kind: InputKind::Rotate,
            pointers: Vec::new(),
            ..touch
        };
        assert!(packet_event(&rotate).is_none());
    }
}
