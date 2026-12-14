//! Native mirroring window for LinkForge Pro Mode.
//!
//! The crate owns the operating-system window, the GPU swap chain, the
//! platform video decoder and the mapping from window events to LinkForge
//! input. It does not own the network: the daemon feeds [`VideoEvent`] values
//! through a channel and implements [`InputSink`] and [`DropSink`].
//!
//! ```no_run
//! # fn main() -> Result<(), Box<dyn std::error::Error>> {
//! use std::sync::atomic::AtomicBool;
//! use std::sync::mpsc::channel;
//! use std::sync::Arc;
//! use video_player::{run, DropSink, InputEvent, InputSink, PlayerConfig};
//!
//! struct Inputs;
//! impl InputSink for Inputs {
//!     fn send(&self, _event: InputEvent) {}
//! }
//! struct Drops;
//! impl DropSink for Drops {
//!     fn dropped(&self, _files: Vec<std::path::PathBuf>) {}
//! }
//!
//! let (_sender, events) = channel();
//! let config = PlayerConfig {
//!     title: "Phone screen".to_owned(),
//!     width: 960,
//!     height: 540,
//!     session_tag: 0,
//!     events,
//!     input: Arc::new(Inputs),
//!     drops: Some(Arc::new(Drops)),
//!     notice: Arc::new(video_player::WindowNotice::default()),
//!     stop: Arc::new(AtomicBool::new(false)),
//!     stats: None,
//! };
//! run(config)?;
//! # Ok(())
//! # }
//! ```

pub mod app;
pub mod decode;
pub mod dnd;
pub mod input;
pub mod language;
pub mod render;
pub mod toolbar;

pub use app::{run, PlayerConfig, PlayerError, PlayerStats, PlayerStatsWindow};
pub use decode::{
    annex_b_csd, create_decoder, DecodeError, DecodedFrame, Decoder, FrameRing, Nv12Frame, PtsGate,
    VideoEvent, VideoFrame,
};
pub use dnd::{DropSink, WindowNotice};
pub use input::{
    android_keycode, display_uv, encoder_uv, InputEvent, InputMapper, InputSink, KeyInput, Viewport,
};
pub use render::{RenderError, Renderer};
