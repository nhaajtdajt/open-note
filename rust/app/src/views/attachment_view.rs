//! Views/AttachmentView.cs: what a picture, a video and a recording in the text share, and the recording bar's wave.
// STUB: to be ported. The trait itself is `opennote_ui::editor::Attachment`.

use crate::app::App;
use opennote_core::{image_store, ImageStore};
use opennote_ui::editor::{Attachment, Embed};
use opennote_ui::gfx::*;
use opennote_ui::WinId;
use std::{cell::RefCell, collections::VecDeque, path::{Path, PathBuf}, rc::Rc};

/// The view for an attachment line's path ("images/….png", "videos/….mp4", "voice/….wav"), or None for a path that
/// isn't one of the store's. `win` is the note's window: repaint it when something arrives from another thread.
pub fn make(images: &ImageStore, relative_path: &str, _win: WinId) -> Option<Embed> {
    let file = images.full_path(relative_path)?;
    let picture = relative_path.starts_with("images/");
    let image = picture.then(|| decode_file(&file, 1280).ok().and_then(|p| Image::new(&p).ok())).flatten();
    Some(Rc::new(RefCell::new(Stored { path: relative_path.into(), file, picture, image })))
}

// shortcut: embedded videos and voice open in the system player until their views land.
struct Stored {
    path: String,
    file: PathBuf,
    picture: bool,
    image: Option<Image>,
}

impl Attachment for Stored {
    fn markup(&self) -> String { image_store::line(&self.path) }
    fn file(&self) -> Option<PathBuf> { Some(self.file.clone()) }
    fn size(&self, width: f32, scale: f32) -> Size {
        self.image.as_ref().map_or(Size::new(width.min(135.0), 28.0), |image| {
            let (w, h) = (image.w, image.h);
            let fit = width.min(w as f32 / scale);
            Size::new(fit, fit * h as f32 / w.max(1) as f32)
        })
    }
    fn paint(&self, c: &Canvas, r: Rect, selected: bool, ink: Color) {
        if let Some(image) = &self.image {
            c.clip_round(r, 5.0, |c| c.image(image, r));
        } else {
            c.label(image_store::placeholder(&self.path), &TextStyle::new(UI_TEXT, 12.0), r.inset(4.0), Align::Start, ink);
        }
        c.border(r, 5.0, if selected { 2.0 } else { 1.0 }, if selected { Color(0xFF3388FF) } else { Color(0x26000000) }, Color::CLEAR);
    }
    fn is_picture(&self) -> bool { self.picture }
}

/// A frame, a picture or the end of a recording arrived: the notes' editors measure attachments again.
pub fn resized(_app: &mut App, _win: WinId) {}

/// Can Windows read it as a picture?
pub fn is_readable(file: &Path) -> bool {
    probe(file).is_ok()
}

/// `WaveStrip`: the last seconds of what the microphone hears.
#[derive(Default)]
pub struct WaveStrip {
    levels: VecDeque<f64>,
    fits: std::cell::Cell<usize>,
}

impl WaveStrip {
    pub fn clear(&mut self) {
        self.levels.clear();
        self.fits.set(1);
    }

    pub fn add(&mut self, level: f64) {
        self.levels.push_back(level);
        self.levels.drain(..self.levels.len().saturating_sub(self.fits.get().max(1)));
    }

    pub fn paint(&self, c: &Canvas, r: Rect, ink: Color) {
        self.fits.set((r.w / 4.5) as usize + 1);
        c.clip(r, |c| {
            for (i, level) in self.levels.iter().enumerate() {
                let h = 2.5 + *level as f32 * (r.h - 4.0);
                let bar = Rect::new(r.right() - (self.levels.len() - i) as f32 * 4.5, r.center().y - h / 2.0, 2.6, h);
                c.fill_round(bar, 1.3, ink);
            }
        });
    }
}
