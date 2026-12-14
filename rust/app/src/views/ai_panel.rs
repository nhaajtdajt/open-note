//! Views/AiPanel.xaml + .xaml.cs + AiPanelText.cs: the "Check with AI" popup (loading, two suggestions, or an error).
// STUB: to be ported.

use crate::app::App;
use opennote_core::Correction;
use opennote_ui::{PixelRect, WinId};

/// What the popup tells its note. Each is called with the app, outside any other call into the panel.
pub struct Actions {
    /// One of the two versions was picked (the note decides whether the popup closes).
    pub chosen: Box<dyn Fn(&mut App, &str)>,
    pub retry: Box<dyn Fn(&mut App)>,
    /// The popup is gone (a click elsewhere, Esc, the x, or `WinId::destroy`).
    pub closed: Box<dyn Fn(&mut App)>,
}

/// Shows the popup, loading, below `at` (the end of the checked text, in pixels; 10 DIPs to the left, above it when there
/// is no room), as WPF's Popup with Placement=Bottom and StaysOpen=False does. Written in the display language.
pub fn open(_app: &mut App, _owner: WinId, _at: PixelRect, _actions: Actions) -> WinId {
    WinId::NONE
}

pub fn show_loading(_app: &mut App, _panel: WinId) {}
pub fn show_result(_app: &mut App, _panel: WinId, _c: &Correction, _can_replace: bool) {}
pub fn show_error(_app: &mut App, _panel: WinId, _message: &str) {}
