//! Services/NoteManager.cs: single owner of all notes and their windows.
// STUB: the signatures are what the rest of the app calls; the bodies are still to be ported.

use crate::app::App;
use crate::views::archive_bin_window::ArchiveBinWindow;
use opennote_core::{AppSettings, FileError, Guid, ImageStore, Note, NoteStore, StoreData};
use opennote_ui::gfx::{Canvas, Size};
use opennote_ui::{later, Event, WinId};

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
    store: NoteStore,
    data: StoreData,
}

impl NoteManager {
    /// The current "what's new" note; settings.json remembers the last one shown.
    pub const WHATS_NEW_ID: &'static str = "tabs";

    pub fn new(mut store: NoteStore, settings: AppSettings) -> Result<NoteManager, FileError> {
        let data = store.load()?;
        let images = ImageStore::new(&store.directory);
        Ok(NoteManager { settings, images, bin: None, store, data })
    }

    pub fn notes(&self) -> &[Note] {
        &self.data.notes
    }

    pub fn note(&self, id: Guid) -> Option<&Note> {
        self.data.note(id)
    }

    pub fn is_first_run(&self) -> bool {
        self.store.is_first_run
    }

    pub fn restore_windows(&mut self) {}
    pub fn create_welcome_note(&mut self) {}
    pub fn create_whats_new_note(&mut self) {}

    pub fn create_note(&mut self, new: NewNote) -> Guid {
        let note = Note { text: new.text, heading: new.heading, ..Default::default() };
        let id = note.id;
        self.data.notes.push(note);
        changed();
        id
    }

    pub fn import_note(&mut self, _file: &[u8]) -> Result<Guid, FileError> {
        Ok(Guid::new())
    }

    pub fn append_text(&mut self, _note: Guid, _text: &str) {}
    /// Shows a note (restoring it from hidden or archived) and focuses it.
    pub fn show_note(&mut self, _note: Guid) {}
    pub fn close_note(&mut self, _note: Guid) {}
    pub fn archive_note(&mut self, _note: Guid) {}
    pub fn delete_forever(&mut self, _note: Guid) {}

    pub fn bring_all_to_front(&mut self) -> bool {
        false
    }
    pub fn hide_all(&mut self) {}
    /// False when there are no notes on the desktop to show or hide.
    pub fn toggle_all(&mut self) -> bool {
        false
    }

    /// Opens the picker, or confirms the one that is open (`pick_notes_window::confirm`).
    pub fn pick_selection(_: &mut App) {}
    pub fn toggle_saved_selection(_: &mut App) {}
    /// The picker's answer: the new saved selection; every other note is hidden.
    pub fn keep_only(&mut self, _chosen: &[Guid]) {}

    pub fn apply_languages(&mut self) {}
    pub fn set_faded(&mut self, _faded: bool) {}
    pub fn refresh_topmost(&mut self) {}

    /// Saves now; what went wrong when the notes couldn't be written.
    pub fn try_save(&mut self) -> Result<(), String> {
        self.store.save(&self.data).map_err(|e| e.message)
    }

    pub fn shutdown(&mut self) {
        let _ = self.try_save();
    }

    /// An event for a note's window (or the bin, or [`WinId::NONE`]).
    pub fn event(_: &mut App, _: WinId, _: &Event) -> bool {
        false
    }

    pub fn paint(&mut self, win: WinId, c: &Canvas) {
        if let Some(bin) = self.bin.as_mut().filter(|b| b.win() == win) {
            bin.paint(c);
        }
    }
}

/// NotesChanged: the list shows it once the current event is over.
fn changed() {
    later(App::notes_changed);
}
