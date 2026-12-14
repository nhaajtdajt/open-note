//! Views/AttachmentView.cs: what a picture, a video and a recording in the text share, and the recording bar's wave.
// STUB: to be ported. The trait itself is `opennote_ui::editor::Attachment`.

use crate::app::App;
use opennote_core::ImageStore;
use opennote_ui::editor::Embed;
use opennote_ui::gfx::{Canvas, Color, Rect};
use opennote_ui::WinId;
use std::path::Path;

/// The view for an attachment line's path ("images/….png", "videos/….mp4", "voice/….wav"), or None for a path that
/// isn't one of the store's. `win` is the note's window: repaint it when something arrives from another thread.
pub fn make(_images: &ImageStore, _relative_path: &str, _win: WinId) -> Option<Embed> {
    None
}

/// A frame, a picture or the end of a recording arrived: the notes' editors measure attachments again.
pub fn resized(_app: &mut App, _win: WinId) {}

/// Can Windows read it as a picture?
pub fn is_readable(_file: &Path) -> bool {
    false
}

/// `WaveStrip`: the last seconds of what the microphone hears.
#[derive(Default)]
pub struct WaveStrip {}

impl WaveStrip {
    pub fn clear(&mut self) {}
    pub fn add(&mut self, _level: f64) {}
    pub fn paint(&self, _c: &Canvas, _r: Rect, _ink: Color) {}
}
