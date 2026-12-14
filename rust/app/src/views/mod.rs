//! One file per view of `src/OpenNote/Views`.

pub mod ai_panel;
pub mod api_keys_window;
pub mod archive_bin_window;
pub mod attachment_view;
pub mod help_window;
pub mod language_pick_window;
pub mod note_window;
pub mod notes_list_window;
pub mod pick_notes_window;
pub mod picture_view;
pub mod video_view;
pub mod voice_view;

use crate::app::App;
use opennote_ui::gfx::Canvas;
use opennote_ui::Event;

/// A window that isn't a note. The app keeps it (see `App::add_view`) until its window is destroyed,
/// and takes it out while one of these runs, so it may use the whole app.
pub trait View {
    fn event(&mut self, app: &mut App, e: &Event) -> bool;
    fn paint(&mut self, c: &Canvas);
    /// Notes were added, removed or changed.
    fn notes_changed(&mut self, _app: &mut App) {}
    /// Asked for again while it was already open.
    fn reopened(&mut self, _app: &mut App) {}
}
