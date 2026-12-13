//! Operating-system file drop onto the mirrored screen.
//!
//! winit reports one `DroppedFile` event per file and no "drop finished"
//! event. The window collects the paths and flushes them on the next event
//! loop turn, so one drop gesture becomes one batch.

use crate::input::Viewport;
use std::path::PathBuf;

/// One file dropped at a point inside the mirrored screen.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DroppedFile {
    /// Local path of the dropped file.
    pub path: PathBuf,
    /// X in encoder pixels.
    pub x: u32,
    /// Y in encoder pixels.
    pub y: u32,
}

/// Receives a completed drop. The daemon uploads the files and asks the phone
/// to share them at the given point.
pub trait DropSink: Send + Sync {
    /// Deliver one drop batch.
    fn dropped(&self, files: Vec<DroppedFile>);
}

/// Keeps the last cursor position so a drop lands where the user pointed.
#[derive(Debug, Default)]
pub struct DropMapper {
    cursor: Option<(f32, f32)>,
}

impl DropMapper {
    /// Remember the latest cursor position.
    pub fn set_cursor(&mut self, x: f32, y: f32) {
        self.cursor = Some((x, y));
    }

    /// Forget the cursor, for example when it leaves the window.
    pub fn clear_cursor(&mut self) {
        self.cursor = None;
    }

    /// Map a batch of dropped paths to encoder pixels.
    ///
    /// A drop outside the video area, or a drop with no cursor position, is
    /// ignored: the phone has no sensible target for it.
    pub fn map(&self, paths: Vec<PathBuf>, viewport: &Viewport) -> Vec<DroppedFile> {
        let Some((cursor_x, cursor_y)) = self.cursor else {
            return Vec::new();
        };
        let Some((x, y)) = viewport.map(cursor_x, cursor_y) else {
            return Vec::new();
        };
        let x = x.max(0.0) as u32;
        let y = y.max(0.0) as u32;
        paths
            .into_iter()
            .map(|path| DroppedFile { path, x, y })
            .collect()
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    fn viewport() -> Viewport {
        Viewport {
            window_width: 100.0,
            window_height: 100.0,
            video_width: 100.0,
            video_height: 100.0,
            rotation: 0,
        }
    }

    #[test]
    fn drop_lands_at_the_cursor() {
        let mut mapper = DropMapper::default();
        mapper.set_cursor(25.0, 75.0);
        let files = mapper.map(vec![PathBuf::from("photo.jpg")], &viewport());
        assert_eq!(files.len(), 1);
        assert_eq!(files[0].x, 25);
        assert_eq!(files[0].y, 75);
    }

    #[test]
    fn drop_without_a_cursor_is_ignored() {
        let mapper = DropMapper::default();
        assert!(mapper
            .map(vec![PathBuf::from("photo.jpg")], &viewport())
            .is_empty());
    }

    #[test]
    fn drop_on_a_letterbox_bar_is_ignored() {
        let mut mapper = DropMapper::default();
        let view = Viewport {
            window_width: 200.0,
            window_height: 100.0,
            video_width: 100.0,
            video_height: 100.0,
            rotation: 0,
        };
        mapper.set_cursor(5.0, 50.0);
        assert!(mapper
            .map(vec![PathBuf::from("photo.jpg")], &view)
            .is_empty());
    }
}
