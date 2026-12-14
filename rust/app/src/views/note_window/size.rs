//! NoteWindow.Size.cs: a click on the title renames, a double-click on the header toggles the size.

use super::{begin_title_edit, save_bounds, work_areas, NORMAL};
use crate::app::App;
use crate::note_manager::NoteManager;
use opennote_core::screen_math::{self, PixelPoint, PixelRect};
use opennote_core::size_toggle::{self, PixelSize};
use opennote_core::Guid;
use opennote_ui::{time, WinId};

/// A click on the header renames the note, but a double-click toggles the size. So a click
/// waits one double-click time for a possible second click before it starts renaming.
pub fn schedule_rename(win: WinId, id: Guid) {
    let wait = opennote_platform::system::double_click_ms();
    time::timer((win, "rename"), wait as f64, move |a: &mut App| begin_title_edit(&mut a.notes, id));
}

pub fn cancel_rename(win: WinId) {
    time::cancel((win, "rename"));
}

/// Shrinks a big note to the normal size and remembers its size; the next call restores that size.
pub fn toggle_size(m: &mut NoteManager, id: Guid) {
    let Some((w, note)) = m.both(id) else { return };
    let (win, scale, b) = (w.win, w.win.scale() as f64, w.win.bounds());
    let px = |v: f32| (v as f64 * scale).round_ties_even() as i32;
    let restore = (note.restore_width > 0).then_some(PixelSize { width: note.restore_width, height: note.restore_height });
    let normal = PixelSize { width: px(NORMAL.w), height: px(NORMAL.h) };
    let (size, remember) = size_toggle::next(PixelSize { width: b.width, height: b.height }, restore, normal);

    // Keep the top-left corner, but never let a bigger size run off the screen.
    let area = screen_math::area_for(PixelPoint { x: b.x + b.width / 2, y: b.y + b.height / 2 }, &work_areas());
    win.set_bounds(screen_math::clamp_into(PixelRect { width: size.width, height: size.height, ..b }, area));
    (note.restore_width, note.restore_height) = remember.map_or((0, 0), |r| (r.width, r.height));
    save_bounds(m, id, true); // now, so the Resized event finds nothing new and doesn't take it for the user's hand
    m.note_moved();
}
