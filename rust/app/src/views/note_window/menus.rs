//! NoteWindow.Menus.cs: the text's menu and the note's menu, and saving a note as a file.

use super::pictures::show_notice;
use super::*;
use crate::views::note_window::tabs::join_menu;
use opennote_core::note_file;
use opennote_core::ui::t_with;
use opennote_core::FileError;
use opennote_platform::dialogs;
use opennote_ui::data::Data;
use opennote_ui::menu::{At, Icon, Item, Menu, MenuButton};
use std::path::Path as File;

/// An item that does something with the manager and this note.
fn item(id: Guid, label: &str, keys: &str, f: impl FnOnce(&mut NoteManager, Guid) + 'static) -> Item {
    Item::new(t(label), move |a: &mut App| f(&mut a.notes, id)).keys(keys)
}

/// An item that does something to the text.
fn on_text(id: Guid, label: &str, keys: &str, f: impl FnOnce(&mut Editor) + 'static) -> Item {
    item(id, label, keys, |m, id| edit(m, id, |w| f(&mut w.editor)))
}

/// Right-click in the text: spelling suggestions, AI check, bold/italic, clipboard. `at`: None when the menu key was pressed.
pub fn open_text_menu(app: &mut App, id: Guid, at: Option<Point>) {
    let reading = app.speech.is_speaking();
    let m = &mut app.notes;
    let Some(w) = m.window(id) else { return };
    w.editor.cancel_composition();
    let caret = w.editor.selection().caret;
    let pointer = at.map_or(caret, |p| w.editor.position_at(p));
    let mut menu = Menu::new();
    if let Some((start, end, word)) = w.editor.misspelled_at(pointer) {
        let suggestions = spelling::suggestions(m, &word);
        if suggestions.is_empty() {
            menu.push(Item::note(t("No spelling suggestions")));
        }
        for suggestion in suggestions {
            let new = suggestion.clone();
            let correct = move |a: &mut App| edit(&mut a.notes, id, |w| w.editor.replace(start, end, &new));
            menu.push(Item::new(suggestion, correct).weight(SEMIBOLD));
        }
        menu.push(item(id, "Ignore", "", move |m, id| edit(m, id, |w| spelling::ignore(w, &word))));
        menu.push(Item::separator());
    }

    let Some((w, note)) = m.both(id) else { return };
    let (free, some) = (!note.is_locked, !w.editor.selection().is_empty());
    let last = w.last_text_color;
    let ask = Item::new(t(if some { "Check with AI" } else { "Check this line with AI" }), move |a: &mut App| ai::start(a, id));
    let read = Item::new(t(if reading { "Stop reading" } else { "Read aloud" }), move |a: &mut App| speech::read_aloud(a, id));
    let can_paste = free && Data::clipboard().is_some_and(|d| d.has_paste_content());
    let (at, win) = match at {
        Some(_) => (At::Mouse, w.win),
        None => {
            let c = w.editor.caret_rect();
            (At::Point(w.win.to_screen(Point::new(c.x, c.bottom()))), w.win)
        }
    };
    let wanted = m.note(id).is_some_and(|n| spelling::wanted(n, &m.settings));
    menu.item(ask.keys("Ctrl+G").icon(Icon::Glyph('\u{E945}', 12.0)))
        .item(read.keys("Ctrl+R"))
        .separator()
        .item(on_text(id, "Bold", "Ctrl+B", Editor::toggle_bold).enabled(free))
        .item(on_text(id, "Italic", "Ctrl+I", Editor::toggle_italic).enabled(free))
        .item(on_text(id, "Strikethrough", "Ctrl+Shift+X", Editor::toggle_strike).enabled(free))
        .item(text_color_menu(id, last).enabled(free))
        .separator()
        .item(on_text(id, "Cut", "Ctrl+X", Editor::cut).enabled(free && some))
        .item(on_text(id, "Copy", "Ctrl+C", |e| _ = e.copy()).enabled(some))
        .item(item(id, "Paste", "Ctrl+V", |m, id| {
            pictures::paste(m, id);
            text_changed(m, id);
        }).enabled(can_paste))
        .separator()
        .item(item(id, "Spell check", "", spelling::toggle).checked(wanted))
        .open(win, at);
}

/// "Text color" submenu: the colors (the one Ctrl+H puts on shows the key) and "No color".
fn text_color_menu(id: Guid, last: &'static str) -> Item {
    let mut menu = Menu::new();
    for c in &palette::TEXT_COLORS {
        let tag = c.tag;
        let keys = if tag == last { "Ctrl+H" } else { "" };
        let icon = Icon::Swatch(color(palette::parse_rgb(c.hex), 255)); // menus are light
        menu.push(item(id, c.name, keys, move |m, id| set_text_color(m, id, Some(tag))).icon(icon));
    }
    Item::submenu(t("Text color"), menu.separator().item(item(id, "No color", "", |m, id| set_text_color(m, id, None))))
}

/// The note's menu, below its button or (None) at the mouse.
pub fn open_menu(app: &mut App, id: Guid, below: Option<Rect>) {
    let m = &mut app.notes;
    let grouped = m.window(id).is_some_and(|w| w.grouped());
    let Some((w, note)) = m.both(id) else { return };
    let (win, font, locked) = (w.win, note.font, note.is_locked);
    let record = if w.media.recording() { "Stop recording" } else { "Record voice" };
    let tint = Item::slider(MIN_OPACITY..=1.0, note.opacity, t("Ctrl+[ and Ctrl+]"),
        |v| t_with("Glass tint {0}", &[&format!("{:.0}%", rounded_opacity(v) * 100.0)]),
        move |a: &mut App, v| set_opacity(&mut a.notes, id, v));
    let size = Item::slider(MIN_FONT..=MAX_FONT, note.font_size, t("Ctrl+wheel, or Ctrl+= / Ctrl+- (Ctrl+0 resets)"),
        |v| t_with("Text size {0}", &[&format!("{}", v.round_ties_even())]),
        move |a: &mut App, v| set_font_size(&mut a.notes, id, v));
    let fonts = [("Mono (Consolas)", NoteFont::Mono), ("Sans", NoteFont::Sans), ("Handwriting", NoteFont::Hand)]
        .into_iter()
        .fold(Menu::new(), |menu, (name, f)| menu.item(item(id, name, "", move |m, id| set_font(m, id, f)).checked(f == font)));

    let mut menu = Menu::new()
        .item(color_row(id, &note.color))
        .item(tint)
        .item(size)
        .separator()
        .item(item(id, "Rename", "F2", begin_title_edit))
        .item(Item::submenu(t("Font"), fonts))
        .item(item(id, "In saved notes (Ctrl+Alt+P list)", "Ctrl+T", |m, id| m.toggle_in_selection(id)).checked(m.is_in_selection(id)))
        .item(item(id, "Lock editing", "Ctrl+L", toggle_lock).checked(locked))
        .item(item(id, "Spell check", "", spelling::toggle).checked(m.note(id).is_some_and(|n| spelling::wanted(n, &m.settings))))
        .item(on_text(id, "Checklist item", "Ctrl+Enter", Editor::toggle_checklist))
        .item(Item::new(t(record), move |a: &mut App| media::toggle_recording(a, id)).keys("Ctrl+Shift+R"))
        .item(Item::new(t("Add a video…"), move |a: &mut App| media::choose_video(a, id)))
        .item(join_menu(m, id));
    if grouped {
        menu.push(item(id, "Take out of the tabs", "", |m, id| m.detach_tab(id, None)));
    }
    let list = Item::new(t("All notes…"), |a: &mut App| a.show_notes_list()).keys(m.settings.notes_list_hotkey.clone());
    menu.item(Item::new(t("Save as file…"), move |a: &mut App| save_as_file(a, id)))
        .separator()
        .item(item(id, "New note", "Ctrl+N", |m, id| _ = m.create_note(NewNote { near: Some(id), ..Default::default() })))
        .item(item(id, "Close note", "Ctrl+W", |m, id| m.close_note(id)))
        .item(item(id, "Archive note", "Ctrl+D", |m, id| m.archive_note(id)))
        .separator()
        .item(list)
        .open(win, below.map_or(At::Mouse, At::Below));
}

/// A row of color swatches (Ctrl+1…8), each drawn as a tiny note with its header.
fn color_row(id: Guid, current: &str) -> Item {
    let buttons = palette::COLORS.iter().enumerate().map(|(i, c)| {
        let is_current = current.eq_ignore_ascii_case(c.hex);
        let paint = move |cv: &Canvas, r: Rect| {
            let r = Rect::new(r.x, r.y, 18.0, 18.0);
            cv.fill_round(r, 5.0, color(palette::parse_rgb(c.hex), 255));
            cv.fill_round(Rect { h: 5.0, ..r }, Corners::top(5.0), color(palette::parse_rgb(c.strip_hex), 255));
            let (width, line) = if is_current { (2.0, Color::hex(0x333333)) } else { (1.0, Color(0x28000000)) };
            cv.border(r, 5.0, width, line, Color::CLEAR);
        };
        MenuButton::new(format!("{} (Ctrl+{})", t(c.name), i + 1), paint, move |a: &mut App| set_color(&mut a.notes, id, c.hex))
    });
    Item::buttons(Size::new(22.0, 18.0), 176.0, buttons.collect())
}

type ExportJob = Box<dyn FnOnce() + Send>;

#[derive(Default)]
pub(crate) struct Exports {
    queue: Option<std::sync::mpsc::Sender<ExportJob>>,
    draining: bool,
}

impl Exports {
    fn submit(&mut self, job: impl FnOnce() + Send + 'static) -> Result<(), String> {
        if self.draining {
            return Err(std::io::Error::from(std::io::ErrorKind::Interrupted).to_string());
        }
        if self.queue.is_none() {
            let (send, receive) = std::sync::mpsc::channel::<ExportJob>();
            std::thread::Builder::new().name("Export notes".into()).spawn(move || {
                for job in receive {
                    job();
                }
            }).map_err(|e| e.to_string())?;
            self.queue = Some(send);
        }
        self.queue.as_ref().unwrap().send(Box::new(job)).map_err(|e| e.to_string())
    }

    /// Call back once accepted jobs finish so slow storage cannot block the UI during quit.
    pub(crate) fn finish(&mut self, resume: impl FnOnce(&mut App) + Send + 'static) -> bool {
        if let Some(queue) = self.queue.take() {
            self.draining = queue.send(Box::new(move || {
                opennote_ui::post(move |app: &mut App| {
                    app.exports.draining = false;
                    resume(app);
                });
            })).is_ok();
        }
        self.draining
    }
}

/// Saves a copy of the note: .onote (everything, to open again in Open Note, here or on another
/// PC) or .txt (just the text). The note itself stays as it is.
fn save_as_file(app: &mut App, id: Guid) {
    let Some((w, note)) = app.notes.both(id) else { return };
    let (win, name) = (w.win, note_file::suggested_name(note));
    let onote = note_file::EXTENSION;
    let names = [format!("{} (*{onote})", t("Open Note note (keeps colors and pictures)")), format!("{} (*.txt)", t("Text only"))];
    let ask = move || dialogs::save_file(Some(win.hwnd()), &[(&names[0], &format!("*{onote}")), (&names[1], "*.txt")], &name);
    outside(ask, move |a: &mut App, chosen| {
        let Some((path, filter)) = chosen else { return };
        let as_text = filter == 1 || path.to_string_lossy().to_lowercase().ends_with(".txt");
        let Some(note) = a.notes.note(id).cloned() else { return };
        let images = a.notes.images.clone();
        let too_big = t("the note's pictures are too big for one file.");
        let submitted = a.exports.submit(move || {
            let result = write_file(&note, &images, &path, as_text, too_big);
            opennote_ui::post(move |a: &mut App| {
                if a.notes.window(id).is_some_and(|w| w.win == win) {
                    let message = match result {
                        Ok(()) => t_with("Saved as {0}", &[&path.file_name().unwrap_or_default().to_string_lossy()]),
                        Err(reason) => t_with("Couldn't save the file: {0}", &[&reason]),
                    };
                    show_notice(&mut a.notes, id, &message);
                }
            });
        });
        if let Err(e) = submitted {
            show_notice(&mut a.notes, id, &t_with("Couldn't save the file: {0}", &[&e]));
        }
    });
}

fn write_file(note: &opennote_core::Note, images: &opennote_core::ImageStore, path: &File, as_text: bool, too_big: &str) -> Result<(), String> {
    // A picture that can't be read now stops the save (with the reason), so a file is never quietly missing
    // one. A picture that is gone is left out.
    let mut unreadable = None;
    let bytes = if as_text {
        note_file::to_text_file(note)
    } else {
        let mut encoded_left = note_file::MAX_BYTES;
        let read = |path: &str| {
            if unreadable.is_some() {
                return None;
            }
            let file = images.full_path(path).filter(|f| f.is_file())?;
            let limit = encoded_left / 4 * 3;
            match attachment_bytes(&file, limit, too_big) {
                Ok(bytes) => {
                    encoded_left -= (bytes.len() as u64).div_ceil(3) * 4;
                    Some(bytes)
                }
                Err(error) => {
                    unreadable = Some(error);
                    None
                }
            }
        };
        note_file::to_onote(note, read).map_err(|e| e.message)?
    };
    if let Some(reason) = unreadable {
        return Err(reason);
    }
    if bytes.len() as u64 > note_file::MAX_BYTES {
        return Err(too_big.to_owned()); // Open Note wouldn't open it again
    }
    note_file::write_file(path, &bytes).map_err(|e| e.message)
}

fn attachment_bytes(file: &File, limit: u64, too_big: &str) -> Result<Vec<u8>, String> {
    use std::io::Read;
    let error = |e: std::io::Error| FileError::new(&e, file).message;
    let input = std::fs::File::open(file).map_err(error)?;
    let size = input.metadata().map_err(error)?.len();
    if size > limit {
        return Err(too_big.into());
    }
    let mut bytes = Vec::with_capacity(size as usize);
    input.take(limit + 1).read_to_end(&mut bytes).map_err(error)?;
    if bytes.len() as u64 > limit {
        return Err(too_big.into());
    }
    Ok(bytes)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn quitting_drains_exports_in_submission_order() {
        use opennote_ui::run;
        let dir = std::env::temp_dir().join(format!("export-order-{}", Guid::new().to_n()));
        run::install(App::scripted(dir.clone()));
        let file = dir.join("note.txt");
        let (release, first) = std::sync::mpsc::channel();
        let (done, finished) = std::sync::mpsc::channel();
        run::with(|app: &mut App| {
            for (text, gate) in [("older", Some(first)), ("newer", None)] {
                let file = file.clone();
                let images = app.notes.images.clone();
                app.exports.submit(move || {
                    if let Some(gate) = gate {
                        gate.recv().unwrap();
                    }
                    let note = opennote_core::Note { text: text.into(), ..Default::default() };
                    write_file(&note, &images, &file, true, "too big").unwrap();
                }).unwrap();
            }
            assert!(app.exports.finish(move |_| { let _ = done.send(()); }));
            assert!(!file.exists());
        });
        release.send(()).unwrap();
        let until = std::time::Instant::now() + std::time::Duration::from_secs(5);
        loop {
            run::pump();
            if finished.try_recv().is_ok() {
                break;
            }
            assert!(std::time::Instant::now() < until);
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
        assert_eq!(std::fs::read_to_string(file).unwrap(), "newer\r\n");
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn export_rejects_a_large_attachment_before_reading_it() {
        let dir = std::env::temp_dir().join(format!("export-limit-{}", Guid::new().to_n()));
        let images = opennote_core::ImageStore::new(&dir);
        let relative = images.new_path("mp4").unwrap();
        let full = images.full_path(&relative).unwrap();
        // A short size budget exercises the same preflight without allocating a large file.
        std::fs::write(&full, b"12345").unwrap();
        assert_eq!(attachment_bytes(&full, 4, "too big").unwrap_err(), "too big");
        assert_eq!(attachment_bytes(&full, 5, "too big").unwrap(), b"12345");
        std::fs::remove_dir_all(dir).unwrap();
    }
}
