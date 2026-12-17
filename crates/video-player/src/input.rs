//! Pointer, scroll and key mapping from winit events to LinkForge input.
//!
//! Touch and scroll travel as `INPUT_PACKET` datagrams. Keys and text travel
//! on the reliable control plane (`ReliableInput`), because an IME commit or a
//! key press must never be lost (ARCHITECTURE §7.4).

use std::sync::atomic::{AtomicU16, Ordering};

use core_proto::dataplane::{InputKind, InputPacket, Pointer};
use winit::keyboard::{Key, NamedKey};

/// Android `ACTION_DOWN`.
pub const ACTION_DOWN: u8 = 0;
/// Android `ACTION_UP`.
pub const ACTION_UP: u8 = 1;
/// Android `ACTION_MOVE`.
pub const ACTION_MOVE: u8 = 2;
/// Android `ACTION_CANCEL`.
pub const ACTION_CANCEL: u8 = 3;

/// Android `META_SHIFT_ON`.
pub const META_SHIFT_ON: u32 = 0x01;
/// Android `META_ALT_ON`.
pub const META_ALT_ON: u32 = 0x02;
/// Android `META_CTRL_ON`.
pub const META_CTRL_ON: u32 = 0x1000;
/// Android `META_META_ON`.
pub const META_META_ON: u32 = 0x10000;

/// A key press or release for the reliable control plane.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct KeyInput {
    /// Android key code.
    pub keycode: u32,
    /// True for a press, false for a release.
    pub pressed: bool,
    /// True when the operating system repeats the key.
    pub repeat: bool,
    /// Android meta state bits, for example Ctrl+C.
    pub meta_state: u32,
}

/// One input event produced by the window.
#[derive(Debug, Clone, PartialEq)]
pub enum InputEvent {
    /// Unreliable touch/scroll/rotate datagram.
    Packet(InputPacket),
    /// Reliable key event.
    Key(KeyInput),
    /// Reliable text commit, for example from an IME.
    Text(String),
    /// Ask the phone to turn its display off or back on.
    ScreenPower(bool),
}

/// Receives every input event from the window.
pub trait InputSink: Send + Sync {
    /// Deliver one event. The sink decides between a datagram and the control
    /// plane; it must not block the window thread.
    fn send(&self, event: InputEvent);
}

/// Geometry that maps window pixels to encoder pixels.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Viewport {
    /// Window width in physical pixels.
    pub window_width: f32,
    /// Window height in physical pixels.
    pub window_height: f32,
    /// Encoder width in pixels.
    pub video_width: f32,
    /// Encoder height in pixels.
    pub video_height: f32,
    /// Display rotation divided by 90 (0..=3).
    pub rotation: u8,
}

impl Viewport {
    /// Size of the video as it appears on screen, after rotation.
    pub fn display_size(&self) -> (f32, f32) {
        if self.rotation % 2 == 1 {
            (self.video_height, self.video_width)
        } else {
            (self.video_width, self.video_height)
        }
    }

    /// Pixels per encoder pixel for a letterboxed fit.
    pub fn scale(&self) -> f32 {
        let (width, height) = self.display_size();
        let x = if width > 0.0 {
            self.window_width / width
        } else {
            0.0
        };
        let y = if height > 0.0 {
            self.window_height / height
        } else {
            0.0
        };
        x.min(y)
    }

    /// Map a window position to encoder pixels, clamped to the video edges.
    ///
    /// Multi-finger gestures use this: a finger may leave the picture while
    /// the gesture continues, and Android needs a point on the screen.
    pub fn map_clamped(&self, x: f32, y: f32) -> Option<(f32, f32)> {
        let (display_width, display_height) = self.display_size();
        let scale = self.scale();
        if !scale.is_finite() || scale <= 0.0 {
            return None;
        }
        let drawn_width = display_width * scale;
        let drawn_height = display_height * scale;
        let offset_x = (self.window_width - drawn_width) * 0.5;
        let offset_y = (self.window_height - drawn_height) * 0.5;
        let u = ((x - offset_x) / drawn_width).clamp(0.0, 1.0);
        let v = ((y - offset_y) / drawn_height).clamp(0.0, 1.0);
        let (encoder_u, encoder_v) = encoder_uv(u, v, self.rotation);
        Some((encoder_u * self.video_width, encoder_v * self.video_height))
    }

    /// Map a window position to encoder pixels.
    ///
    /// Returns `None` when the position is on the letterbox bars or on a
    /// degenerate viewport.
    pub fn map(&self, x: f32, y: f32) -> Option<(f32, f32)> {
        let (display_width, display_height) = self.display_size();
        let scale = self.scale();
        if !scale.is_finite() || scale <= 0.0 {
            return None;
        }
        let drawn_width = display_width * scale;
        let drawn_height = display_height * scale;
        let offset_x = (self.window_width - drawn_width) * 0.5;
        let offset_y = (self.window_height - drawn_height) * 0.5;
        let u = (x - offset_x) / drawn_width;
        let v = (y - offset_y) / drawn_height;
        if !(0.0..=1.0).contains(&u) || !(0.0..=1.0).contains(&v) {
            return None;
        }
        let (encoder_u, encoder_v) = encoder_uv(u, v, self.rotation);
        Some((encoder_u * self.video_width, encoder_v * self.video_height))
    }

    /// Map a movement in window pixels to encoder pixels.
    ///
    /// Call this only where [`Viewport::map`] gave a point: the scale is then
    /// positive.
    fn map_delta(&self, dx: f32, dy: f32) -> (f32, f32) {
        let scale = self.scale();
        let (dx, dy) = (dx / scale, dy / scale);
        match self.rotation % 4 {
            1 => (-dy, dx),
            2 => (-dx, -dy),
            3 => (dy, -dx),
            _ => (dx, dy),
        }
    }
}

/// Display UV to encoder UV, the inverse of the shader rotation.
pub fn encoder_uv(u: f32, v: f32, rotation: u8) -> (f32, f32) {
    match rotation % 4 {
        1 => (1.0 - v, u),
        2 => (1.0 - u, 1.0 - v),
        3 => (v, 1.0 - u),
        _ => (u, v),
    }
}

/// Encoder UV to display UV, the same mapping as the fragment shader.
pub fn display_uv(u: f32, v: f32, rotation: u8) -> (f32, f32) {
    match rotation % 4 {
        1 => (v, 1.0 - u),
        2 => (1.0 - u, 1.0 - v),
        3 => (1.0 - v, u),
        _ => (u, v),
    }
}

/// Last sequence number sent, shared by every mirror window.
///
/// The phone drops late packets with one filter for the whole session. The
/// numbers must go on when the window is closed and opened again, or the phone
/// takes the new packets for old ones and ignores them.
static LAST_SEQ: AtomicU16 = AtomicU16::new(0);

/// Turns pointer events into `InputPacket` values.
#[derive(Debug)]
pub struct InputMapper {
    session_tag: u16,
    viewport: Viewport,
    down_time_ms: u32,
    pressed: bool,
    last: Option<(f32, f32)>,
}

impl InputMapper {
    /// Create a mapper for one display session.
    pub fn new(session_tag: u16, viewport: Viewport) -> Self {
        Self {
            session_tag,
            viewport,
            down_time_ms: 0,
            pressed: false,
            last: None,
        }
    }

    /// Replace the viewport after a resize, a rotation or a config change.
    pub fn set_viewport(&mut self, viewport: Viewport) {
        self.viewport = viewport;
    }

    /// Current viewport.
    pub fn viewport(&self) -> Viewport {
        self.viewport
    }

    fn next_seq(&self) -> u16 {
        LAST_SEQ.fetch_add(1, Ordering::Relaxed).wrapping_add(1)
    }

    fn touch(&mut self, action: u8, x: f32, y: f32, now_ms: u32) -> Option<InputPacket> {
        // A press must start on the picture. After that the finger may slide
        // off it: the phone still needs every move and the final release.
        let (encoder_x, encoder_y) = if action == ACTION_DOWN {
            self.viewport.map(x, y)?
        } else {
            self.viewport.map_clamped(x, y)?
        };
        let seq = self.next_seq();
        Some(InputPacket {
            seq,
            session_tag: self.session_tag,
            kind: InputKind::Touch,
            action,
            flags: 0,
            down_time_ms: self.down_time_ms,
            event_time_ms: now_ms,
            pointers: vec![Pointer {
                id: 0,
                x: encoder_x,
                y: encoder_y,
                a: 0.0,
                b: 0.0,
            }],
        })
    }

    /// Primary pointer went down.
    pub fn pointer_down(&mut self, x: f32, y: f32, now_ms: u32) -> Option<InputPacket> {
        self.down_time_ms = now_ms;
        let packet = self.touch(ACTION_DOWN, x, y, now_ms)?;
        self.pressed = true;
        self.last = Some((x, y));
        Some(packet)
    }

    /// Primary pointer moved while held.
    pub fn pointer_move(&mut self, x: f32, y: f32, now_ms: u32) -> Option<InputPacket> {
        if !self.pressed {
            return None;
        }
        let packet = self.touch(ACTION_MOVE, x, y, now_ms)?;
        self.last = Some((x, y));
        Some(packet)
    }

    /// Primary pointer went up.
    pub fn pointer_up(&mut self, x: f32, y: f32, now_ms: u32) -> Option<InputPacket> {
        if !self.pressed {
            return None;
        }
        let packet = self.touch(ACTION_UP, x, y, now_ms)?;
        self.pressed = false;
        self.last = Some((x, y));
        Some(packet)
    }

    /// The window lost focus or the pointer left the surface: release it.
    pub fn cancel(&mut self, now_ms: u32) -> Option<InputPacket> {
        if !self.pressed {
            return None;
        }
        let (x, y) = self.last?;
        let packet = self.touch(ACTION_CANCEL, x, y, now_ms)?;
        self.pressed = false;
        Some(packet)
    }

    /// Scroll by `dx`/`dy` window pixels at the current cursor position.
    ///
    /// The packet carries encoder pixels, so the picture follows the fingers
    /// on the trackpad by the same distance at every window size.
    pub fn scroll(&mut self, dx: f32, dy: f32, x: f32, y: f32, now_ms: u32) -> Option<InputPacket> {
        let (encoder_x, encoder_y) = self.viewport.map(x, y)?;
        let (dx, dy) = self.viewport.map_delta(dx, dy);
        let seq = self.next_seq();
        Some(InputPacket {
            seq,
            session_tag: self.session_tag,
            kind: InputKind::Scroll,
            action: ACTION_MOVE,
            flags: 0,
            down_time_ms: self.down_time_ms,
            event_time_ms: now_ms,
            pointers: vec![Pointer {
                id: 0,
                x: encoder_x,
                y: encoder_y,
                a: dx,
                b: dy,
            }],
        })
    }

    /// One multi-finger packet. `points` holds `(pointer id, x, y)` in
    /// window pixels; Android treats 0 as down, 1 as up and 2 as move for the
    /// whole finger set.
    pub fn multi_touch(
        &mut self,
        action: u8,
        points: &[(u32, f32, f32)],
        now_ms: u32,
    ) -> Option<InputPacket> {
        if points.is_empty() {
            return None;
        }
        let mut pointers = Vec::with_capacity(points.len());
        for &(id, x, y) in points {
            let (encoder_x, encoder_y) = self.viewport.map_clamped(x, y)?;
            pointers.push(Pointer {
                id,
                x: encoder_x,
                y: encoder_y,
                a: 0.0,
                b: 0.0,
            });
        }
        let seq = self.next_seq();
        Some(InputPacket {
            seq,
            session_tag: self.session_tag,
            kind: InputKind::Touch,
            action,
            flags: 0,
            down_time_ms: self.down_time_ms,
            event_time_ms: now_ms,
            pointers,
        })
    }

    /// Request a display rotation (0..=3 quarter turns).
    pub fn rotate(&mut self, quarter_turns: u8, now_ms: u32) -> InputPacket {
        let seq = self.next_seq();
        InputPacket {
            seq,
            session_tag: self.session_tag,
            kind: InputKind::Rotate,
            action: quarter_turns % 4,
            flags: 0,
            down_time_ms: self.down_time_ms,
            event_time_ms: now_ms,
            pointers: Vec::new(),
        }
    }
}

/// Map a winit logical key to an Android key code.
///
/// Printable characters are sent as text, not as key codes, so this function
/// returns `None` for them. Named keys and modifiers return their Android
/// code.
pub fn android_keycode(key: &Key) -> Option<u32> {
    match key {
        Key::Named(named) => match named {
            NamedKey::Enter => Some(66),
            NamedKey::Escape => Some(111),
            NamedKey::Backspace => Some(67),
            NamedKey::Delete => Some(112),
            NamedKey::Insert => Some(124),
            NamedKey::Tab => Some(61),
            NamedKey::Space => Some(62),
            NamedKey::ArrowLeft => Some(21),
            NamedKey::ArrowRight => Some(22),
            NamedKey::ArrowUp => Some(19),
            NamedKey::ArrowDown => Some(20),
            NamedKey::Home => Some(122),
            NamedKey::End => Some(123),
            NamedKey::PageUp => Some(92),
            NamedKey::PageDown => Some(93),
            NamedKey::Shift => Some(59),
            NamedKey::Control => Some(113),
            NamedKey::Alt => Some(57),
            NamedKey::Super => Some(117),
            NamedKey::CapsLock => Some(115),
            NamedKey::MediaPlayPause => Some(85),
            NamedKey::MediaTrackNext => Some(87),
            NamedKey::MediaTrackPrevious => Some(88),
            NamedKey::MediaStop => Some(86),
            NamedKey::Power => Some(26),
            NamedKey::PrintScreen => Some(120),
            NamedKey::Pause => Some(127),
            NamedKey::ContextMenu => Some(82),
            NamedKey::F1 => Some(131),
            NamedKey::F2 => Some(132),
            NamedKey::F3 => Some(133),
            NamedKey::F4 => Some(134),
            NamedKey::F5 => Some(135),
            NamedKey::F6 => Some(136),
            NamedKey::F7 => Some(137),
            NamedKey::F8 => Some(138),
            NamedKey::F9 => Some(139),
            NamedKey::F10 => Some(140),
            NamedKey::F11 => Some(141),
            NamedKey::F12 => Some(142),
            _ => None,
        },
        Key::Character(text) => {
            let character = text.chars().next()?;
            punctuation_keycode(character)
        }
        _ => None,
    }
}

fn punctuation_keycode(character: char) -> Option<u32> {
    Some(match character {
        '@' => 77,
        '#' => 18,
        '*' => 17,
        '+' => 81,
        '(' => 162,
        ')' => 163,
        _ => return None,
    })
}

/// Map a printable key to its Android key code for a Ctrl/Alt/Meta shortcut.
///
/// Without a shortcut modifier these keys travel as text, so `android_keycode`
/// returns `None` for them. A shortcut must be a key event: Ctrl+C on the
/// desktop has to reach Android as KEYCODE_C with META_CTRL_ON, not as the
/// text "c".
#[must_use]
pub fn shortcut_keycode(key: &Key) -> Option<u32> {
    let Key::Character(text) = key else {
        return None;
    };
    let character = text.chars().next()?.to_ascii_lowercase();
    Some(match character {
        'a'..='z' => 29 + (character as u32 - 'a' as u32),
        '0'..='9' => 7 + (character as u32 - '0' as u32),
        '`' => 68,
        '-' => 69,
        '=' => 70,
        '[' => 71,
        ']' => 72,
        '\\' => 73,
        ';' => 74,
        '\'' => 75,
        ',' => 55,
        '.' => 56,
        '/' => 76,
        '@' => 77,
        '#' => 18,
        '*' => 17,
        '+' => 81,
        _ => return None,
    })
}

/// True when the key produces visible text that should travel as text input.
pub fn is_text_key(key: &Key) -> bool {
    match key {
        Key::Character(text) => {
            !text.is_empty()
                && text
                    .chars()
                    .all(|character| !character.is_control() && !character.is_whitespace())
        }
        Key::Named(NamedKey::Space) => true,
        _ => false,
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    fn viewport(rotation: u8) -> Viewport {
        Viewport {
            window_width: 1000.0,
            window_height: 500.0,
            video_width: 1000.0,
            video_height: 1000.0,
            rotation,
        }
    }

    #[test]
    fn letterbox_bars_are_rejected() {
        let view = viewport(0);
        assert!(view.map(2.0, 250.0).is_none());
        assert!(view.map(998.0, 250.0).is_none());
        let (x, y) = view.map(500.0, 250.0).unwrap();
        assert!((x - 500.0).abs() < 0.01);
        assert!((y - 500.0).abs() < 0.01);
    }

    #[test]
    fn rotation_round_trips() {
        for rotation in 0..4u8 {
            for step in 0..=10 {
                let value = step as f32 / 10.0;
                let (u, v) = encoder_uv(value, 1.0 - value, rotation);
                let (back_u, back_v) = display_uv(u, v, rotation);
                assert!((back_u - value).abs() < 0.0001);
                assert!((back_v - (1.0 - value)).abs() < 0.0001);
            }
        }
    }

    #[test]
    fn rotated_viewport_swaps_the_display_size() {
        let view = viewport(1);
        assert_eq!(view.display_size(), (1000.0, 1000.0));
        let (x, y) = view.map(500.0, 250.0).unwrap();
        assert!((x - 500.0).abs() < 0.01);
        assert!((y - 500.0).abs() < 0.01);
    }

    #[test]
    fn touch_sequence_has_increasing_sequence_numbers() {
        let mut mapper = InputMapper::new(0xBEEF, viewport(0));
        let down = mapper.pointer_down(500.0, 250.0, 10).unwrap();
        let moved = mapper.pointer_move(510.0, 260.0, 20).unwrap();
        let up = mapper.pointer_up(520.0, 270.0, 30).unwrap();
        assert_eq!(down.action, ACTION_DOWN);
        assert_eq!(moved.action, ACTION_MOVE);
        assert_eq!(up.action, ACTION_UP);
        assert_eq!(down.session_tag, 0xBEEF);
        assert!(down.seq < moved.seq && moved.seq < up.seq);
        assert_eq!(down.down_time_ms, 10);
    }

    #[test]
    fn move_and_up_are_ignored_without_a_press() {
        let mut mapper = InputMapper::new(1, viewport(0));
        assert!(mapper.pointer_move(500.0, 250.0, 1).is_none());
        assert!(mapper.pointer_up(500.0, 250.0, 2).is_none());
        assert!(mapper.cancel(3).is_none());
    }

    #[test]
    fn a_finger_that_leaves_the_picture_is_still_released() {
        let mut mapper = InputMapper::new(1, viewport(0));
        assert!(mapper.pointer_down(-50.0, 250.0, 1).is_none());
        assert!(mapper.pointer_down(500.0, 250.0, 2).is_some());
        assert!(mapper.pointer_move(500.0, 9_000.0, 3).is_some());
        let up = mapper.pointer_up(500.0, 9_000.0, 4).unwrap();
        assert_eq!(up.action, ACTION_UP);
        assert!(mapper.pointer_move(500.0, 250.0, 5).is_none());
    }

    #[test]
    fn cancel_releases_a_held_pointer() {
        let mut mapper = InputMapper::new(1, viewport(0));
        assert!(mapper.pointer_down(500.0, 250.0, 1).is_some());
        let cancel = mapper.cancel(2).unwrap();
        assert_eq!(cancel.action, ACTION_CANCEL);
        assert!(mapper.cancel(3).is_none());
    }

    #[test]
    fn scroll_carries_dx_and_dy() {
        let mut mapper = InputMapper::new(7, viewport(0));
        let packet = mapper.scroll(12.0, -4.0, 500.0, 250.0, 5).unwrap();
        assert_eq!(packet.kind, InputKind::Scroll);
        assert_eq!(packet.pointers.len(), 1);
        // The picture is drawn at half size, so the phone moves twice as far.
        assert_eq!(packet.pointers[0].a, 24.0);
        assert_eq!(packet.pointers[0].b, -8.0);
    }

    #[test]
    fn scroll_turns_with_the_picture() {
        for rotation in 0..4u8 {
            let view = viewport(rotation);
            let (x, y) = view.map(500.0, 250.0).unwrap();
            let (moved_x, moved_y) = view.map(510.0, 270.0).unwrap();
            let (dx, dy) = view.map_delta(10.0, 20.0);
            assert!((moved_x - x - dx).abs() < 0.01, "rotation {rotation}");
            assert!((moved_y - y - dy).abs() < 0.01, "rotation {rotation}");
        }
    }

    #[test]
    fn a_new_window_continues_the_sequence_of_the_last_one() {
        // The phone keeps one late-packet filter for the whole session, so a
        // window that starts at 1 again would have all its packets dropped.
        let mut first = InputMapper::new(1, viewport(0));
        let mut last = 0;
        for now in 0..50 {
            last = first.scroll(0.0, 1.0, 500.0, 250.0, now).unwrap().seq;
        }
        let mut second = InputMapper::new(1, viewport(0));
        let next = second.pointer_down(500.0, 250.0, 60).unwrap().seq;
        let ahead = next.wrapping_sub(last);
        assert!(ahead != 0 && ahead < 0x8000, "{last} then {next}");
    }

    #[test]
    fn rotate_has_no_pointers() {
        let mut mapper = InputMapper::new(7, viewport(0));
        let packet = mapper.rotate(3, 5);
        assert_eq!(packet.kind, InputKind::Rotate);
        assert_eq!(packet.action, 3);
        assert!(packet.pointers.is_empty());
    }

    #[test]
    fn named_keys_map_to_android_codes() {
        assert_eq!(android_keycode(&Key::Named(NamedKey::Enter)), Some(66));
        assert_eq!(android_keycode(&Key::Named(NamedKey::Backspace)), Some(67));
        assert_eq!(android_keycode(&Key::Character("a".into())), None);
        assert_eq!(android_keycode(&Key::Character("@".into())), Some(77));
    }

    #[test]
    fn shortcuts_map_letters_digits_and_punctuation() {
        assert_eq!(shortcut_keycode(&Key::Character("c".into())), Some(31));
        assert_eq!(shortcut_keycode(&Key::Character("A".into())), Some(29));
        assert_eq!(shortcut_keycode(&Key::Character("0".into())), Some(7));
        assert_eq!(shortcut_keycode(&Key::Character("9".into())), Some(16));
        assert_eq!(shortcut_keycode(&Key::Character("/".into())), Some(76));
        assert_eq!(shortcut_keycode(&Key::Named(NamedKey::Enter)), None);
    }

    #[test]
    fn multi_touch_keeps_pointer_ids_and_clamps_to_the_video() {
        let mut mapper = InputMapper::new(3, viewport(0));
        let packet = mapper
            .multi_touch(ACTION_DOWN, &[(0, 400.0, 250.0), (1, 600.0, 250.0)], 10)
            .unwrap();
        assert_eq!(packet.pointers.len(), 2);
        assert_eq!(packet.pointers[0].id, 0);
        assert_eq!(packet.pointers[1].id, 1);
        assert!((packet.pointers[0].x - 300.0).abs() < 0.01);
        let edge = mapper
            .multi_touch(ACTION_MOVE, &[(1, -50.0, 250.0)], 20)
            .unwrap();
        assert_eq!(edge.pointers[0].x, 0.0);
    }

    #[test]
    fn multi_touch_rejects_an_empty_finger_set() {
        let mut mapper = InputMapper::new(3, viewport(0));
        assert!(mapper.multi_touch(ACTION_DOWN, &[], 1).is_none());
    }

    #[test]
    fn function_keys_follow_android_order() {
        let keys = [
            NamedKey::F1,
            NamedKey::F2,
            NamedKey::F3,
            NamedKey::F4,
            NamedKey::F5,
            NamedKey::F6,
            NamedKey::F7,
            NamedKey::F8,
            NamedKey::F9,
            NamedKey::F10,
            NamedKey::F11,
            NamedKey::F12,
        ];
        for (offset, key) in (0u32..).zip(keys) {
            // KEYCODE_F1 = 131 ... KEYCODE_F12 = 142.
            assert_eq!(android_keycode(&Key::Named(key)), Some(131 + offset));
        }
    }

    #[test]
    fn text_keys_exclude_named_keys_and_spaces() {
        assert!(is_text_key(&Key::Character("a".into())));
        assert!(!is_text_key(&Key::Character(" ".into())));
        assert!(is_text_key(&Key::Named(NamedKey::Space)));
        assert!(!is_text_key(&Key::Named(NamedKey::Enter)));
    }
}
