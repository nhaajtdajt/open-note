//! NoteWindow.Pictures.cs: pasting and dropping pictures and files, and the short messages above the text.
//! (Pictures in the text, copying, cutting and deleting them are the editor's.)

use super::mark::open_popup;
use super::{activate_and_focus, media, NoteWindow};
use crate::app::App;
use crate::note_manager::NoteManager;
use crate::views::attachment_view;
use opennote_core::ui::t_with;
use opennote_core::{image_store, Guid};
use opennote_ui::data::Data;
use opennote_ui::editor::Pos;
use opennote_ui::gfx::*;
use opennote_ui::{time, Event, WinId};
use std::path::Path;

const EXTENSIONS: [&str; 9] = ["png", "jpg", "jpeg", "gif", "bmp", "tif", "tiff", "webp", "heic"];

pub fn extension(file: &Path) -> String {
    file.extension().unwrap_or_default().to_string_lossy().to_lowercase()
}

pub fn is_picture_file(file: &Path) -> bool {
    EXTENSIONS.contains(&extension(file).as_str())
}

/// Files a note takes when pasted or dropped.
pub fn is_attachable(file: &Path) -> bool {
    is_picture_file(file) || image_store::VIDEO_EXTENSIONS.contains(&extension(file).as_str()) || extension(file) == "wav"
}

/// Would letting go of these files here add any?
pub fn takes(w: &NoteWindow, data: &Data) -> bool {
    !w.editor.read_only && data.files().iter().any(|f| is_attachable(f))
}

/// Files let go over the text; false leaves the drop to the editor.
pub fn drop(m: &mut NoteManager, id: Guid, data: &Data, at: Point) -> bool {
    let Some(w) = m.window(id) else { return false };
    if w.editor.read_only || data.files().is_empty() {
        return false;
    }
    w.editor.cancel_composition();
    let at = w.editor.position_at(at);
    let taken = try_insert(m, id, data, Some(at));
    if taken {
        activate_and_focus(m, id);
    }
    taken
}

/// Ctrl+V and the menu's Paste.
pub fn paste(m: &mut NoteManager, id: Guid) {
    let Some(data) = Data::clipboard() else { return };
    let Some(w) = m.window(id).filter(|w| !w.editor.read_only) else { return };
    w.editor.cancel_composition();
    if try_insert(m, id, &data, None) {
        return;
    }
    if let Some(w) = m.window(id) {
        w.editor.paste(&data);
    }
}

/// Pastes or drops pictures: image files copied in Explorer, screenshots (Win+Shift+S) and
/// images copied from a browser. Clipboard data that also carries text (Word, Excel) pastes
/// as text, so copying a table never turns into a picture of it.
fn try_insert(m: &mut NoteManager, id: Guid, data: &Data, drop_at: Option<Pos>) -> bool {
    let files: Vec<_> = data.files().into_iter().filter(|f| is_attachable(f) && f.is_file()).collect();
    if !files.is_empty() {
        let mut at = drop_at;
        if let Some(markup) = data.note_selection() {
            let paths: Vec<_> = image_store::referenced(&markup).collect();
            if let Some((w, _, images)) = m.all_three(id) {
                w.editor.cancel_composition();
                if let Some(at) = at {
                    w.editor.select(at, at);
                }
                if !paths.is_empty() && paths.iter().all(|p| images.full_path(p).is_some_and(|f| files.contains(&f))) {
                    w.editor.paste_markup(&markup, |p| attachment_view::make(images, p, w.win));
                    super::text_changed(m, id);
                    return true;
                }
                // A different data folder needs copies of the attachments.
                w.editor.paste(data);
                at = Some(w.editor.selection().caret);
            }
        }
        media::insert_files(m, id, files, at);
        return true;
    }
    if data.text().is_some_and(|text| !text.trim().is_empty()) {
        return false;
    }
    let png = match (data.png(), data.bitmap()) {
        (Some(png), _) => Ok(png), // keeps transparency, unlike the bitmap format
        (None, Some(bitmap)) => bitmap.to_png().map_err(|e| e.message()),
        (None, None) => return false,
    };
    match png.and_then(|png| m.images.save(&png, "png").map_err(|e| e.message)) {
        Ok(path) => insert(m, id, &path, drop_at),
        Err(reason) => show_notice(m, id, &t_with("Couldn't add the picture: {0}", &[&reason])),
    }
    true
}

/// Puts an attachment on a line of its own, at a place or instead of the selection, with the caret left on
/// the line after it so you can keep typing.
pub fn insert(m: &mut NoteManager, id: Guid, relative_path: &str, at: Option<Pos>) {
    let Some((w, _, images)) = m.all_three(id) else { return };
    if let Some(at) = at {
        w.editor.select(at, at);
    }
    if let Some(embed) = attachment_view::make(images, relative_path, w.win) {
        w.editor.insert_attachments(vec![embed]);
    }
}

// ---------- A short message above the text that goes away by itself ----------

pub struct Notice {
    pub win: WinId,
    text: Text,
}

pub fn show_notice(m: &mut NoteManager, id: Guid, message: &str) {
    let Some(w) = m.window(id) else { return };
    let text = Text::new(message, &TextStyle::new(SYSTEM, 12.0), Fit::Wrap(280.0));
    if let Some(old) = w.notice.take() {
        old.win.destroy();
    }
    let win = open_popup(w.win, w.boxes.text, Size::new(text.size.w.ceil() + 20.0, text.size.h.ceil() + 12.0), 0.0, true);
    w.notice = Some(Notice { win, text });
    win.show();
    time::timer((win, "gone"), 4000.0, move |a: &mut App| {
        if let Some(w) = a.notes.window(id).filter(|w| w.notice.as_ref().is_some_and(|n| n.win == win)) {
            w.notice = None;
            win.destroy();
        }
    });
}

pub fn notice_event(w: &mut NoteWindow, e: &Event) -> bool {
    if let Some(notice) = w.notice.take_if(|_| matches!(e, Event::Dismissed)) {
        notice.win.destroy();
    }
    true
}

impl Notice {
    pub fn paint(&self, c: &Canvas) {
        c.fill_round(Rect::at(Point::default(), c.size()), 6.0, Color(0xEE2B2B2B));
        c.text(&self.text, Point::new(10.0, 6.0), Color::WHITE);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cutting_and_pasting_an_attachment_keeps_both_captions() {
        use crate::note_manager::NewNote;
        use opennote_ui::run;

        #[link(name = "kernel32")]
        unsafe extern "system" { fn SetErrorMode(mode: u32) -> u32; }
        unsafe { SetErrorMode(0x8003); }
        let folder = std::env::temp_dir().join(format!("mixed-paste-{}", Guid::new().to_n()));
        run::install(App::scripted(folder.clone()));
        run::with(|app: &mut App| {
            let m = &mut app.notes;
            let path = m.images.save(&[1], "png").unwrap();
            let text = format!("**before**\r\n{}\r\nafter", image_store::line(&path));
            let source = m.create_note(NewNote { text: text.clone(), activate: false, ..Default::default() });
            let destination = m.create_note(NewNote { activate: false, ..Default::default() });
            let w = m.window(source).unwrap();
            w.editor.select_all();
            let data = w.editor.copied().offered();
            w.editor.delete_selection();
            super::super::text_changed(m, source);
            assert!(m.note(source).unwrap().text.is_empty());
            assert!(try_insert(m, destination, &data, None));
            super::super::text_changed(m, destination);
            assert_eq!(m.note(destination).unwrap().text, text);
            m.shutdown();
        });
        run::pump();
        std::fs::remove_dir_all(folder).unwrap();
    }

    #[test]
    fn what_a_note_takes() {
        for yes in ["a.png", "B.JPG", "c.heic", "d.mp4", "e.MOV", "f.wav"] {
            assert!(is_attachable(Path::new(yes)), "{yes}");
        }
        for no in ["a.txt", "b", "c.mp3", ".png"] {
            assert!(!is_attachable(Path::new(no)), "{no}");
        }
    }
}
