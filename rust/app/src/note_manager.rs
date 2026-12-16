//! Services/NoteManager.cs: single owner of all notes and their windows. Windows report edits here; this
//! decides what a note's state is and saves (a little later) after every change.
//!
//! The windows live in here for good (nothing is taken out while it handles an event), so everything here
//! may call any of them. What they do is written as functions of the manager, or of the app, and a note's
//! id: they look the window up and do nothing when it is gone, so a note can close itself in its own handler.

use crate::app::App;
use crate::views::archive_bin_window::ArchiveBinWindow;
use crate::views::note_window::{self, spelling::Spelling, NoteWindow};
use crate::views::pick_notes_window;
use opennote_core::note_visibility::{self, FocusAction};
use opennote_core::ui::t;
use opennote_core::{note_file, note_tabs, translations, AppSettings, DateTime, FileError, Guid, ImageStore, Language, Note, NoteState, NoteStore, StoreData};
use opennote_platform::win32;
use opennote_ui::gfx::{Canvas, Size};
use opennote_ui::{input, later, time, Event, PixelPoint, PixelRect, WinId};
use std::collections::{HashMap, HashSet};

const SAVE_DELAY: f64 = 500.0;
const RETRY_DELAY: f64 = 3000.0;
const SAVE: time::TimerKey = (WinId::NONE, "save notes");

/// What a new note starts with (CreateNote's optional parameters).
pub struct NewNote {
    /// Next to the note it was created from, else where the mouse is.
    pub near: Option<Guid>,
    pub text: String,
    pub heading: String,
    pub color: Option<String>,
    /// False for a note an AI agent writes: it shows up without taking the keyboard from the user.
    pub activate: bool,
    /// Opens it in the middle of the main screen at this size (in DIPs), not at the mouse.
    pub centered: Option<Size>,
}

impl Default for NewNote {
    fn default() -> Self {
        NewNote { near: None, text: String::new(), heading: String::new(), color: None, activate: true, centered: None }
    }
}

pub struct NoteManager {
    pub settings: AppSettings,
    pub images: ImageStore,
    /// The archive bin: one at most, while a note is dragged or thrown.
    pub bin: Option<ArchiveBinWindow>,
    pub spelling: Spelling,
    store: NoteStore,
    data: StoreData,
    windows: HashMap<Guid, NoteWindow>,
    dirty: bool,
    save_failure_reported: bool,
    last_save_error: String,
    recordings_to_save: Vec<String>,
    #[cfg(test)]
    save: fn(&NoteStore, &StoreData) -> Result<(), FileError>,
    picker: WinId,
    last_active: Option<Guid>,
}

/// Where a note is and how big.
#[derive(Clone, Copy)]
struct Spot {
    at: PixelRect,
    restore: (i32, i32),
}

impl NoteManager {
    /// The current "what's new" note. Change it (and [`whats_new_text`]) for a release that should tell
    /// people what changed; settings.json remembers the last one shown.
    pub const WHATS_NEW_ID: &'static str = "3.0.0";

    pub fn new(mut store: NoteStore, settings: AppSettings) -> Result<NoteManager, FileError> {
        let data = store.load()?;
        let images = ImageStore::new(&store.directory);
        if store.loaded_cleanly {
            images.delete_unreferenced(data.notes.iter().map(|n| n.text.as_str()), &store.other_note_files());
        }
        Ok(NoteManager {
            settings,
            images,
            bin: None,
            spelling: Spelling::default(),
            store,
            data,
            windows: HashMap::new(),
            dirty: false,
            save_failure_reported: false,
            last_save_error: String::new(),
            recordings_to_save: Vec::new(),
            #[cfg(test)]
            save: NoteStore::save,
            picker: WinId::NONE,
            last_active: None,
        })
    }

    pub fn notes(&self) -> &[Note] {
        &self.data.notes
    }

    pub fn note(&self, id: Guid) -> Option<&Note> {
        self.data.note(id)
    }

    /// For the windows, which change what a note looks like and then say [`note_edited`](Self::note_edited) or
    /// [`note_moved`](Self::note_moved).
    pub fn note_mut(&mut self, id: Guid) -> Option<&mut Note> {
        self.data.notes.iter_mut().find(|n| n.id == id)
    }

    pub fn window(&mut self, id: Guid) -> Option<&mut NoteWindow> {
        self.windows.get_mut(&id)
    }

    pub fn attachment_resized(&mut self, win: WinId) {
        if let Some(window) = self.windows.values_mut().find(|w| w.win == win) {
            window.editor.attachment_resized();
        }
    }

    /// A window with its note.
    pub fn both(&mut self, id: Guid) -> Option<(&mut NoteWindow, &mut Note)> {
        Some((self.windows.get_mut(&id)?, self.data.notes.iter_mut().find(|n| n.id == id)?))
    }

    /// The same, and where its pictures are.
    pub fn all_three(&mut self, id: Guid) -> Option<(&mut NoteWindow, &mut Note, &ImageStore)> {
        Some((self.windows.get_mut(&id)?, self.data.notes.iter_mut().find(|n| n.id == id)?, &self.images))
    }

    pub fn is_first_run(&self) -> bool {
        self.store.is_first_run
    }

    pub fn restore_windows(&mut self) {
        for note in self.open_notes() {
            self.open_window(note, false, None, None);
        }
    }

    // ---------- Tabs: several notes in one window (see note_tabs) ----------

    /// The notes sharing this note's window, in order (just itself when it is on its own).
    pub fn tabs(&self, note: Guid) -> Vec<Guid> {
        note_tabs::tabs(&self.data, note)
    }

    fn front(&self, note: Guid) -> Guid {
        note_tabs::front(&self.data, note)
    }

    /// Brings a tab to the front of its window.
    pub fn show_tab(&mut self, note: Guid) {
        self.switch(self.front(note), note, true);
    }

    /// Shows `to` in the place of `from`, another tab of the same window.
    fn switch(&mut self, from: Guid, to: Guid, activate: bool) {
        note_tabs::activate(&mut self.data, to);
        if from != to {
            self.take_place(self.spot(from), to);
            self.open_window(to, activate, None, None);
            self.draw_before_hiding(to);
            self.hide_behind(from);
        } else {
            self.open_window(to, activate, None, None);
        }
        self.note_moved();
    }

    fn draw_before_hiding(&mut self, note: Guid) {
        if let Some(win) = self.window(note).map(|w| w.win) {
            win.invalidate();
            win.paint_before_next_job();
        }
    }

    /// Hides a tab that isn't in front any more, once the new one has been drawn, so the desktop never flashes through.
    fn hide_behind(&mut self, note: Guid) {
        note_window::finish_input(self, note);
        let Some(win) = self.window(note).map(|w| w.win) else { return };
        // After the new one's first paint, which also waits for the end of this event.
        later(move |a: &mut App| {
            // By now it may be in front again (quick switching), taken out of the group, or closed.
            let m = &mut a.notes;
            if m.window(note).is_some_and(|w| w.win == win) && m.front(note) != note {
                note_window::leave_front(m, note);
            }
        });
    }

    fn spot(&self, note: Guid) -> Option<Spot> {
        let n = self.note(note)?;
        Some(Spot { at: PixelRect::new(n.x, n.y, n.width, n.height), restore: (n.restore_width, n.restore_height) })
    }

    fn take_place(&mut self, from: Option<Spot>, to: Guid) {
        if let (Some(Spot { at, restore }), Some(n)) = (from, self.note_mut(to)) {
            (n.x, n.y, n.width, n.height) = (at.x, at.y, at.width, at.height);
            (n.restore_width, n.restore_height) = restore;
            note_window::move_to_saved_place(self, to);
        }
    }

    /// Puts a note (and its tabs) into another note's window. Nothing in either note changes.
    pub fn merge_notes(&mut self, moved: Guid, target: Guid) {
        let (host, front) = (self.front(target), self.front(moved));
        if host == front || self.note(host).is_none() || self.note(front).is_none() {
            return;
        }
        note_tabs::merge(&mut self.data, front, host);
        self.take_place(self.spot(host), front);
        self.open_window(front, true, None, None);
        let count = self.tabs(front).len();
        let room = self.window(front).map_or(0, |w| w.width_for_tabs(count)); // room for the titles
        if let Some(n) = self.note_mut(front) {
            n.width = n.width.max(room);
        }
        note_window::move_to_saved_place(self, front);
        note_window::update_tabs(self, front);
        note_window::land(self, front);
        self.draw_before_hiding(front);
        self.hide_behind(host);
        self.changed();
    }

    /// Takes a tab out as a note on its own: at the mouse and still being dragged, or just beside the window.
    pub fn detach_tab(&mut self, note: Guid, mouse: Option<PixelPoint>) {
        let tabs = self.tabs(note);
        if tabs.len() < 2 {
            return;
        }
        let front = self.front(note);
        let spot = self.spot(front);
        note_tabs::detach(&mut self.data, note);
        if front == note {
            // The rest stay where they were; this window is the one that moves away.
            let next = self.front(beside(&tabs, note));
            self.take_place(spot, next);
            self.open_window(next, false, None, None);
            note_window::update_tabs(self, next);
            self.draw_before_hiding(next);
            later(move |a: &mut App| a.notes.finish_detach(note, mouse));
        } else {
            self.take_place(spot, note);
            note_window::update_tabs(self, front);
            self.finish_detach(note, mouse);
        }
    }

    fn finish_detach(&mut self, note: Guid, mouse: Option<PixelPoint>) {
        if let Some(n) = self.note_mut(note) {
            (n.x, n.y) = match mouse {
                Some(spot) => (spot.x - 70, spot.y - 36),
                None => (n.x + 36, n.y + 36),
            };
        }
        self.open_window(note, true, None, None);
        note_window::move_to_saved_place(self, note);
        note_window::update_tabs(self, note);
        if mouse.is_none() {
            note_window::pop_out(self, note);
        } else {
            note_window::carry_on(self, note);
        }
        self.changed();
    }

    pub fn move_tab(&mut self, note: Guid, index: usize) {
        note_tabs::move_to(&mut self.data, note, index);
        self.note_moved();
    }

    pub fn close_all_tabs(&mut self, note: Guid) {
        let front = self.front(note);
        let mut tabs = self.tabs(note);
        tabs.sort_by_key(|n| *n == front); // the front one last: no need to show each in turn
        for tab in tabs {
            self.close_note(tab);
        }
    }

    /// Notes on the desktop that aren't in this one's window already.
    pub fn joinable_for(&self, note: Guid) -> Vec<Guid> {
        let tabs = self.tabs(note);
        self.open_notes().into_iter().filter(|n| !tabs.contains(n)).collect()
    }

    /// The topmost other note with its top under the mouse.
    pub fn note_under(&self, dragged: Guid, mouse: PixelPoint) -> Option<Guid> {
        let from = self.windows.get(&dragged)?.win;
        let candidates: HashMap<isize, Guid> =
            self.windows.iter().filter(|(id, w)| **id != dragged && w.takes_drop_at(mouse)).map(|(id, w)| (w.win.hwnd().0 as isize, *id)).collect();
        if candidates.is_empty() {
            return None;
        }
        std::iter::successors(win32::window_below(from.hwnd()), |h| win32::window_below(*h)).find_map(|h| candidates.get(&(h.0 as isize)).copied())
    }

    /// Takes a note off the desktop. When it is the front tab, its neighbour is shown in its place
    /// first; when it is another one, the strip just loses it.
    fn leave(&mut self, note: Guid, leave: impl FnOnce(&mut StoreData)) {
        let tabs = self.tabs(note);
        let front = self.front(note) == note;
        let showing = self.window(note).is_some_and(|w| w.win.visible());
        let spot = self.spot(note);
        leave(&mut self.data);
        if tabs.len() > 1 {
            let next = if front { beside(&tabs, note) } else { self.front(*tabs.iter().find(|n| **n != note).unwrap_or(&note)) };
            if front {
                note_tabs::activate(&mut self.data, next);
                self.take_place(spot, next);
                if showing {
                    self.open_window(next, true, None, None);
                    self.draw_before_hiding(next);
                }
            }
            note_window::update_tabs(self, next);
        }
        if front && showing && tabs.len() > 1 {
            let old = self.window(note).map(|w| w.win);
            later(move |a: &mut App| {
                let m = &mut a.notes;
                if m.note(note).is_none_or(|n| n.state != NoteState::Visible)
                    && old.is_some_and(|old| m.window(note).is_some_and(|w| w.win == old))
                {
                    m.close_window(note);
                }
            });
        } else {
            self.close_window(note);
        }
        self.changed();
    }

    /// The first note, in the display language: a few things to try.
    pub fn create_welcome_note(&mut self) {
        let text = welcome_text(&self.settings);
        self.create_note(NewNote { text, heading: t("Welcome to Open Note").into(), ..Default::default() });
    }

    /// Once after an update: one window with a tab for every translation.
    pub fn create_whats_new_note(&mut self) {
        if self.settings.read_failed || self.settings.whats_new_seen == Self::WHATS_NEW_ID
            || self.settings.update(&self.store.directory, |s| s.whats_new_seen = Self::WHATS_NEW_ID.into()).is_some()
        {
            return;
        }

        let display = self.settings.display_language();
        let mut active = None;
        let mut tabs = Vec::with_capacity(Language::all().len());
        for (index, language) in Language::all().iter().enumerate() {
            let heading = if language.code == "zh" { "中文" } else { language.native_name };
            let note = Note {
                heading: heading.into(),
                text: whats_new_text(index),
                color: self.settings.default_color.clone(),
                opacity: self.settings.default_opacity,
                font: self.settings.default_font,
                ..Default::default()
            };
            let id = note.id;
            self.data.notes.push(note);
            if let Some(&previous) = tabs.last() {
                note_tabs::merge(&mut self.data, id, previous);
            }
            tabs.push(id);
            if language == display {
                active = Some(id);
            }
        }
        let active = active.unwrap_or(tabs[0]);
        note_tabs::activate(&mut self.data, active);
        self.open_window(active, false, None, Some(Size::new(680.0, 400.0)));
        let spot = self.spot(active);
        for tab in tabs.into_iter().filter(|&id| id != active) {
            self.take_place(spot, tab);
        }
        self.changed();
        self.save_now();
    }

    /// After your languages change: spell check (and its dictionary) follow them in every open note.
    pub fn apply_languages(&mut self) {
        for id in self.window_ids() {
            note_window::spelling::apply_languages(self, id);
        }
    }

    /// Fades every open note to 10% (another app is in use), or brings them back.
    pub fn set_faded(&mut self, faded: bool) {
        for w in self.windows.values_mut() {
            w.set_faded(faded);
        }
    }

    pub fn create_note(&mut self, new: NewNote) -> Guid {
        let note = Note {
            heading: new.heading,
            text: new.text,
            color: new.color.unwrap_or_else(|| self.settings.default_color.clone()),
            opacity: self.settings.default_opacity,
            font_size: self.settings.default_font_size,
            font: self.settings.default_font,
            ..Default::default()
        };
        let id = note.id;
        self.data.notes.push(note);
        // Next to the note it was created from, else where the mouse is (so the note lands on the monitor you're using).
        let near = new.near.and_then(|n| self.note(n)).map(|n| PixelPoint { x: n.x + 32, y: n.y + 32 });
        self.open_window(id, new.activate, Some(near.unwrap_or_else(at_the_mouse)), new.centered);
        self.changed();
        id
    }

    /// Opens an .onote file as a new note (its pictures are copied into this data folder), at the mouse, in front.
    pub fn import_note(&mut self, file: &[u8]) -> Result<Guid, FileError> {
        self.import_note_guarded(file, &|| true).map(|id| id.expect("import was not cancelled"))
    }

    pub(crate) fn import_note_guarded(&mut self, file: &[u8], active: &dyn Fn() -> bool) -> Result<Option<Guid>, FileError> {
        let mut paths = Vec::new();
        let note = note_file::from_onote(file, |bytes, extension| {
            let path = self.images.save(bytes, extension)?;
            paths.push(path.clone());
            Ok(path)
        });
        let active = active();
        if note.is_err() || !active {
            for path in paths.iter().filter_map(|path| self.images.full_path(path)) {
                let _ = std::fs::remove_file(path);
            }
        }
        if !active {
            return Ok(None);
        }
        let mut note = note?;
        let at = at_the_mouse();
        if note.width > 0 && note.height > 0 {
            (note.x, note.y) = (at.x, at.y); // its saved size, brought fully on screen when it opens
        }
        let id = note.id;
        self.data.notes.push(note);
        self.open_window(id, true, Some(at), None);
        self.changed();
        Ok(Some(id))
    }

    /// Adds lines at the end of a note; an open note shows them right away.
    pub fn append_text(&mut self, note: Guid, text: &str) {
        let Some(n) = self.note_mut(note) else { return };
        let line_ends = ['\r', '\n'];
        n.text = if n.text.trim_matches(line_ends).is_empty() { text.into() } else { format!("{}\r\n{text}", n.text.trim_end_matches(line_ends)) };
        note_window::reload_text(self, note);
        self.note_edited(note);
    }

    /// Shows a note (restoring it from hidden or archived) and focuses it.
    pub fn show_note(&mut self, note: Guid) {
        let front = self.front(note); // before it counts as a tab again
        let Some(n) = self.note_mut(note) else { return };
        n.state = NoteState::Visible;
        self.switch(front, note, true);
        note_window::update_tabs(self, note);
        self.changed();
    }

    /// Closes a note's window (the x button). The note stays in the list, not in the Archive;
    /// an empty note is simply discarded.
    pub fn close_note(&mut self, note: Guid) {
        self.put_away(note, NoteState::Hidden);
    }

    pub fn archive_note(&mut self, note: Guid) {
        self.put_away(note, NoteState::Archived);
    }

    /// A title being typed (F2) is kept: the × and the menu don't take focus, so it isn't committed
    /// by itself. A recording still running is stopped and added. Either can make an empty note one to keep.
    fn put_away(&mut self, note: Guid, state: NoteState) {
        note_window::finish_input(self, note);
        let Some(n) = self.note(note) else { return };
        if n.is_empty() {
            return self.delete_forever(note);
        }
        self.leave(note, |data| {
            if let Some(n) = data.notes.iter_mut().find(|n| n.id == note) {
                n.state = state;
            }
        });
    }

    pub fn delete_forever(&mut self, note: Guid) {
        if self.note(note).is_none() {
            return;
        }
        self.leave(note, |data| {
            note_tabs::detach(data, note);
            data.notes.retain(|n| n.id != note);
            data.focus_set.retain(|n| *n != note);
        });
    }

    /// Shows every visible-state note above other apps. Returns false when there are none.
    pub fn bring_all_to_front(&mut self) -> bool {
        let visible = self.open_notes();
        let Some(&last) = visible.last() else { return false };
        for &note in &visible {
            self.open_window(note, false, None, None);
        }
        for &note in &visible {
            note_window::bring_to_front(self, note);
        }
        let focus = self.last_active.filter(|id| visible.contains(id)).unwrap_or(last);
        note_window::activate_and_focus(self, focus);
        true
    }

    /// Temporarily hides all note windows (they come back on the next show-all or restart).
    pub fn hide_all(&mut self) {
        for id in self.window_ids() {
            note_window::hide(self, id);
        }
        later(|a: &mut App| a.trim_soon(2.0));
    }

    /// The notes whose windows are on the desktop: of notes sharing a window, the front tab.
    fn open_notes(&self) -> Vec<Guid> {
        self.data.notes.iter().filter(|n| n.state == NoteState::Visible).map(|n| n.id).filter(|id| self.front(*id) == *id).collect()
    }

    fn showing_ids(&self) -> HashSet<Guid> {
        self.open_notes().into_iter().filter(|id| self.windows.get(id).is_some_and(|w| w.win.visible())).collect()
    }

    /// The saved selection, without notes that were hidden, archived or deleted since. One picked tab picks its window.
    fn saved_selection(&self) -> HashSet<Guid> {
        self.open_notes().into_iter().filter(|n| self.tabs(*n).iter().any(|t| self.is_in_selection(*t))).collect()
    }

    /// True when the note is in the saved selection (the pin button; the Ctrl+Alt+P list).
    pub fn is_in_selection(&self, note: Guid) -> bool {
        self.data.focus_set.contains(&note)
    }

    /// The pin button: adds the note to the saved selection, or takes it out.
    pub fn toggle_in_selection(&mut self, note: Guid) {
        match self.data.focus_set.iter().position(|n| *n == note) {
            Some(i) => drop(self.data.focus_set.remove(i)),
            None => self.data.focus_set.push(note),
        }
        self.changed();
        self.refresh_pins();
    }

    fn refresh_pins(&mut self) {
        for id in self.window_ids() {
            note_window::update_chrome(self, id, false);
        }
    }

    /// The master shortcut: hides every note when all are showing; otherwise shows them all,
    /// which also brings back the rest while only the saved selection is showing.
    /// False when there are no notes on the desktop to show or hide.
    pub fn toggle_all(&mut self) -> bool {
        let (showing, open) = (self.showing_ids(), self.open_notes());
        if open.is_empty() {
            return false;
        }
        if note_visibility::should_hide_all(&open.iter().map(|n| showing.contains(n)).collect::<Vec<_>>()) {
            self.hide_all();
        } else {
            self.bring_all_to_front();
        }
        true
    }

    /// Shows only the saved selection, or hides everything if exactly that is already showing.
    pub fn toggle_saved_selection(app: &mut App) {
        let m = &mut app.notes;
        let saved = m.saved_selection();
        match note_visibility::for_focus_shortcut(&m.showing_ids(), &saved) {
            FocusAction::Pick => Self::pick_selection(app),
            FocusAction::HideAll => m.hide_all(),
            FocusAction::ShowSet => m.show_only(&saved),
        }
    }

    fn show_only(&mut self, keep: &HashSet<Guid>) {
        for note in self.open_notes() {
            if keep.contains(&note) {
                self.open_window(note, false, None, None);
                note_window::bring_to_front(self, note);
            } else {
                note_window::hide(self, note); // hidden only for now; the master shortcut brings it back
            }
        }
        if let Some(first) = self.open_notes().into_iter().find(|n| keep.contains(n)) {
            note_window::activate_and_focus(self, first);
        }
        later(|a: &mut App| a.trim_soon(2.0));
    }

    /// Shows every note and asks which ones to keep. Enter, or the same shortcut again, saves
    /// that choice as the (single) saved selection, hides the others and closes the picker.
    pub fn pick_selection(app: &mut App) {
        let picker = app.notes.picker;
        if picker != WinId::NONE && picker.exists() {
            return pick_notes_window::confirm(app, picker);
        }
        if !app.notes.bring_all_to_front() {
            return;
        }
        let (saved, open) = (app.notes.saved_selection(), app.notes.open_notes());
        let preselected: Vec<Guid> = open.iter().copied().filter(|n| saved.is_empty() || saved.contains(n)).collect();
        app.notes.picker = pick_notes_window::open(app, &open, &preselected);
    }

    /// The picker's answer: the new saved selection; every other note is hidden.
    pub fn keep_only(&mut self, chosen: &[Guid]) {
        self.data.focus_set = chosen.to_vec();
        self.changed();
        self.refresh_pins();
        self.show_only(&chosen.iter().copied().collect());
    }

    pub fn note_edited(&mut self, note: Guid) {
        if let Some(n) = self.note_mut(note) {
            n.modified_utc = DateTime::utc_now();
        }
        self.changed();
    }

    /// Position/size/appearance changes: saved, but nothing a list needs to redraw for.
    pub fn note_moved(&mut self) {
        self.dirty = true;
        save_in(SAVE_DELAY);
    }

    /// Applies the "keep notes on top" setting to every open note.
    pub fn refresh_topmost(&mut self) {
        for w in self.windows.values() {
            w.win.set_topmost(self.settings.keep_notes_on_top);
        }
    }

    pub fn note_activated(&mut self, note: Guid) {
        self.last_active = Some(note);
    }

    /// Saves what isn't saved yet; what went wrong when the notes couldn't be written.
    pub fn try_save(&mut self) -> Result<(), String> {
        if self.dirty {
            self.save_now();
        }
        if self.dirty { Err(self.last_save_error.clone()) } else { Ok(()) }
    }

    pub fn shutdown(&mut self) {
        let _ = self.try_save();
        for id in self.window_ids() {
            self.close_window(id);
        }
        let _ = self.try_save(); // a title being renamed is only committed as its window closes
    }

    pub fn finish_inputs(&mut self) {
        for id in self.window_ids() {
            note_window::finish_input(self, id);
        }
    }

    pub fn recording_added(&mut self, path: String) {
        self.recordings_to_save.push(path);
        self.note_moved();
    }

    /// Opens a note's window, shows it and, with `activate`, gives it the keyboard.
    fn open_window(&mut self, note: Guid, activate: bool, spawn: Option<PixelPoint>, centered: Option<Size>) {
        if !self.windows.contains_key(&note) {
            let Some(n) = self.data.note(note) else { return };
            let window = NoteWindow::new(n, &self.settings, &self.images, spawn, centered);
            self.windows.insert(note, window);
            note_window::opened(self, note);
        }
        if let Some(w) = self.window(note) {
            w.win.show();
        }
        if activate {
            note_window::bring_to_front(self, note);
            note_window::activate_and_focus(self, note);
        }
    }

    fn close_window(&mut self, note: Guid) {
        note_window::finish_input(self, note);
        note_window::closing(self, note);
        if let Some(w) = self.windows.remove(&note) {
            w.win.destroy();
        }
    }

    fn window_ids(&self) -> Vec<Guid> {
        self.windows.keys().copied().collect()
    }

    /// The text, state, color… of a note is different: save, and the list shows it once the current event is over.
    fn changed(&mut self) {
        self.note_moved();
        later(App::notes_changed);
    }

    fn save_now(&mut self) {
        time::cancel(SAVE);
        let recordings = self.recordings_to_save.iter().try_for_each(|path| self.images.publish_recording(path));
        let result = recordings.and_then(|()| {
            #[cfg(test)]
            { (self.save)(&self.store, &self.data) }
            #[cfg(not(test))]
            { self.store.save(&self.data) }
        });
        match result {
            Ok(()) => {
                if !self.recordings_to_save.is_empty() {
                    let saved: HashSet<_> = self.data.notes.iter().flat_map(|n| opennote_core::image_store::referenced(&n.text)).collect();
                    for path in self.recordings_to_save.drain(..) {
                        if saved.contains(path.as_str()) {
                            self.images.recording_saved(&path);
                        }
                    }
                }
                (self.dirty, self.save_failure_reported) = (false, false);
            }
            Err(e) => {
                self.last_save_error = e.message;
                // Keep the data in memory and retry; tell the user once rather than on every keystroke.
                if !std::mem::replace(&mut self.save_failure_reported, true) {
                    let reason = self.last_save_error.clone();
                    later(move |a: &mut App| a.save_failed(&reason));
                }
                save_in(RETRY_DELAY);
            }
        }
    }

    /// An event for a note's window or one of its popups (or the bin, or [`WinId::NONE`]).
    pub fn event(app: &mut App, win: WinId, e: &Event) -> bool {
        let owner = app.notes.windows.iter().find(|(_, w)| w.owns(win)).map(|(id, _)| *id);
        owner.is_some_and(|id| note_window::event(app, id, win, e))
    }

    pub fn paint(&mut self, win: WinId, c: &Canvas) {
        if let Some(bin) = self.bin.as_mut().filter(|b| b.win() == win) {
            return bin.paint(c);
        }
        if let Some((id, w)) = self.windows.iter_mut().find(|(_, w)| w.owns(win)) {
            if let Some(note) = self.data.note(*id) {
                w.paint(win, note, &self.data, c);
            }
        }
    }
}

#[cfg(test)]
#[path = "../tests/support/disk_full.rs"]
mod disk_full;

/// The neighbour that takes the place of a tab that goes: the next one, or the one before the last.
fn beside(tabs: &[Guid], note: Guid) -> Guid {
    let at = tabs.iter().position(|n| *n == note).unwrap_or(0);
    tabs.get(at + 1).or(at.checked_sub(1).and_then(|i| tabs.get(i))).copied().unwrap_or(note)
}

fn at_the_mouse() -> PixelPoint {
    let p = input::cursor();
    PixelPoint { x: p.x - 60, y: p.y - 12 }
}

fn save_in(ms: f64) {
    time::timer(SAVE, ms, |a: &mut App| a.notes.save_now());
}

fn whats_new_text(language_index: usize) -> String {
    let translate = |english: &'static str| translations::find(english, language_index).unwrap_or(english);
    let news = [
        "Tabs: hold one note over another and let go to group them. Each keeps its title, color and mark. Drag a tab out to separate it.",
        "Voice: click the mic next to the pin or press Ctrl+Shift+R to record. Use the player in the note to listen again.",
        "Videos: drop a video file onto a note to play it there.",
        "Strikethrough: select any text and press Ctrl+Shift+X.",
        "Open Note now runs on Rust. It’s much lighter and faster, but this new version may still crash. If anything breaks, email me right away at {0}",
        "Open Note is nearing 1,000 downloads. Thank you! 🎉",
        "A fun question for France: why so many downloads there? If you’re in France, tell me at {0}",
    ];
    let lines = news.map(|n| format!("• {}\r\n", translate(n))).concat();
    format!("{lines}\r\n{}", translate("You can delete this note: it won't come back.")).replace("{0}", "nhatdat2905@gmail.com")
}

fn welcome_text(s: &AppSettings) -> String {
    let tries = ["Drag the header to move me", "Click the title to rename me", "Type /> for a box, /- for a bullet", "Right-click the header for colors"];
    let keys = [(&s.new_note_hotkey, "new note"), (&s.toggle_all_hotkey, "show or hide notes"), (&s.notes_list_hotkey, "all notes")];
    let tries = tries.map(|x| format!("☐ {}\r\n", t(x))).concat();
    format!("{tries}\r\n{}", keys.map(|(key, does)| format!("{key}  {}", t(does))).join("\r\n"))
}

#[test]
fn whats_new_is_localized_and_has_the_contact_address() {
    let texts: Vec<_> = (0..Language::all().len()).map(whats_new_text).collect();
    assert_eq!(texts.len(), 7);
    let mut points: [HashSet<&str>; 8] = Default::default();
    for (index, text) in texts.iter().enumerate() {
        assert_eq!(text.matches("nhatdat2905@gmail.com").count(), 2);
        assert!(text.ends_with(translations::find("You can delete this note: it won't come back.", index).unwrap()));
        let lines: Vec<_> = text.lines().filter(|line| !line.is_empty()).collect();
        assert_eq!(lines.len(), 8);
        for (translations, line) in points.iter_mut().zip(lines) {
            translations.insert(line);
        }
    }
    assert!(points.iter().all(|translations| translations.len() == 7));
}
