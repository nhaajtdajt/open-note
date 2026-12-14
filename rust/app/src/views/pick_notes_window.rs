//! Views/PickNotesWindow.xaml + .xaml.cs: which notes to keep on screen.
// STUB: to be ported.

use crate::app::App;
use opennote_ui::WinId;
use opennote_core::Guid;

/// Shows the picker with these notes (in this order), some already chosen. Confirming calls `app.notes.keep_only`.
pub fn open(_app: &mut App, _notes: &[Guid], _preselected: &[Guid]) -> WinId {
    WinId::NONE
}

/// The shortcut pressed again while it is open: the same as Enter.
pub fn confirm(app: &mut App, picker: WinId) {
    use opennote_ui::{Application, Event, Key, Mods};
    app.event(picker, &Event::KeyDown { key: Key::ENTER, mods: Mods::NONE, repeat: false });
}
