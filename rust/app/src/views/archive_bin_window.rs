//! Views/ArchiveBinWindow.xaml + .xaml.cs: the bin in the corner while a note is dragged or thrown.
// STUB: to be ported. Kept by NoteManager (`bin`), not a `View`: the note being dragged drives it.

use opennote_ui::gfx::Canvas;
use opennote_ui::{PixelPoint, PixelRect, WinId};

pub struct ArchiveBinWindow {
    win: WinId,
}

impl ArchiveBinWindow {
    /// `animate`: false when effects are off, the bin just appears and disappears.
    pub fn new(_animate: bool) -> ArchiveBinWindow {
        ArchiveBinWindow { win: WinId::NONE }
    }

    pub fn win(&self) -> WinId {
        self.win
    }

    /// Everything at and beyond the bin, towards the screen corner.
    pub fn zone(&self) -> PixelRect {
        PixelRect::default()
    }

    /// The middle of the bin in screen pixels: where a note gets drawn into.
    pub fn center(&self) -> PixelPoint {
        PixelPoint { x: 0, y: 0 }
    }

    /// Flush in the bottom-right corner of `area`, right behind the note being dragged.
    pub fn place_on(&mut self, _area: PixelRect, _behind: WinId) {}
    pub fn slide_in(&mut self) {}
    pub fn set_hot(&mut self, _hot: bool) {}
    pub fn swallow(&mut self) {}
    /// Slides away and destroys its window, also when this value is dropped meanwhile.
    pub fn slide_out_and_close(&mut self) {}
    pub fn paint(&mut self, _c: &Canvas) {}
}
