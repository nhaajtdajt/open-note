//! Decisions behind the "hide/show all" and "saved selection" shortcuts.

use crate::guid::Guid;
use std::collections::HashSet;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FocusAction {
    /// No saved selection yet: let the user pick one.
    Pick,
    /// Show only the saved notes and hide the rest.
    ShowSet,
    /// The saved notes are already the only ones showing: hide everything.
    HideAll,
}

/// The master shortcut hides when every note is showing, and shows all otherwise, so it also
/// brings back the rest while only a selection is showing.
pub fn should_hide_all(note_is_showing: &[bool]) -> bool {
    !note_is_showing.is_empty() && note_is_showing.iter().all(|&shown| shown)
}

pub fn for_focus_shortcut(showing: &HashSet<Guid>, saved: &HashSet<Guid>) -> FocusAction {
    if saved.is_empty() {
        FocusAction::Pick
    } else if showing == saved {
        FocusAction::HideAll
    } else {
        FocusAction::ShowSet
    }
}
