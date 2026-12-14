//! Views/LanguagePickWindow.cs: the first start's language choice.
// STUB: to be ported.

use crate::app::App;
use opennote_ui::WinId;
use opennote_core::Language;

/// Shows the window. However it closes, it calls `App::language_picked` once, with the language chosen so far.
pub fn open(app: &mut App, suggested: &'static Language) -> WinId {
    app.language_picked(suggested);
    WinId::NONE
}
