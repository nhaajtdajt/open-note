//! NoteWindow.Media.cs: videos and voice recordings in a note.
// STUB: what other code calls is here under its C# name; copying videos, recording and its bar are to be ported.

use super::pictures::{self, show_notice};
use super::{NoteWindow, Paper};
use crate::app::App;
use crate::note_manager::NoteManager;
use crate::views::picture_view;
use opennote_core::ui::t_with;
use opennote_core::{Guid, PictureError};
use opennote_ui::editor::Pos;
use opennote_ui::gfx::{Canvas, Rect};
use opennote_ui::Event;
use std::path::PathBuf;

/// The recording that is running, and its bar.
#[derive(Default)]
pub struct Media {}

impl Media {
    /// The bar shows in place of the date.
    pub fn recording(&self) -> bool {
        false
    }

    /// `RecordBar`, 46 DIPs high.
    pub fn paint(&mut self, _bar: Rect, _p: &Paper, _c: &Canvas) {}
}

/// Mouse events for the bar's buttons: every move, leaving, a press on the bar, a release. True when it was the bar's.
pub fn event(_app: &mut App, _id: Guid, _e: &Event) -> bool {
    false
}

pub fn stop_media(w: &mut NoteWindow) {
    for view in w.editor.attachments() {
        view.borrow_mut().stop();
    }
}

/// Copies files into the note's data folder and puts them in the text, at a place or instead of the selection.
pub fn insert_files(m: &mut NoteManager, id: Guid, files: Vec<PathBuf>, drop_at: Option<Pos>) {
    let mut at = drop_at;
    for file in files.iter().filter(|f| pictures::is_picture_file(f)) {
        match picture_view::save_file(&m.images, file) {
            Ok(path) => pictures::insert(m, id, &path, at.take()),
            Err(PictureError::File(e)) => show_notice(m, id, &t_with("Couldn't add the file: {0}", &[&e.message])),
            Err(PictureError::NotAPicture) => {}
        }
    }
}

/// The menu's "Add a video…".
pub fn choose_video(_app: &mut App, _id: Guid) {}

/// Ctrl+Shift+R: starts recording into this note; again (or ✓) stops and adds it at the caret.
pub fn toggle_recording(_app: &mut App, _id: Guid) {}

/// Stops the microphone; the recording goes into the note, or is thrown away. Nothing when none is running.
pub fn finish_recording(_m: &mut NoteManager, _id: Guid, _keep: bool) {}
