//! NoteWindow.Motion.cs: what happens while a note is dragged by its header (shake, throw, archive bin, dropping on a note).
// STUB: what other code calls is here under its C# name. `super::drag_header` moves the window and calls these.

use crate::note_manager::NoteManager;
use opennote_core::Guid;

#[derive(Default)]
pub struct Motion {}

/// The header was grabbed.
pub fn begin_drag(m: &mut NoteManager, id: Guid) {
    stop_motion(m, id);
}

/// The window has moved (also when it wasn't dragged).
pub fn on_drag_moved(_m: &mut NoteManager, _id: Guid) {}

/// The header was let go. `moved`: the note actually changed place.
pub fn end_drag(_m: &mut NoteManager, _id: Guid, _moved: bool) {}

/// Stops any flight or swallow (a new grab, closing, hiding) and puts the bin away.
pub fn stop_motion(_m: &mut NoteManager, _id: Guid) {}

/// The window is going away: nothing may keep running for it.
pub fn end_motion(m: &mut NoteManager, id: Guid) {
    stop_motion(m, id);
}
