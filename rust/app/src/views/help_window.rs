//! Views/HelpWindow.xaml + .xaml.cs: the how-to card.
// STUB: to be ported.

use crate::app::App;
use opennote_ui::WinId;

/// Makes the window (hidden; the app shows it) and gives it to the app. `Event::CloseRequested` closes it, once.
pub fn open(_app: &mut App) -> WinId {
    WinId::NONE
}
