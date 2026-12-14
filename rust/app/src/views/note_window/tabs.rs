//! NoteWindow.Tabs.cs: notes put together in one window.
// STUB: what other code calls is here under its C# name; the strip, the dragging and the springy effects are to be ported.

use super::NoteWindow;
use crate::app::App;
use crate::note_manager::NoteManager;
use opennote_core::ui::t;
use opennote_core::{Guid, Note, StoreData};
use opennote_ui::gfx::*;
use opennote_ui::menu::{Icon, Item, Menu};
use opennote_ui::{Anim, Event, PixelPoint, PixelRect};

/// The tabs in the header, what is done to them, and the note held over this one.
#[derive(Default)]
pub struct Strip {}

impl Strip {
    /// `Grouped`: more than one tab, as of the last `update_tabs`.
    pub fn grouped(&self) -> bool {
        false
    }

    /// A tab is here (the rest of the header moves the window).
    pub fn contains(&self, _at: Point) -> bool {
        false
    }

    /// Where the title is typed while there are tabs: over its own.
    pub fn title_place(&self) -> Option<Rect> {
        None
    }

    /// `DropCover`: shown while another note is held over this one.
    pub fn paint_cover(&mut self, _glass: Rect, _c: &Canvas) {}
}

impl NoteWindow {
    /// The strip, in `self.boxes.column`. `note` is the front one; the others are in `data`.
    pub(super) fn paint_tabs(&mut self, _note: &Note, _data: &StoreData, _c: &Canvas) {}

    /// Width, in pixels, for this many tabs to show their titles (up to four; more get narrower).
    pub fn width_for_tabs(&self, count: usize) -> i32 {
        ((24.0 + 57.0 + 78.0 * count.min(4) as f64) * self.win.scale() as f64) as i32
    }

    /// True when the mouse is over the part of this note that takes other notes: its top.
    pub fn takes_drop_at(&self, _cursor: PixelPoint) -> bool {
        false
    }
}

/// Mouse events for the strip: every move, leaving, presses, releases and the wheel over a tab, a release of any kind.
/// True when it was the strip's.
pub fn event(_app: &mut App, _id: Guid, _e: &Event) -> bool {
    false
}

/// Takes in what the tabs show when it has changed.
pub fn update_tabs(_m: &mut NoteManager, _id: Guid) {}

/// Ctrl+Tab and Ctrl+Shift+Tab; false when there is only one.
pub fn next_tab(m: &mut NoteManager, id: Guid, step: i32) -> bool {
    let tabs = m.tabs(id);
    let Some(at) = tabs.iter().position(|n| *n == id).filter(|_| tabs.len() > 1) else { return false };
    m.show_tab(tabs[(at as i32 + step).rem_euclid(tabs.len() as i32) as usize]);
    true
}

/// Takes the place of the window that showed the group until now.
pub fn move_to_saved_place(m: &mut NoteManager, id: Guid) {
    if let Some((w, n)) = m.both(id).filter(|(_, n)| n.width > 0) {
        w.win.set_bounds(PixelRect::new(n.x, n.y, n.width, n.height));
    }
}

/// Another tab comes to the front: finish what only makes sense while this note shows.
pub fn leave_front(m: &mut NoteManager, id: Guid) {
    super::finish_input(m, id);
    let Some(w) = m.window(id) else { return };
    super::media::stop_media(w);
    w.win.hide();
    w.squeeze = [Anim::fixed(1.0); 2];
}

/// A note is held over this one: it swells, ready to take it (and shrinks back when the other goes away).
pub fn swell(_m: &mut NoteManager, _id: Guid, _on: bool) {}

/// The front of the group after a drop: takes over at the size the other had swollen to, and settles with a small bounce.
pub fn land(_m: &mut NoteManager, _id: Guid) {}

/// Pops out as a note of its own.
pub fn pop_out(_m: &mut NoteManager, _id: Guid) {}

/// Goes on as a drag of this window (its tab was just pulled out and the button is still down): `super::drag_header`.
pub fn carry_on(_m: &mut NoteManager, _id: Guid) {}

/// Looks for a note under the mouse while this one is dragged. Held there for a moment, it offers to take it.
pub fn track_drop(_m: &mut NoteManager, _id: Guid) {}

pub fn tab_title(note: &Note) -> String {
    let title = note.title();
    if title.is_empty() { t("Untitled").into() } else { title }
}

/// "Put into another note": the notes on the desktop this one can join.
pub fn join_menu(m: &NoteManager, id: Guid) -> Item {
    let mut menu = Menu::new();
    let others = m.joinable_for(id);
    for other in others.iter().filter_map(|n| m.note(*n)) {
        let into = other.id;
        let icon = Icon::Swatch(super::color(super::Paper::of(other).strip, 255));
        let name = Text::new(&tab_title(other), &TextStyle::new(SYSTEM, 12.0), Fit::Trim(220.0));
        let _ = name; // shortcut: a long title isn't cut at 220 DIPs yet, the menu has no widest item
        menu.push(Item::new(tab_title(other), move |a: &mut App| a.notes.merge_notes(id, into)).icon(icon));
    }
    Item::submenu(t("Put into another note as a tab"), menu).enabled(!others.is_empty())
}
