//! The bar under the phone picture: Back, Home, Recents, keep on top and full
//! screen.
//!
//! The icons are drawn in the fragment shader, so the window needs no font and
//! no image files. The name of the button under the mouse shows in the window
//! title, next to its keyboard shortcut.

use crate::language::Language;

/// Height of the bar in logical pixels.
pub const HEIGHT: f64 = 46.0;

/// Width of one button in logical pixels, when the window is wide enough.
const BUTTON_WIDTH: f32 = 64.0;

/// One button of the bar, from left to right.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Button {
    /// Android Back.
    Back,
    /// Android Home.
    Home,
    /// Android list of recent apps.
    Recents,
    /// Keep the window above the others.
    KeepOnTop,
    /// Turn the phone display off and on.
    ScreenOff,
    /// Full screen on and off.
    Fullscreen,
}

/// Every button, in drawing order.
pub const BUTTONS: [Button; 6] = [
    Button::Back,
    Button::Home,
    Button::Recents,
    Button::KeepOnTop,
    Button::ScreenOff,
    Button::Fullscreen,
];

impl Button {
    /// Name and shortcut.
    pub fn label(self, language: Language) -> &'static str {
        use Language::{English, French, German, Italian, Spanish};
        match (self, language) {
            (Button::Back, English) => "Back (Ctrl+Shift+B)",
            (Button::Back, Italian) => "Indietro (Ctrl+Maiusc+B)",
            (Button::Back, German) => "Zurück (Strg+Umschalt+B)",
            (Button::Back, Spanish) => "Atrás (Ctrl+Mayús+B)",
            (Button::Back, French) => "Retour (Ctrl+Maj+B)",
            (Button::Home, English) => "Home (Ctrl+Shift+H)",
            (Button::Home, Italian) => "Home (Ctrl+Maiusc+H)",
            (Button::Home, German) => "Startbildschirm (Strg+Umschalt+H)",
            (Button::Home, Spanish) => "Inicio (Ctrl+Mayús+H)",
            (Button::Home, French) => "Accueil (Ctrl+Maj+H)",
            (Button::Recents, English) => "Recent apps (Ctrl+Shift+R)",
            (Button::Recents, Italian) => "App recenti (Ctrl+Maiusc+R)",
            (Button::Recents, German) => "Letzte Apps (Strg+Umschalt+R)",
            (Button::Recents, Spanish) => "Apps recientes (Ctrl+Mayús+R)",
            (Button::Recents, French) => "Applis récentes (Ctrl+Maj+R)",
            (Button::KeepOnTop, English) => "Keep on top (Ctrl+Shift+T)",
            (Button::KeepOnTop, Italian) => "Sempre in primo piano (Ctrl+Maiusc+T)",
            (Button::KeepOnTop, German) => "Immer im Vordergrund (Strg+Umschalt+T)",
            (Button::KeepOnTop, Spanish) => "Siempre visible (Ctrl+Mayús+T)",
            (Button::KeepOnTop, French) => "Toujours visible (Ctrl+Maj+T)",
            (Button::ScreenOff, English) => "Screen off (Ctrl+Shift+S)",
            (Button::ScreenOff, Italian) => "Schermo spento (Ctrl+Maiusc+S)",
            (Button::ScreenOff, German) => "Bildschirm aus (Strg+Umschalt+S)",
            (Button::ScreenOff, Spanish) => "Pantalla apagada (Ctrl+Mayús+S)",
            (Button::ScreenOff, French) => "Écran éteint (Ctrl+Maj+S)",
            (Button::Fullscreen, English) => "Full screen (F11)",
            (Button::Fullscreen, Italian) => "Schermo intero (F11)",
            (Button::Fullscreen, German) => "Vollbild (F11)",
            (Button::Fullscreen, Spanish) => "Pantalla completa (F11)",
            (Button::Fullscreen, French) => "Plein écran (F11)",
        }
    }
}

/// Where the bar is, in physical pixels.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Bar {
    /// Window width.
    pub width: f32,
    /// First row of the bar.
    pub top: f32,
    /// Height of the bar.
    pub height: f32,
    /// Physical pixels per logical pixel.
    pub factor: f32,
}

impl Bar {
    /// Bar at the bottom of a window.
    pub fn new(width: f32, height: f32, factor: f32) -> Self {
        let bar = (HEIGHT as f32 * factor).round().min(height);
        Self {
            width,
            top: height - bar,
            height: bar,
            factor,
        }
    }

    /// Width of one button in physical pixels.
    pub fn button_width(&self) -> f32 {
        (BUTTON_WIDTH * self.factor).min(self.width / BUTTONS.len() as f32)
    }

    /// True when a point is on the bar, on a button or beside one.
    pub fn contains(&self, y: f32) -> bool {
        y >= self.top
    }

    /// The button under a point.
    pub fn hit(&self, x: f32, y: f32) -> Option<Button> {
        if !self.contains(y) {
            return None;
        }
        let width = self.button_width();
        let first = (self.width - width * BUTTONS.len() as f32) * 0.5;
        let index = ((x - first) / width).floor();
        if index < 0.0 {
            return None;
        }
        BUTTONS.get(index as usize).copied()
    }
}

/// Shader of the bar. `info`: size in logical pixels, hovered button or -1,
/// and the mask of active buttons.
pub(crate) const SHADER: &str = r#"
struct Bar {
    size: vec2<f32>,
    button: f32,
    hovered: i32,
    active_mask: u32,
    pad0: u32,
    pad1: u32,
    pad2: u32,
};

@group(0) @binding(0) var<uniform> bar: Bar;

struct VsOut {
    @builtin(position) position: vec4<f32>,
    @location(0) uv: vec2<f32>,
};

@vertex
fn vs_main(@builtin(vertex_index) index: u32) -> VsOut {
    var positions = array<vec2<f32>, 3>(
        vec2<f32>(-1.0, -1.0),
        vec2<f32>(3.0, -1.0),
        vec2<f32>(-1.0, 3.0),
    );
    let position = positions[index];
    var out: VsOut;
    out.position = vec4<f32>(position, 0.0, 1.0);
    out.uv = vec2<f32>(position.x * 0.5 + 0.5, 0.5 - position.y * 0.5);
    return out;
}

fn segment(p: vec2<f32>, a: vec2<f32>, b: vec2<f32>) -> f32 {
    let pa = p - a;
    let ba = b - a;
    let h = clamp(dot(pa, ba) / dot(ba, ba), 0.0, 1.0);
    return length(pa - ba * h);
}

fn round_box(p: vec2<f32>, half: vec2<f32>, radius: f32) -> f32 {
    let q = abs(p) - half + vec2<f32>(radius);
    return length(max(q, vec2<f32>(0.0))) + min(max(q.x, q.y), 0.0) - radius;
}

// Distance to the strokes of one icon, around its centre.
fn icon(index: i32, p: vec2<f32>) -> f32 {
    switch index {
        case 0: {
            let q = vec2<f32>(p.x, abs(p.y));
            return segment(q, vec2<f32>(-3.5, 0.0), vec2<f32>(3.0, 6.5));
        }
        case 1: {
            let q = vec2<f32>(abs(p.x), p.y);
            let roof = segment(q, vec2<f32>(0.0, -7.0), vec2<f32>(7.0, -0.5));
            let wall = segment(q, vec2<f32>(5.2, -1.5), vec2<f32>(5.2, 6.5));
            let floor = segment(q, vec2<f32>(0.0, 6.5), vec2<f32>(5.2, 6.5));
            return min(roof, min(wall, floor));
        }
        case 2: {
            let front = abs(round_box(p - vec2<f32>(1.5, 1.5), vec2<f32>(5.0, 5.0), 1.0));
            let left = segment(p, vec2<f32>(-6.5, 3.0), vec2<f32>(-6.5, -6.5));
            let top = segment(p, vec2<f32>(-6.5, -6.5), vec2<f32>(3.0, -6.5));
            return min(front, min(left, top));
        }
        case 3: {
            let q = vec2<f32>(abs(p.x), p.y);
            let cap = segment(q, vec2<f32>(0.0, -7.0), vec2<f32>(3.5, -7.0));
            let side = segment(q, vec2<f32>(2.5, -7.0), vec2<f32>(2.5, -1.5));
            let skirt = segment(q, vec2<f32>(2.5, -1.5), vec2<f32>(5.5, 1.5));
            let base = segment(q, vec2<f32>(0.0, 1.5), vec2<f32>(5.5, 1.5));
            let needle = segment(q, vec2<f32>(0.0, 1.5), vec2<f32>(0.0, 7.5));
            return min(min(cap, side), min(min(skirt, base), needle));
        }
        case 4: {
            let ring = abs(length(p) - 5.2);
            let bar = segment(p, vec2<f32>(0.0, -7.5), vec2<f32>(0.0, -1.0));
            return min(ring, bar);
        }
        case 5: {
            let q = abs(p);
            let down = segment(q, vec2<f32>(6.5, 6.5), vec2<f32>(6.5, 2.5));
            let across = segment(q, vec2<f32>(6.5, 6.5), vec2<f32>(2.5, 6.5));
            return min(down, across);
        }
        default: {
            return 1.0;
        }
    }
}

@fragment
fn fs_main(in: VsOut) -> @location(0) vec4<f32> {
    let ground = vec3<f32>(0.082, 0.094, 0.118);
    let p = in.uv * bar.size;
    let first = (bar.size.x - bar.button * 6.0) * 0.5;
    let index = i32(floor((p.x - first) / bar.button));
    if index < 0 || index > 5 {
        return vec4<f32>(ground, 1.0);
    }
    let centre = vec2<f32>(first + (f32(index) + 0.5) * bar.button, bar.size.y * 0.5);
    let local = p - centre;
    let edge = max(fwidth(p.y), 0.001);
    var colour = ground;
    let plate = round_box(local, vec2<f32>(min(26.0, bar.button * 0.46), 18.0), 10.0);
    let active_now = (bar.active_mask >> u32(index)) & 1u;
    if active_now == 1u {
        colour = mix(colour, vec3<f32>(0.173, 0.404, 0.867), 1.0 - smoothstep(-edge, edge, plate));
    } else if index == bar.hovered {
        colour = mix(colour, vec3<f32>(0.215, 0.245, 0.305), 1.0 - smoothstep(-edge, edge, plate));
    }
    let ink = 1.0 - smoothstep(0.85 - edge * 0.5, 0.85 + edge * 0.5, icon(index, local));
    return vec4<f32>(mix(colour, vec3<f32>(0.945, 0.957, 0.976), ink), 1.0);
}
"#;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_bar_is_at_the_bottom_and_scales() {
        let bar = Bar::new(800.0, 1000.0, 2.0);
        assert_eq!(bar.top, 908.0);
        assert_eq!(bar.button_width(), 128.0);
        assert!(!bar.contains(907.0));
        assert!(bar.contains(908.0));
    }

    #[test]
    fn a_click_finds_the_button_and_not_the_space_beside_it() {
        let bar = Bar::new(400.0, 800.0, 1.0);
        assert_eq!(bar.hit(7.0, 780.0), None);
        assert_eq!(bar.hit(9.0, 780.0), Some(Button::Back));
        assert_eq!(bar.hit(200.0, 780.0), Some(Button::KeepOnTop));
        assert_eq!(bar.hit(296.0, 780.0), Some(Button::ScreenOff));
        assert_eq!(bar.hit(360.0, 780.0), Some(Button::Fullscreen));
        assert_eq!(bar.hit(392.0, 780.0), None);
        assert_eq!(bar.hit(200.0, 100.0), None);
    }

    #[test]
    fn a_narrow_window_keeps_every_button() {
        let bar = Bar::new(240.0, 500.0, 1.0);
        assert_eq!(bar.hit(1.0, 490.0), Some(Button::Back));
        assert_eq!(bar.hit(239.0, 490.0), Some(Button::Fullscreen));
    }
}
