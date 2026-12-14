//! Views/NotesListWindow.xaml + .xaml.cs: all notes and the archive.
// STUB: to be ported.

use crate::app::App;
use opennote_ui::WinId;

/// Makes the window (hidden; the app shows it) and gives it to the app. `View::reopened` is called after every showing: focus the search box.
pub fn open(_app: &mut App) -> WinId {
    WinId::NONE
}
