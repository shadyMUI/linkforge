//! Operating-system file drop onto the mirrored screen.
//!
//! winit reports one `DroppedFile` event per file and no "drop finished"
//! event. The window collects the paths and flushes them on the next event
//! loop turn, so one drop gesture becomes one batch. Windows sends no cursor
//! events during a drag, so a drop carries no position.

use std::path::PathBuf;
use std::sync::Mutex;

/// Receives a completed drop.
pub trait DropSink: Send + Sync {
    /// Deliver one drop batch.
    fn dropped(&self, files: Vec<PathBuf>);
}

/// One short line the window shows in its title, set from any thread.
#[derive(Debug, Default)]
pub struct WindowNotice(Mutex<Option<String>>);

impl WindowNotice {
    /// Show `text` after the window title; `None` restores the plain title.
    pub fn set(&self, text: Option<String>) {
        if let Ok(mut slot) = self.0.lock() {
            *slot = text;
        }
    }

    /// The line to show now.
    pub fn get(&self) -> Option<String> {
        self.0.lock().ok().and_then(|slot| slot.clone())
    }
}
