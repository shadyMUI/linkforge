//! The native mirroring window: winit event loop, surface, decoder pump and
//! input forwarding.
//!
//! [`run`] blocks until the window closes. winit allows one event loop per
//! process, so the loop lives on one long-lived `linkforge-window` thread and
//! every mirror session runs on it with `run_app_on_demand`. Callers may use
//! any thread.

use crate::decode::{create_decoder, DecodeError, Decoder, FrameRing, PtsGate, VideoEvent};
use crate::dnd::{DropSink, WindowNotice};
use crate::input::{
    android_keycode, is_text_key, shortcut_keycode, InputEvent, InputMapper, InputSink, KeyInput,
    Viewport, META_ALT_ON, META_CTRL_ON, META_META_ON, META_SHIFT_ON,
};
use crate::language::Language;
use crate::render::{BarState, RenderError, Renderer};
use crate::toolbar::{self, Bar, Button, BUTTONS};
use core_proto::dataplane::{video_flags, VideoConfig};
use std::collections::{HashMap, VecDeque};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::mpsc::{self, Receiver};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant};
use thiserror::Error;
use winit::application::ApplicationHandler;
use winit::dpi::{LogicalPosition, LogicalSize};
use winit::event::{ElementState, Ime, KeyEvent, MouseButton, MouseScrollDelta, WindowEvent};
use winit::event_loop::{ActiveEventLoop, ControlFlow, EventLoop, EventLoopProxy};
use winit::keyboard::{Key, ModifiersState, NamedKey};
use winit::window::{CursorIcon, Fullscreen, Window, WindowId, WindowLevel};

/// Receive times kept for frames not yet presented (two seconds at 60 fps).
const MAX_TRACKED_ARRIVALS: usize = 120;

/// Window pixels, before display scaling, that one wheel notch scrolls.
/// Browsers on Windows use the same distance.
const WHEEL_NOTCH: f32 = 100.0;
/// Start distance between the two pinch fingers, in window pixels.
const PINCH_START_DISTANCE: f32 = 200.0;
/// Closest and farthest the pinch fingers may be.
const PINCH_MIN_DISTANCE: f32 = 24.0;
const PINCH_MAX_DISTANCE: f32 = 900.0;
/// End a pinch when the wheel stops for this long.
const PINCH_IDLE: Duration = Duration::from_millis(700);

/// Android `KEYCODE_HOME`, `KEYCODE_BACK` and `KEYCODE_APP_SWITCH`.
const KEYCODE_HOME: u32 = 3;
const KEYCODE_BACK: u32 = 4;
const KEYCODE_APP_SWITCH: u32 = 187;

/// What a window shortcut does. These keys never reach the phone.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum WindowCommand {
    /// Press and release one Android navigation key.
    Navigate(u32),
    Fullscreen,
    AlwaysOnTop,
    ScreenOff,
}

/// F11 and Ctrl + Shift + H, B, R, T, S.
fn window_command(key: &Key, modifiers: ModifiersState) -> Option<WindowCommand> {
    if *key == Key::Named(NamedKey::F11) {
        return Some(WindowCommand::Fullscreen);
    }
    if modifiers != ModifiersState::CONTROL | ModifiersState::SHIFT {
        return None;
    }
    let Key::Character(text) = key else {
        return None;
    };
    match text.to_lowercase().as_str() {
        "h" => Some(WindowCommand::Navigate(KEYCODE_HOME)),
        "b" => Some(WindowCommand::Navigate(KEYCODE_BACK)),
        "r" => Some(WindowCommand::Navigate(KEYCODE_APP_SWITCH)),
        "t" => Some(WindowCommand::AlwaysOnTop),
        "s" => Some(WindowCommand::ScreenOff),
        _ => None,
    }
}

impl From<Button> for WindowCommand {
    fn from(button: Button) -> Self {
        match button {
            Button::Back => WindowCommand::Navigate(KEYCODE_BACK),
            Button::Home => WindowCommand::Navigate(KEYCODE_HOME),
            Button::Recents => WindowCommand::Navigate(KEYCODE_APP_SWITCH),
            Button::KeepOnTop => WindowCommand::AlwaysOnTop,
            Button::ScreenOff => WindowCommand::ScreenOff,
            Button::Fullscreen => WindowCommand::Fullscreen,
        }
    }
}

/// A two-finger pinch driven by Ctrl + wheel.
struct PinchState {
    points: [(u32, f32, f32); 2],
    distance: f32,
    last_wheel: Instant,
}

/// Two fingers around `centre`, separated by `distance` horizontally.
fn pinch_points(centre: (f32, f32), distance: f32) -> [(u32, f32, f32); 2] {
    let half = distance * 0.5;
    [
        (0, centre.0 - half, centre.1),
        (1, centre.0 + half, centre.1),
    ]
}

/// Desktop-side mirror measurements, shared with the daemon.
///
/// The window adds one sample per presented frame: the time from the daemon
/// reading the frame off the network to the frame being presented. That
/// covers the channel to the window thread, decoder buffering, decode, upload
/// and present. The daemon reads and resets the counters once per second.
#[derive(Debug, Default)]
pub struct PlayerStats {
    presented: AtomicU64,
    latency_us_sum: AtomicU64,
}

/// One read of [`PlayerStats`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PlayerStatsWindow {
    /// Frames presented since the last read.
    pub presented: u64,
    /// Mean receive-to-present time in milliseconds.
    pub mean_latency_ms: u64,
}

impl PlayerStats {
    fn record(&self, latency: Duration) {
        let micros = u64::try_from(latency.as_micros()).unwrap_or(u64::MAX);
        self.presented.fetch_add(1, Ordering::Relaxed);
        self.latency_us_sum.fetch_add(micros, Ordering::Relaxed);
    }

    /// Read the counters and reset them.
    pub fn take(&self) -> PlayerStatsWindow {
        let presented = self.presented.swap(0, Ordering::Relaxed);
        let sum = self.latency_us_sum.swap(0, Ordering::Relaxed);
        PlayerStatsWindow {
            presented,
            mean_latency_ms: sum.checked_div(presented).map_or(0, |mean| mean / 1000),
        }
    }
}

/// Window failures.
#[derive(Debug, Error)]
pub enum PlayerError {
    /// The platform event loop could not start or keep running.
    #[error("event loop error: {0}")]
    EventLoop(#[from] winit::error::EventLoopError),
    /// The operating system refused to create the window.
    #[error("window creation failed: {0}")]
    Window(#[from] winit::error::OsError),
    /// The window has no GPU surface.
    #[error("surface creation failed: {0}")]
    Surface(#[from] wgpu::CreateSurfaceError),
    /// The decoder could not be created.
    #[error("decode error: {0}")]
    Decode(#[from] DecodeError),
    /// The renderer could not be created.
    #[error("render error: {0}")]
    Render(#[from] RenderError),
    /// The shared window thread is not running.
    #[error("window thread unavailable: {0}")]
    WindowThread(String),
}

/// Everything the window needs before it opens.
pub struct PlayerConfig {
    /// Window title.
    pub title: String,
    /// Initial window width in logical pixels.
    pub width: u32,
    /// Initial window height in logical pixels.
    pub height: u32,
    /// `crc16(display_session_id)`, stamped on every input datagram.
    pub session_tag: u16,
    /// Encoder configuration and frames from the daemon.
    pub events: Receiver<VideoEvent>,
    /// Receives pointer, scroll and key events.
    pub input: Arc<dyn InputSink>,
    /// Receives completed file drops, when the caller wires the transfer
    /// engine.
    pub drops: Option<Arc<dyn DropSink>>,
    /// Extra text for the window title, for example a running file copy.
    pub notice: Arc<WindowNotice>,
    /// Set by the daemon to close the window from another thread.
    pub stop: Arc<AtomicBool>,
    /// Desktop-side latency counters, read by the daemon.
    pub stats: Option<Arc<PlayerStats>>,
}

impl std::fmt::Debug for PlayerConfig {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("PlayerConfig")
            .field("title", &self.title)
            .field("width", &self.width)
            .field("height", &self.height)
            .field("session_tag", &self.session_tag)
            .finish_non_exhaustive()
    }
}

/// One mirror session for the window thread, with its result channel.
type WindowJob = (PlayerConfig, mpsc::Sender<Result<(), PlayerError>>);

/// Wake-up event for the shared event loop.
enum HostEvent {
    NewJob,
}

/// Job queue and wake-up proxy of the window thread.
struct WindowChannel {
    jobs: mpsc::Sender<WindowJob>,
    proxy: EventLoopProxy<HostEvent>,
}

/// Open a mirroring window and wait until it closes. Several calls can run at
/// the same time: each call gets its own window on the shared event loop.
pub fn run(config: PlayerConfig) -> Result<(), PlayerError> {
    let channel = window_channel()?;
    let (done_tx, done_rx) = mpsc::channel();
    {
        let guard = channel
            .lock()
            .map_err(|_| PlayerError::WindowThread("queue lock poisoned".to_owned()))?;
        guard
            .jobs
            .send((config, done_tx))
            .map_err(|_| PlayerError::WindowThread("the window thread stopped".to_owned()))?;
        let _ = guard.proxy.send_event(HostEvent::NewJob);
    }
    done_rx
        .recv()
        .map_err(|_| PlayerError::WindowThread("the window thread stopped".to_owned()))?
}

/// Start the window thread once and return its job queue and proxy.
fn window_channel() -> Result<&'static Mutex<WindowChannel>, PlayerError> {
    static CHANNEL: OnceLock<Result<Mutex<WindowChannel>, String>> = OnceLock::new();
    CHANNEL
        .get_or_init(|| {
            let (jobs_tx, jobs_rx) = mpsc::channel::<WindowJob>();
            let (ready_tx, ready_rx) = mpsc::channel::<Result<EventLoopProxy<HostEvent>, String>>();
            std::thread::Builder::new()
                .name("linkforge-window".to_owned())
                .spawn(move || window_loop(jobs_rx, ready_tx))
                .map_err(|error| error.to_string())?;
            let proxy = ready_rx
                .recv()
                .map_err(|_| "the window thread stopped".to_owned())??;
            Ok(Mutex::new(WindowChannel {
                jobs: jobs_tx,
                proxy,
            }))
        })
        .as_ref()
        .map_err(|error| PlayerError::WindowThread(error.clone()))
}

/// One window on the shared event loop.
struct HostEntry {
    app: PlayerApp,
    done: mpsc::Sender<Result<(), PlayerError>>,
}

/// Owns the single winit event loop and every open mirror window.
struct WindowHost {
    jobs: Receiver<WindowJob>,
    windows: HashMap<WindowId, HostEntry>,
    resumed: bool,
}

fn window_loop(jobs: Receiver<WindowJob>, ready: mpsc::Sender<Result<EventLoopProxy<HostEvent>, String>>) {
    let event_loop = match new_event_loop() {
        Ok(event_loop) => event_loop,
        Err(error) => {
            let _ = ready.send(Err(error.to_string()));
            return;
        }
    };
    let proxy = event_loop.create_proxy();
    if ready.send(Ok(proxy)).is_err() {
        return;
    }
    let mut host = WindowHost {
        jobs,
        windows: HashMap::new(),
        resumed: false,
    };
    if let Err(error) = event_loop.run_app(&mut host) {
        tracing::error!(%error, "mirror window loop stopped");
    }
}

/// Build the event loop for a thread that is not the process main thread.
fn new_event_loop() -> Result<EventLoop<HostEvent>, winit::error::EventLoopError> {
    let mut builder = EventLoop::<HostEvent>::with_user_event();
    #[cfg(windows)]
    {
        use winit::platform::windows::EventLoopBuilderExtWindows;
        builder.with_any_thread(true);
    }
    #[cfg(all(unix, not(target_os = "macos"), not(target_os = "android")))]
    {
        use winit::platform::wayland::EventLoopBuilderExtWayland;
        use winit::platform::x11::EventLoopBuilderExtX11;
        EventLoopBuilderExtX11::with_any_thread(&mut builder, true);
        EventLoopBuilderExtWayland::with_any_thread(&mut builder, true);
    }
    builder.build()
}

/// The LinkForge icon, written by `scripts/make-icons.py`.
fn window_icon() -> Option<winit::window::Icon> {
    const SIDE: u32 = 64;
    const PIXELS: &[u8] = include_bytes!("icon-64.rgba");
    winit::window::Icon::from_rgba(PIXELS.to_vec(), SIDE, SIDE).ok()
}

struct PlayerApp {
    config: PlayerConfig,
    window: Option<Arc<Window>>,
    surface: Option<wgpu::Surface<'static>>,
    device: Option<wgpu::Device>,
    queue: Option<wgpu::Queue>,
    surface_config: Option<wgpu::SurfaceConfiguration>,
    renderer: Option<Renderer>,
    decoder: Option<Box<dyn Decoder>>,
    video_config: Option<VideoConfig>,
    ring: FrameRing,
    gate: PtsGate,
    mapper: InputMapper,
    pending_drops: Vec<std::path::PathBuf>,
    shown_notice: Option<String>,
    always_on_top: bool,
    /// Button of the bar under the mouse.
    hovered: Option<Button>,
    /// Button of the bar that the mouse went down on.
    pressed_button: Option<Button>,
    /// Receive time per pts, until the frame is presented.
    arrivals: VecDeque<(u64, Instant)>,
    presented_pts: Option<u64>,
    cursor: (f32, f32),
    modifiers: ModifiersState,
    pinch: Option<PinchState>,
    started: Instant,
    last_flags: u32,
    /// True while the phone display is off (last frame carried `SCREEN_OFF`).
    screen_off: bool,
    /// Last screen power state this window asked the phone for.
    /// Kept apart from [Self::screen_off] because no new frame arrives while
    /// the display sleeps, so the button must still toggle back on.
    power_off: bool,
    /// False after `VIDEO_EOS`. The window polls while the session is open,
    /// because a still screen sends frames in bursts with long gaps.
    session_open: bool,
    /// Set when a new frame or size must reach the surface.
    dirty: bool,
    frames_seen: u64,
    frames_dropped: u64,
    frames_pumped: u64,
    frames_presented: u64,
    last_report: Instant,
}

impl std::fmt::Debug for PlayerApp {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("PlayerApp")
            .field("frames_seen", &self.frames_seen)
            .field("frames_dropped", &self.frames_dropped)
            .finish_non_exhaustive()
    }
}

impl PlayerApp {
    fn new(config: PlayerConfig) -> Self {
        let viewport = Viewport {
            window_width: config.width as f32,
            window_height: config.height as f32,
            video_width: 16.0,
            video_height: 16.0,
            rotation: 0,
        };
        Self {
            mapper: InputMapper::new(config.session_tag, viewport),
            config,
            window: None,
            surface: None,
            device: None,
            queue: None,
            surface_config: None,
            renderer: None,
            decoder: None,
            video_config: None,
            ring: FrameRing::new(3),
            gate: PtsGate::default(),
            shown_notice: None,
            always_on_top: false,
            hovered: None,
            pressed_button: None,
            pending_drops: Vec::new(),
            arrivals: VecDeque::new(),
            presented_pts: None,
            cursor: (0.0, 0.0),
            modifiers: ModifiersState::empty(),
            pinch: None,
            started: Instant::now(),
            last_flags: 0,
            screen_off: false,
            power_off: false,
            session_open: true,
            dirty: true,
            frames_seen: 0,
            frames_dropped: 0,
            frames_pumped: 0,
            frames_presented: 0,
            last_report: Instant::now(),
        }
    }

    fn now_ms(&self) -> u32 {
        self.started.elapsed().as_millis() as u32
    }

    /// Place of the bar in the window.
    ///
    /// It follows the surface and not the window: while the user resizes, the
    /// two differ for a moment, and a GPU viewport must fit the surface.
    fn bar(&self) -> Bar {
        let factor = self
            .window
            .as_ref()
            .map_or(1.0, |window| window.scale_factor() as f32);
        let (width, height) = self
            .surface_config
            .as_ref()
            .map_or((self.config.width, self.config.height), |config| {
                (config.width, config.height)
            });
        Bar::new(width as f32, height as f32, factor)
    }

    /// The picture fills the window above the bar.
    fn viewport(&self) -> Viewport {
        let bar = self.bar();
        let (window_width, window_height) = (bar.width, bar.top);
        let (video_width, video_height, rotation) =
            self.video_config
                .as_ref()
                .map_or((16.0, 16.0, 0), |config| {
                    (
                        f32::from(config.width),
                        f32::from(config.height),
                        config.rotation_quarter_turns,
                    )
                });
        Viewport {
            window_width,
            window_height,
            video_width,
            video_height,
            rotation,
        }
    }

    /// The phone rotated: give the window the new shape, on the same monitor
    /// and around the same centre.
    fn fit_window(&self, width: f64, height: f64) {
        let Some(window) = &self.window else {
            return;
        };
        let (size, _) = fit_to_monitor(window.current_monitor(), width, height);
        let factor = window.scale_factor();
        if let (Ok(outer), Some(monitor)) = (window.outer_position(), window.current_monitor()) {
            let current = window.inner_size().to_logical::<f64>(factor);
            let outer = outer.to_logical::<f64>(factor);
            let area = monitor.size().to_logical::<f64>(factor);
            let origin = monitor.position().to_logical::<f64>(factor);
            let centre_x = outer.x + current.width / 2.0;
            let centre_y = outer.y + current.height / 2.0;
            let x = (centre_x - size.width / 2.0)
                .clamp(origin.x, origin.x + (area.width - size.width).max(0.0));
            let y = (centre_y - size.height / 2.0)
                .clamp(origin.y, origin.y + (area.height - size.height).max(0.0));
            window.set_outer_position(LogicalPosition::new(x, y));
        }
        let _ = window.request_inner_size(size);
    }

    fn letterbox(&self) -> [f32; 2] {
        let viewport = self.viewport();
        let (display_width, display_height) = viewport.display_size();
        let scale = viewport.scale();
        let window_width = viewport.window_width.max(1.0);
        let window_height = viewport.window_height.max(1.0);
        [
            display_width * scale / window_width,
            display_height * scale / window_height,
        ]
    }

    fn init_gpu(
        &mut self,
        window: Arc<Window>,
        display: winit::event_loop::OwnedDisplayHandle,
    ) -> Result<(), PlayerError> {
        let instance = wgpu::Instance::new(wgpu::InstanceDescriptor::new_with_display_handle(
            Box::new(display),
        ));
        let surface = instance.create_surface(window.clone())?;
        let adapter =
            futures::executor::block_on(instance.request_adapter(&wgpu::RequestAdapterOptions {
                power_preference: wgpu::PowerPreference::HighPerformance,
                force_fallback_adapter: false,
                compatible_surface: Some(&surface),
                apply_limit_buckets: false,
            }))
            .map_err(|error| RenderError::NoAdapter(error.to_string()))?;
        let (device, queue) =
            futures::executor::block_on(adapter.request_device(&wgpu::DeviceDescriptor {
                label: Some("linkforge-mirror-device"),
                ..Default::default()
            }))
            .map_err(|error| RenderError::Device(error.to_string()))?;
        let size = window.inner_size();
        let width = size.width.max(2);
        let height = size.height.max(2);
        let mut config = surface
            .get_default_config(&adapter, width, height)
            .ok_or(RenderError::UnsupportedSurface)?;
        // The shader writes display-ready values. A plain format keeps them; an
        // sRGB format would encode them twice and wash the colours out.
        let plain = config.format.remove_srgb_suffix();
        if surface.get_capabilities(&adapter).formats.contains(&plain) {
            config.format = plain;
        }
        config.present_mode = wgpu::PresentMode::AutoNoVsync;
        config.desired_maximum_frame_latency = 1;
        surface.configure(&device, &config);
        let renderer = Renderer::new(&device, config.format, 16, 16)?;
        let decoder = create_decoder()?;
        tracing::info!("mirror decoder created");

        self.surface = Some(surface);
        self.device = Some(device);
        self.queue = Some(queue);
        self.surface_config = Some(config);
        self.renderer = Some(renderer);
        self.decoder = Some(decoder);
        Ok(())
    }

    /// Android meta bits for the modifiers that are down now.
    fn android_meta_state(&self) -> u32 {
        let mut meta = 0;
        if self.modifiers.shift_key() {
            meta |= META_SHIFT_ON;
        }
        if self.modifiers.control_key() {
            meta |= META_CTRL_ON;
        }
        if self.modifiers.alt_key() {
            meta |= META_ALT_ON;
        }
        if self.modifiers.super_key() {
            meta |= META_META_ON;
        }
        meta
    }

    fn send_key(&self, keycode: u32, pressed: bool, repeat: bool) {
        self.config.input.send(InputEvent::Key(KeyInput {
            keycode,
            pressed,
            repeat,
            meta_state: self.android_meta_state(),
        }));
    }

    /// Press and release one key on the phone.
    fn press_key(&self, keycode: u32) {
        self.send_key(keycode, true, false);
        self.send_key(keycode, false, false);
    }

    fn run_command(&mut self, command: WindowCommand) {
        self.dirty = true;
        match command {
            WindowCommand::Navigate(keycode) => self.press_key(keycode),
            WindowCommand::Fullscreen => {
                if let Some(window) = &self.window {
                    window.set_fullscreen(match window.fullscreen() {
                        Some(_) => None,
                        None => Some(Fullscreen::Borderless(None)),
                    });
                }
            }
            WindowCommand::AlwaysOnTop => {
                self.always_on_top = !self.always_on_top;
                if let Some(window) = &self.window {
                    window.set_window_level(if self.always_on_top {
                        WindowLevel::AlwaysOnTop
                    } else {
                        WindowLevel::Normal
                    });
                }
            }
            WindowCommand::ScreenOff => {
                self.power_off = !self.power_off;
                self.config.input.send(InputEvent::ScreenPower(self.power_off));
            }
        }
    }

    /// Put the button under the mouse, or the current notice, in the title.
    fn update_title(&mut self) {
        let notice = match self.hovered {
            Some(button) => Some(button.label(Language::current()).to_owned()),
            None => self.config.notice.get(),
        };
        if notice == self.shown_notice {
            return;
        }
        if let Some(window) = &self.window {
            match &notice {
                Some(text) => window.set_title(&format!("{text} | {}", self.config.title)),
                None => window.set_title(&self.config.title),
            }
        }
        self.shown_notice = notice;
    }

    fn on_cursor_moved(&mut self, x: f32, y: f32) {
        self.cursor = (x, y);
        let hovered = self.bar().hit(x, y);
        if hovered != self.hovered {
            self.set_hovered(hovered);
        }
        let viewport = self.viewport();
        self.mapper.set_viewport(viewport);
        if let Some(packet) = self.mapper.pointer_move(x, y, self.now_ms()) {
            self.config.input.send(InputEvent::Packet(packet));
        }
    }

    fn set_hovered(&mut self, hovered: Option<Button>) {
        self.hovered = hovered;
        self.dirty = true;
        if let Some(window) = &self.window {
            window.set_cursor(if hovered.is_some() {
                CursorIcon::Pointer
            } else {
                CursorIcon::Default
            });
        }
    }

    fn on_mouse_input(&mut self, state: ElementState, button: MouseButton) {
        let (x, y) = self.cursor;
        let now = self.now_ms();
        if button == MouseButton::Left {
            // A button works when the mouse goes down and up on it.
            if state == ElementState::Pressed && self.bar().contains(y) {
                self.pressed_button = self.hovered;
                return;
            }
            if let Some(pressed) = self.pressed_button.take() {
                if state == ElementState::Released {
                    if self.hovered == Some(pressed) {
                        self.run_command(pressed.into());
                    }
                    return;
                }
            }
        }
        match button {
            MouseButton::Left => {
                let packet = if state == ElementState::Pressed {
                    self.mapper.pointer_down(x, y, now)
                } else {
                    self.mapper.pointer_up(x, y, now)
                };
                if let Some(packet) = packet {
                    self.config.input.send(InputEvent::Packet(packet));
                }
            }
            MouseButton::Right if state == ElementState::Pressed => {
                // Android BACK, as a press and a release pair.
                self.press_key(KEYCODE_BACK);
            }
            MouseButton::Middle if state == ElementState::Pressed => {
                // Android HOME, as a press and a release pair.
                self.press_key(KEYCODE_HOME);
            }
            _ => {}
        }
    }

    fn on_mouse_wheel(&mut self, delta: MouseScrollDelta) {
        if self.modifiers.control_key() {
            self.pinch_wheel(match delta {
                MouseScrollDelta::LineDelta(_, y) => y * 48.0,
                MouseScrollDelta::PixelDelta(position) => position.y as f32,
            });
            return;
        }
        self.end_pinch();
        let (dx, dy) = match delta {
            MouseScrollDelta::LineDelta(x, y) => {
                let factor = self
                    .window
                    .as_ref()
                    .map_or(1.0, |window| window.scale_factor() as f32);
                let notch = WHEEL_NOTCH * factor;
                (x * notch, y * notch)
            }
            MouseScrollDelta::PixelDelta(position) => (position.x as f32, position.y as f32),
        };
        let (x, y) = self.cursor;
        if let Some(packet) = self.mapper.scroll(dx, dy, x, y, self.now_ms()) {
            self.config.input.send(InputEvent::Packet(packet));
        }
    }

    /// Ctrl + wheel: two fingers move apart or together around the cursor.
    fn pinch_wheel(&mut self, dy: f32) {
        let now = self.now_ms();
        if let Some(state) = &mut self.pinch {
            // Wheel up (positive dy) moves the fingers apart: zoom in.
            state.distance =
                (state.distance + dy * 2.0).clamp(PINCH_MIN_DISTANCE, PINCH_MAX_DISTANCE);
            state.points = pinch_points(self.cursor, state.distance);
            state.last_wheel = Instant::now();
            let points = state.points;
            if let Some(packet) = self
                .mapper
                .multi_touch(crate::input::ACTION_MOVE, &points, now)
            {
                self.config.input.send(InputEvent::Packet(packet));
            }
            return;
        }
        let points = pinch_points(self.cursor, PINCH_START_DISTANCE);
        if let Some(packet) = self
            .mapper
            .multi_touch(crate::input::ACTION_DOWN, &points, now)
        {
            self.config.input.send(InputEvent::Packet(packet));
            self.pinch = Some(PinchState {
                points,
                distance: PINCH_START_DISTANCE,
                last_wheel: Instant::now(),
            });
        }
    }

    /// Lift both pinch fingers, if they are down.
    fn end_pinch(&mut self) {
        let Some(state) = self.pinch.take() else {
            return;
        };
        let now = self.now_ms();
        if let Some(packet) = self
            .mapper
            .multi_touch(crate::input::ACTION_UP, &state.points, now)
        {
            self.config.input.send(InputEvent::Packet(packet));
        }
    }

    fn on_key(&mut self, event: &KeyEvent) {
        let pressed = event.state == ElementState::Pressed;
        if let Some(command) = window_command(&event.logical_key, self.modifiers) {
            if pressed && !event.repeat {
                self.run_command(command);
            }
            return;
        }
        let shortcut =
            self.modifiers.control_key() || self.modifiers.alt_key() || self.modifiers.super_key();
        if is_text_key(&event.logical_key) {
            if shortcut {
                // Ctrl+C, Alt+Tab and similar must be key events, not text.
                if let Some(keycode) = shortcut_keycode(&event.logical_key) {
                    self.send_key(keycode, pressed, event.repeat);
                }
                return;
            }
            if pressed {
                if let Some(text) = &event.text {
                    if !text.is_empty() {
                        self.config.input.send(InputEvent::Text(text.to_string()));
                    }
                }
            }
            return;
        }
        if let Some(keycode) = android_keycode(&event.logical_key) {
            self.send_key(keycode, pressed, event.repeat);
        }
    }

    fn flush_drops(&mut self) {
        if self.pending_drops.is_empty() {
            return;
        }
        let Some(drops) = &self.config.drops else {
            self.pending_drops.clear();
            return;
        };
        let paths = std::mem::take(&mut self.pending_drops);
        tracing::info!(count = paths.len(), "files dropped on the mirror window");
        drops.dropped(paths);
    }

    fn pump_events(&mut self) {
        let mut frames = 0usize;
        let mut decode_time = Duration::ZERO;
        loop {
            let event = match self.config.events.try_recv() {
                Ok(event) => event,
                Err(_) => break,
            };
            match event {
                VideoEvent::Config(config) => {
                    if let Some(decoder) = &mut self.decoder {
                        if let Err(error) = decoder.configure(&config) {
                            tracing::error!(%error, "decoder rejected VIDEO_CONFIG");
                        }
                    }
                    self.gate.reset();
                    self.ring.clear();
                    let reshaped = self.video_config.as_ref().is_some_and(|previous| {
                        (previous.width > previous.height) != (config.width > config.height)
                    });
                    if reshaped {
                        self.fit_window(f64::from(config.width), f64::from(config.height));
                    }
                    self.video_config = Some(config);
                    // The stream is live before the first frame arrives. Keep
                    // polling so a frame that lands while the window is idle
                    // wakes the decoder instead of waiting for an OS redraw.
                    self.dirty = true;
                    tracing::info!("video configuration updated");
                }
                VideoEvent::Frame(frame) => {
                    frames += 1;
                    let started = Instant::now();
                    self.decode_frame(frame);
                    decode_time += started.elapsed();
                }
                VideoEvent::End(reason) => {
                    self.session_open = false;
                    tracing::info!(reason, "video stream ended");
                }
            }
        }
        self.frames_pumped += frames as u64;
        if frames > 1 || decode_time > Duration::from_millis(30) {
            tracing::debug!(
                frames,
                decode_ms = decode_time.as_millis(),
                "video frames pumped"
            );
        }
    }

    /// Report the frame counters once every two seconds of a live stream.
    fn report_counters(&mut self) {
        if self.last_report.elapsed() < Duration::from_secs(2) {
            return;
        }
        self.last_report = Instant::now();
        tracing::debug!(
            pumped = self.frames_pumped,
            decoded = self.frames_seen,
            dropped = self.frames_dropped,
            presented = self.frames_presented,
            "mirror frame counters"
        );
    }

    fn decode_frame(&mut self, frame: crate::decode::VideoFrame) {
        if !self.gate.accept(frame.pts_us) {
            self.frames_dropped += 1;
            if self.frames_dropped <= 3 {
                tracing::warn!(pts = frame.pts_us, "frame dropped by the PTS gate");
            }
            return;
        }
        if self.arrivals.len() >= MAX_TRACKED_ARRIVALS {
            self.arrivals.pop_front();
        }
        self.arrivals.push_back((frame.pts_us, frame.received_at));
        let Some(decoder) = &mut self.decoder else {
            return;
        };
        match decoder.decode(&frame) {
            Ok(Some(decoded)) => {
                self.last_flags = frame.flags;
                self.screen_off = frame.flags & video_flags::SCREEN_OFF != 0;
                self.ring.push(decoded);
                self.dirty = true;
                self.frames_seen += 1;
            }
            Ok(None) => {}
            Err(error) => tracing::warn!(%error, "decode failed"),
        }
    }

    fn draw(&mut self) {
        self.pump_events();
        if !self.dirty {
            return;
        }
        let letterbox = self.letterbox();
        let rotation = self
            .video_config
            .as_ref()
            .map_or(0, |config| config.rotation_quarter_turns);
        let screen_off = self.screen_off;
        let fullscreen = self
            .window
            .as_ref()
            .is_some_and(|window| window.fullscreen().is_some());
        let bar = BarState {
            bar: self.bar(),
            hovered: self.hovered,
            active: BUTTONS.map(|button| match button {
                Button::KeepOnTop => self.always_on_top,
                Button::ScreenOff => self.power_off,
                Button::Fullscreen => fullscreen,
                Button::Back | Button::Home | Button::Recents => false,
            }),
        };

        let (Some(surface), Some(device), Some(queue), Some(surface_config)) = (
            &self.surface,
            &self.device,
            &self.queue,
            &self.surface_config,
        ) else {
            return;
        };
        let Some(renderer) = &mut self.renderer else {
            return;
        };
        let surface_frame = match surface.get_current_texture() {
            wgpu::CurrentSurfaceTexture::Success(frame)
            | wgpu::CurrentSurfaceTexture::Suboptimal(frame) => frame,
            wgpu::CurrentSurfaceTexture::Outdated | wgpu::CurrentSurfaceTexture::Lost => {
                surface.configure(device, surface_config);
                return;
            }
            wgpu::CurrentSurfaceTexture::Timeout | wgpu::CurrentSurfaceTexture::Occluded => return,
            wgpu::CurrentSurfaceTexture::Validation => {
                tracing::warn!("surface validation error");
                return;
            }
        };
        // Only a picture that reaches the window is done. Without a surface the
        // next tick draws it again, or a still screen would stay blank.
        self.dirty = false;
        if let Some(frame) = self.ring.latest() {
            renderer.upload(device, queue, &frame.nv12);
        }
        let view = surface_frame
            .texture
            .create_view(&wgpu::TextureViewDescriptor::default());
        renderer.render(device, queue, &view, letterbox, rotation, screen_off, &bar);
        queue.present(surface_frame);
        self.record_presented();
    }

    /// Add one latency sample the first time a decoded frame is presented.
    fn record_presented(&mut self) {
        let Some(pts) = self.ring.latest().map(|frame| frame.pts_us) else {
            return;
        };
        if self.presented_pts == Some(pts) {
            return;
        }
        self.presented_pts = Some(pts);
        self.frames_presented += 1;
        while let Some(&(arrived_pts, arrived_at)) = self.arrivals.front() {
            if arrived_pts > pts {
                break;
            }
            self.arrivals.pop_front();
            if arrived_pts == pts {
                let latency = arrived_at.elapsed();
                if latency > Duration::from_millis(100) {
                    tracing::debug!(latency_ms = latency.as_millis(), "frame presented late");
                }
                if let Some(stats) = &self.config.stats {
                    stats.record(latency);
                }
            }
        }
    }

    fn resize(&mut self, width: u32, height: u32) {
        if width == 0 || height == 0 {
            return;
        }
        if let (Some(surface), Some(device), Some(config)) =
            (&self.surface, &self.device, &mut self.surface_config)
        {
            config.width = width;
            config.height = height;
            surface.configure(device, config);
        }
    }
}

/// Height kept free for the title bar of the window.
const TITLE_BAR: f64 = 40.0;

/// Free part of the primary monitor in physical pixels, without the taskbar:
/// left, top, width and height.
#[cfg(windows)]
fn work_area() -> Option<(f64, f64, f64, f64)> {
    use windows::Win32::Foundation::RECT;
    use windows::Win32::UI::WindowsAndMessaging::{
        SystemParametersInfoW, SPI_GETWORKAREA, SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS,
    };
    let mut area = RECT::default();
    // SAFETY: SPI_GETWORKAREA writes one RECT to the pointer, and `area` is a
    // live RECT for the whole call.
    let read = unsafe {
        SystemParametersInfoW(
            SPI_GETWORKAREA,
            0,
            Some(std::ptr::addr_of_mut!(area).cast()),
            SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS(0),
        )
    };
    read.ok()?;
    Some((
        f64::from(area.left),
        f64::from(area.top),
        f64::from(area.right - area.left),
        f64::from(area.bottom - area.top),
    ))
}

#[cfg(not(windows))]
fn work_area() -> Option<(f64, f64, f64, f64)> {
    None
}

/// Initial window size and position on the primary monitor, see [fit_to_area].
fn fit_to_monitor(
    monitor: Option<winit::monitor::MonitorHandle>,
    width: f64,
    height: f64,
) -> (LogicalSize<f64>, Option<LogicalPosition<f64>>) {
    let Some(monitor) = monitor else {
        return (LogicalSize::new(width, height + toolbar::HEIGHT), None);
    };
    let factor = monitor.scale_factor();
    let (left, top, free_width, free_height) = work_area().unwrap_or_else(|| {
        let position = monitor.position();
        let size = monitor.size();
        (
            f64::from(position.x),
            f64::from(position.y),
            f64::from(size.width),
            f64::from(size.height),
        )
    });
    let (size, position) = fit_to_area(
        LogicalPosition::new(left / factor, top / factor),
        LogicalSize::new(free_width / factor, free_height / factor),
        width,
        height,
    );
    (size, Some(position))
}

/// The video size and the bar, shrunk to fit 90 % of the free area with the
/// same aspect ratio, centred on it. A phone screen is taller than most
/// desktop monitors, and Windows would otherwise clip only the height. The
/// bar is at the bottom, so the window must not reach under the taskbar.
fn fit_to_area(
    origin: LogicalPosition<f64>,
    available: LogicalSize<f64>,
    width: f64,
    height: f64,
) -> (LogicalSize<f64>, LogicalPosition<f64>) {
    let scale = (available.width * 0.9 / width)
        .min((available.height * 0.9 - toolbar::HEIGHT - TITLE_BAR) / height)
        .min(1.0);
    let size = LogicalSize::new(
        (width * scale).round(),
        (height * scale).round() + toolbar::HEIGHT,
    );
    let position = LogicalPosition::new(
        origin.x + (available.width - size.width) / 2.0,
        origin.y + (available.height - size.height - TITLE_BAR) / 2.0,
    );
    (size, position)
}

impl PlayerApp {
    /// Create the native window and its GPU state on the window thread.
    fn open(&mut self, event_loop: &ActiveEventLoop) -> Result<(), PlayerError> {
        let (size, position) = fit_to_monitor(
            event_loop
                .primary_monitor()
                .or_else(|| event_loop.available_monitors().next()),
            f64::from(self.config.width),
            f64::from(self.config.height),
        );
        let mut attributes = Window::default_attributes()
            .with_title(self.config.title.clone())
            .with_inner_size(size)
            .with_min_inner_size(LogicalSize::new(240.0, 240.0));
        if let Some(position) = position {
            attributes = attributes.with_position(position);
        }
        attributes = attributes.with_window_icon(window_icon());
        #[cfg(windows)]
        {
            use winit::platform::windows::WindowAttributesExtWindows;
            attributes = attributes
                .with_drag_and_drop(true)
                .with_taskbar_icon(window_icon());
        }
        let window = Arc::new(event_loop.create_window(attributes)?);
        self.init_gpu(window.clone(), event_loop.owned_display_handle())?;
        self.window = Some(window.clone());
        window.request_redraw();
        Ok(())
    }

    fn on_window_event(&mut self, event: WindowEvent) {
        match event {
            WindowEvent::Resized(size) => {
                self.resize(size.width, size.height);
                self.dirty = true;
                if let Some(window) = &self.window {
                    window.request_redraw();
                }
            }
            WindowEvent::RedrawRequested => self.draw(),
            WindowEvent::CursorMoved { position, .. } => {
                self.on_cursor_moved(position.x as f32, position.y as f32);
            }
            WindowEvent::CursorLeft { .. } if self.hovered.is_some() => self.set_hovered(None),
            WindowEvent::MouseInput { state, button, .. } => {
                self.on_mouse_input(state, button);
            }
            WindowEvent::MouseWheel { delta, .. } => self.on_mouse_wheel(delta),
            WindowEvent::KeyboardInput { event, .. } => self.on_key(&event),
            WindowEvent::ModifiersChanged(modifiers) => {
                self.modifiers = modifiers.state();
                if !self.modifiers.control_key() {
                    self.end_pinch();
                }
            }
            WindowEvent::Ime(Ime::Commit(text)) => {
                if !text.is_empty() {
                    self.config.input.send(InputEvent::Text(text));
                }
            }
            WindowEvent::DroppedFile(path) => self.pending_drops.push(path),
            WindowEvent::HoveredFileCancelled => self.pending_drops.clear(),
            WindowEvent::Focused(false) => {
                self.pressed_button = None;
                self.end_pinch();
                self.modifiers = ModifiersState::empty();
                if let Some(packet) = self.mapper.cancel(self.now_ms()) {
                    self.config.input.send(InputEvent::Packet(packet));
                }
            }
            _ => {}
        }
    }

    /// Periodic work for one event loop turn. `None` closes the window.
    fn tick(&mut self) -> Option<Duration> {
        if self.config.stop.load(Ordering::Relaxed) {
            tracing::info!("mirror window closing");
            return None;
        }
        self.flush_drops();
        self.update_title();
        if self
            .pinch
            .as_ref()
            .is_some_and(|state| state.last_wheel.elapsed() >= PINCH_IDLE)
        {
            self.end_pinch();
        }
        // A still screen sends frames in bursts with gaps longer than two
        // seconds. Poll for as long as the stream is open, otherwise the
        // window sleeps and never reads the frames that follow the gap.
        // Keep a slower poll after the stream ends: the daemon can set the
        // stop flag at any time, and a sleeping event loop would never see it.
        let interval = if self.session_open { 8 } else { 100 };
        if self.session_open {
            if let Some(window) = &self.window {
                window.request_redraw();
            }
            self.report_counters();
        }
        Some(Duration::from_millis(interval))
    }
}

impl WindowHost {
    /// Create a window for every job that arrived while the loop was busy.
    fn drain_jobs(&mut self, event_loop: &ActiveEventLoop) {
        if !self.resumed {
            return;
        }
        while let Ok((config, done)) = self.jobs.try_recv() {
            let mut app = PlayerApp::new(config);
            match app.open(event_loop) {
                Ok(()) => {
                    if let Some(window) = &app.window {
                        self.windows.insert(window.id(), HostEntry { app, done });
                    } else {
                        let _ = done.send(Err(PlayerError::WindowThread(
                            "the mirror window has no handle".to_owned(),
                        )));
                    }
                }
                Err(error) => {
                    tracing::error!(%error, "cannot create the mirror window");
                    let _ = done.send(Err(error));
                }
            }
        }
    }

    /// Close one window and report its result to the waiting daemon thread.
    fn close(&mut self, window_id: WindowId, result: Result<(), PlayerError>) {
        if let Some(entry) = self.windows.remove(&window_id) {
            if let Some(window) = &entry.app.window {
                window.set_visible(false);
            }
            drop(entry.app);
            let _ = entry.done.send(result);
        }
    }
}

impl ApplicationHandler<HostEvent> for WindowHost {
    fn resumed(&mut self, event_loop: &ActiveEventLoop) {
        self.resumed = true;
        self.drain_jobs(event_loop);
    }

    fn user_event(&mut self, event_loop: &ActiveEventLoop, _event: HostEvent) {
        self.drain_jobs(event_loop);
    }

    fn window_event(
        &mut self,
        _event_loop: &ActiveEventLoop,
        window_id: WindowId,
        event: WindowEvent,
    ) {
        if matches!(event, WindowEvent::CloseRequested) {
            self.close(window_id, Ok(()));
            return;
        }
        if let Some(entry) = self.windows.get_mut(&window_id) {
            entry.app.on_window_event(event);
        }
    }

    fn about_to_wait(&mut self, event_loop: &ActiveEventLoop) {
        self.drain_jobs(event_loop);
        let mut closing = Vec::new();
        let mut wait: Option<Duration> = None;
        for (window_id, entry) in &mut self.windows {
            match entry.app.tick() {
                Some(duration) => {
                    wait = Some(wait.map_or(duration, |current| current.min(duration)));
                }
                None => closing.push(*window_id),
            }
        }
        for window_id in closing {
            self.close(window_id, Ok(()));
        }
        if let (Some(duration), false) = (wait, self.windows.is_empty()) {
            event_loop.set_control_flow(ControlFlow::WaitUntil(Instant::now() + duration));
        } else {
            event_loop.set_control_flow(ControlFlow::Wait);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_new_window_stays_above_the_taskbar() {
        // Full HD with a taskbar of 48 pixels, and a taskbar on the left.
        for (left, width, height) in [(0.0, 1920.0, 1032.0), (60.0, 1860.0, 1080.0)] {
            let (size, position) = fit_to_area(
                LogicalPosition::new(left, 0.0),
                LogicalSize::new(width, height),
                1088.0,
                2400.0,
            );
            assert!(position.x >= left && position.y >= 0.0);
            assert!(position.y + TITLE_BAR + size.height <= height);
            let picture = size.height - toolbar::HEIGHT;
            assert!((size.width / picture - 1088.0 / 2400.0).abs() < 0.01);
        }
    }

    #[test]
    fn the_window_icon_has_the_right_size() {
        assert!(window_icon().is_some());
    }

    const CTRL_SHIFT: ModifiersState = ModifiersState::CONTROL.union(ModifiersState::SHIFT);

    #[test]
    fn navigation_shortcuts_need_ctrl_and_shift() {
        let key = Key::Character("H".into());
        assert_eq!(
            window_command(&key, CTRL_SHIFT),
            Some(WindowCommand::Navigate(KEYCODE_HOME))
        );
        assert_eq!(window_command(&key, ModifiersState::SHIFT), None);
        assert_eq!(window_command(&key, ModifiersState::CONTROL), None);
    }

    #[test]
    fn ordinary_shortcuts_still_reach_the_phone() {
        for text in ["c", "v", "x", "a"] {
            assert_eq!(
                window_command(&Key::Character(text.into()), CTRL_SHIFT),
                None
            );
        }
        assert_eq!(
            window_command(&Key::Named(NamedKey::Enter), CTRL_SHIFT),
            None
        );
    }
}
