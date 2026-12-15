//! Views/NotesListWindow.xaml + .xaml.cs: all notes and the archive.
use crate::app::App;
use crate::views::View;
use opennote_core::{note_search, palette, ui::{t, t_with}, AppIdentity, DateTime, DateTimeKind, Note, NoteState};
use opennote_platform::{dialogs, system};
use opennote_ui::editor::{Editor, Kind, Look};
use opennote_ui::gfx::*;
use opennote_ui::widgets::{self, BarLook, List, Press};
use opennote_ui::{outside, time, Button, Cursor, Event, Key, Mods, Place, WinId, WindowSpec};
use std::cell::RefCell;
use std::rc::Rc;

const FONT: &str = "Segoe UI Variable Text, Segoe UI, Segoe UI Symbol";
const TEXT: TextStyle = TextStyle::new(FONT, 13.0);
const META: TextStyle = TextStyle::new(FONT, 11.0);
const MUTED: Color = Color::hex(0x6B6B6B);

/// The display data shared by the list and picker (C# NoteItem).
pub struct NoteItem {
    pub note: Note,
    pub title: String,
    pub preview: String,
    pub meta: String,
    pub swatch: Color,
    pub strip_swatch: Color,
}

impl NoteItem {
    pub fn new(note: &Note) -> Self {
        let title = format!("{}{}", if note.is_important { "★ " } else { "" }, if note.is_empty() { t("(empty note)").into() } else { note.title() });
        let mut parts = Vec::new();
        if note.state == NoteState::Hidden { parts.push(t("closed").to_string()); }
        if note.is_locked { parts.push(t("locked").to_string()); }
        parts.push(system::format_list(unix_millis(note.modified_utc)));
        let meta = parts.join(", ");
        let meta = meta.chars().next().map_or(String::new(), |first| first.to_uppercase().chain(meta[first.len_utf8()..].chars()).collect());
        let color = |(r, g, b)| Color::rgb(r, g, b);
        Self { note: note.clone(), title, preview: note.preview(), meta, swatch: color(palette::parse_rgb(&note.color)), strip_swatch: color(palette::strip(&note.color)) }
    }
}

fn unix_millis(date: DateTime) -> i64 {
    let mut ticks = date.ticks;
    if date.kind == DateTimeKind::Local {
        let iso = date.to_iso();
        let offset = &iso[iso.len().saturating_sub(6)..];
        if let (Some(hours), Some(minutes)) = (offset.get(1..3).and_then(|s| s.parse::<i64>().ok()), offset.get(4..6).and_then(|s| s.parse::<i64>().ok())) {
            ticks -= (hours * 60 + minutes) * 600_000_000 * if offset.starts_with('-') { -1 } else { 1 };
        }
    }
    (ticks - 621_355_968_000_000_000) / 10_000
}

fn matching_notes<'a>(notes: &'a [Note], archive: bool, query: &str) -> Vec<&'a Note> {
    let mut found: Vec<_> = notes.iter().filter(|n| (n.state == NoteState::Archived) == archive && note_search::matches(n, query)).collect();
    found.sort_by(|a, b| b.is_important.cmp(&a.is_important).then(b.modified_utc.ticks.cmp(&a.modified_utc.ticks)));
    found
}

fn delete_title(title: &str) -> String {
    let units: Vec<_> = title.encode_utf16().take(41).collect();
    if units.len() > 40 { String::from_utf16_lossy(&units[..40]) + "…" } else { title.into() }
}

#[derive(Clone, Copy, PartialEq)]
enum Focus { Search, New, Notes, Archive, List }

struct NotesList {
    win: WinId,
    search: Editor,
    list: List,
    items: Vec<NoteItem>,
    archive: bool,
    tabs: [String; 2],
    tab_press: [Press; 2],
    new: Press,
    footer: String,
    empty: String,
    focus: Focus,
    row_button: Option<(usize, usize)>,
    row_held: Option<(usize, usize)>,
}

/// Makes the window (hidden; the app shows it) and gives it to the app. `View::reopened` is called after every showing: focus the search box.
pub fn open(app: &mut App) -> WinId {
    let win = WindowSpec {
        title: "Open Note", place: Place::Center(Size::new(440.0, 560.0)), framed: true, resizable: true, tool: false,
        min: Size::new(340.0, 300.0), back: Color::hex(0xF3F3F3), ..Default::default()
    }.create();
    let search = Editor::new(win, Kind::Line, Look { padding: [28.0, 7.0, 8.0, 7.0], ..Look::plain(TEXT) });
    let mut view = NotesList {
        win, search, list: List::new(BarLook::Thin(Color::BLACK)), items: vec![], archive: false,
        tabs: Default::default(), tab_press: [Press::default(); 2], new: Press::default(),
        footer: t_with("Double-click a note to open it. Press Delete to archive. {0} shows or hides your notes from anywhere.", &[&app.notes.settings.toggle_all_hotkey]),
        empty: String::new(), focus: Focus::Search, row_button: None, row_held: None,
    };
    view.refresh(app);
    view.layout();
    app.add_view(win, Box::new(Rc::new(RefCell::new(view))));
    win
}

impl NotesList {
    fn refresh(&mut self, app: &App) {
        let selected = self.list.selection().and_then(|i| self.items.get(i)).map(|i| i.note.id);
        let notes = app.notes.notes();
        let archived = notes.iter().filter(|n| n.state == NoteState::Archived).count();
        self.tabs = [format!("{}  {}", t("Notes"), notes.len() - archived), format!("{}  {}", t("Archive"), archived)];
        let query = self.search.text();
        self.items = matching_notes(notes, self.archive, &query).into_iter().map(NoteItem::new).collect();
        self.list.selected.clear();
        self.measure_rows();
        if let Some(i) = self.items.iter().position(|i| Some(i.note.id) == selected) { self.list.select(i); }
        self.empty = if !query.trim().is_empty() { t("No notes match your search.").into() }
            else if self.archive { t("Archived notes show up here.\nArchive a note with Ctrl+D.").into() }
            else { t_with("No notes yet.\nPress {0} anywhere to create one.", &[&app.notes.settings.new_note_hotkey]) };
        self.row_button = None;
        self.row_held = None;
        self.win.invalidate();
    }

    fn measure_rows(&mut self) {
        let scale = self.win.scale();
        let line = TEXT.height();
        let base = 24.0 + line + META.height();
        let (without_preview, with_preview) = (snap(base, scale), snap(base + line + 2.0, scale));
        self.list.set_rows(self.items.iter().map(|item| if item.preview.is_empty() { without_preview } else { with_preview }).collect());
    }

    fn layout(&mut self) {
        let s = self.win.scale();
        let px = |n| snap(n, s);
        let size = self.win.size();
        let width = size.w - 32.0;
        let h = px(TEXT.height() + 16.0);
        let new_width = ((Text::single(t("New note"), &TEXT).size.w + Text::single("\u{E710}", &TextStyle::new(ICONS, 11.0)).size.w + 30.0) * s).ceil() / s;
        self.new.rect = Rect::new(size.w - 16.0 - new_width, px(14.0), new_width, h);
        self.search.set_rect(Rect::new(16.0 + px(1.0), px(14.0) + px(1.0), (width - new_width - 8.0 - px(1.0) * 2.0).max(0.0), h - px(1.0) * 2.0));
        let y = px(14.0) + h + px(14.0);
        let mut x = 16.0 + px(2.0);
        for i in 0..2 {
            let w = snap(Text::single(&self.tabs[i], &TEXT).size.w, s);
            self.tab_press[i].rect = Rect::new(x, y, w, px(TEXT.height()) + px(6.0) + px(2.0));
            x += w + px(18.0);
        }
        let footer = Text::new(&self.footer, &META, Fit::Wrap((width - px(2.0)).max(0.0)));
        let top = y + self.tab_press[0].rect.h + px(10.0);
        self.list.rect = Rect::new(16.0 + px(1.0), top + px(1.0), (width - px(1.0) * 2.0).max(0.0),
            (size.h - px(10.0) - px(footer.size.h) - px(6.0) - top - px(1.0) * 2.0).max(0.0));
        self.list.arrange();
    }

    fn focus(&mut self, focus: Focus) {
        self.focus = focus;
        self.search.set_focus(focus == Focus::Search);
        self.list.focused = focus == Focus::List;
        self.win.invalidate();
    }

    fn button_rect(&self, row: usize, action: usize) -> Option<Rect> {
        let px = |n| snap(n, self.win.scale());
        let r = self.list.row_rect(row)?.pad(0.0, px(1.0), 0.0, px(1.0));
        let n = if self.archive { 2.0 } else { 1.0 };
        Some(Rect::new(r.right() - px(6.0) - 28.0 * (n - action as f32), px(r.center().y - 14.0), 28.0, 28.0))
    }

    fn button_at(&self, point: Point) -> Option<(usize, usize)> {
        let row = self.list.row_at(point)?;
        (0..if self.archive { 2 } else { 1 }).find(|a| self.button_rect(row, *a).is_some_and(|r| r.contains(point))).map(|a| (row, a))
    }

    fn delete(&self, app: &App, row: usize) {
        let Some(item) = self.items.get(row) else { return };
        let (id, win) = (item.note.id, self.win);
        let Some(note) = app.notes.note(id) else { return };
        let text = t_with("Delete \"{0}\" permanently?\nThis can't be undone.", &[&delete_title(&note.title())]);
        outside(move || win.exists() && dialogs::ask_yes_no(Some(win.hwnd()), AppIdentity::NAME, &text), move |app: &mut App, yes| {
            if yes && app.notes.note(id).is_some() { app.notes.delete_forever(id); }
        });
    }

    fn action(&self, app: &mut App, row: usize, action: usize) {
        let Some(item) = self.items.get(row) else { return };
        match (self.archive, action) {
            (false, _) => app.notes.archive_note(item.note.id),
            (true, 0) => app.notes.show_note(item.note.id),
            (true, _) => self.delete(app, row),
        }
    }

    fn event(&mut self, app: &mut App, e: &Event) -> bool {
        self.layout();
        match *e {
            Event::Destroyed => { time::cancel((self.win, "refresh-list")); self.search.set_focus(false); return true; }
            Event::CloseRequested => { self.win.destroy(); return true; }
            Event::Deactivated => self.search.set_focus(false),
            Event::Activated => self.search.set_focus(self.focus == Focus::Search),
            Event::ScaleChanged => self.measure_rows(),
            Event::KeyDown { key, mods, .. } => {
                if key == Key::of('F') && mods == Mods::CTRL { self.focus(Focus::Search); self.search.select_all(); return true; }
                if key == Key::of('N') && mods == Mods::CTRL { app.notes.create_note(Default::default()); return true; }
                if key == Key::ESC {
                    if self.search.is_empty() { self.win.destroy(); } else { self.search.set_text(""); self.refresh(app); }
                    return true;
                }
                if key == Key::TAB && (mods == Mods::NONE || mods == Mods::SHIFT) {
                    let order = [Focus::Search, Focus::New, if self.archive { Focus::Archive } else { Focus::Notes }, Focus::List];
                    let from = order.iter().position(|f| *f == self.focus).unwrap_or(0);
                    self.focus(order[(from + if mods.shift { 3 } else { 1 }) % 4]);
                    return true;
                }
                if self.focus == Focus::Search && !self.items.is_empty() {
                    if key == Key::DOWN { self.list.select(self.list.selection().unwrap_or(0)); self.focus(Focus::List); return true; }
                    if key == Key::ENTER { app.notes.show_note(self.items[0].note.id); return true; }
                }
                if self.focus == Focus::New && (key == Key::ENTER || key == Key::SPACE) { app.notes.create_note(Default::default()); return true; }
                if matches!(self.focus, Focus::Notes | Focus::Archive) && matches!(key, Key::LEFT | Key::RIGHT | Key::UP | Key::DOWN) {
                    self.archive = !self.archive; self.focus(if self.archive { Focus::Archive } else { Focus::Notes }); self.refresh(app); return true;
                }
                if self.focus == Focus::List {
                    if let Some(row) = self.list.selection() {
                        if key == Key::ENTER { app.notes.show_note(self.items[row].note.id); return true; }
                        if key == Key::DELETE { self.action(app, row, usize::from(self.archive)); return true; }
                    }
                }
            }
            Event::MouseMove { at, .. } => {
                let hot = self.button_at(at);
                if hot != self.row_button { self.row_button = hot; self.win.invalidate(); }
                if let Some((row, action)) = hot {
                    let tip = if !self.archive { "Archive" } else if action == 0 { "Restore to desktop" } else { "Delete permanently" };
                    if let Some(r) = self.button_rect(row, action) { self.win.tip(r, t(tip)); }
                }
            }
            Event::MouseLeave => { self.row_button = None; self.win.invalidate(); }
            Event::CaptureLost => { self.row_held = None; self.win.invalidate(); }
            Event::MouseDown { at, button: Button::Left, clicks, .. } => {
                if let Some(button) = self.button_at(at) {
                    self.row_button = Some(button); self.row_held = Some(button); self.win.capture_mouse(); self.win.invalidate(); return true;
                }
                if self.search.rect().contains(at) { self.focus(Focus::Search); }
                if self.new.rect.contains(at) { self.focus(Focus::New); }
                for i in 0..2 {
                    if self.tab_press[i].rect.contains(at) { self.focus(if i == 0 { Focus::Notes } else { Focus::Archive }); }
                }
                if self.list.row_at(at).is_some() {
                    self.focus(Focus::List);
                    if clicks == 2 {
                        self.list.event(self.win, e);
                        if let Some(i) = self.list.selection() { app.notes.show_note(self.items[i].note.id); }
                        return true;
                    }
                }
            }
            Event::MouseUp { at, button: Button::Left, .. } if self.row_held.is_some() => {
                let held = self.row_held.take(); self.win.release_mouse(); self.win.invalidate();
                if held == self.button_at(at) { if let Some((row, action)) = held { self.action(app, row, action); } }
                return true;
            }
            _ => {}
        }
        if self.new.event(self.win, e) { app.notes.create_note(Default::default()); return true; }
        if self.new.hot && matches!(e, Event::MouseMove { .. }) { self.win.set_cursor(Cursor::Hand); self.win.tip(self.new.rect, t("New note")); }
        for i in 0..2 {
            if self.tab_press[i].event(self.win, e) { self.archive = i == 1; self.refresh(app); }
            if self.tab_press[i].hot && matches!(e, Event::MouseMove { .. }) { self.win.set_cursor(Cursor::Hand); }
        }
        self.list.event(self.win, e);
        let handled = self.search.event(e).handled();
        if self.search.take_changed() { self.refresh(app); }
        handled
    }

    fn paint(&mut self, c: &Canvas) {
        self.layout();
        let search = self.search.rect().inset(-c.snap(1.0));
        c.border(search, 8.0, 1.0, Color::hex(0xE2E2E2), Color::WHITE);
        c.label("\u{E721}", &TextStyle::new(ICONS, 12.0), search.pad(11.0, 0.0, 0.0, 0.0), Align::Start, MUTED);
        if self.search.is_empty() { c.label(t("Search notes  (Ctrl+F)"), &TEXT, search.pad(33.0, 0.0, 0.0, 0.0), Align::Start, Color::hex(0x9A9A9A)); }
        self.search.paint(c);
        let r = self.new.rect;
        c.fill_round(r, 8.0, Color::hex(if self.new.hot { 0xFBDB5C } else { 0xFFE680 }));
        c.label("\u{E710}", &TextStyle::new(ICONS, 11.0), r.pad(12.0, 0.0, 0.0, 0.0), Align::Start, Color::BLACK);
        c.label(t("New note"), &TEXT, r.pad(29.0, 0.0, 12.0, 0.0), Align::Start, Color::BLACK);
        if self.focus == Focus::New { widgets::focus_dots(c, r.inset(2.0)); }
        for i in 0..2 {
            let r = self.tab_press[i].rect;
            c.text(&Text::single(&self.tabs[i], &TEXT), Point::new(r.x, r.y), if self.archive == (i == 1) { Color::hex(0x1F1F1F) } else { MUTED });
            if self.archive == (i == 1) { c.fill_round(Rect::new(r.x, r.bottom() - c.snap(2.0), r.w, c.snap(2.0)), 1.0, Color::hex(0xD9A400)); }
            if self.focus == if i == 0 { Focus::Notes } else { Focus::Archive } { widgets::focus_dots(c, r.inset(2.0)); }
        }
        let footer = Text::new(&self.footer, &META, Fit::Wrap((c.size().w - 32.0 - c.snap(2.0)).max(0.0)));
        c.text(&footer, Point::new(16.0 + c.snap(2.0), c.size().h - c.snap(10.0) - c.snap(footer.size.h)), Color::hex(0x9A9A9A));
        if self.items.is_empty() {
            let w = self.list.rect.w + 2.0;
            let empty = Text::new(&self.empty, &TEXT, Fit::Wrap(w)).align(w, Align::Center);
            c.text(&empty, Point::new(16.0, self.list.rect.y + 39.0), MUTED);
        }
        self.list.paint(c, |c, i, r, state| {
            let item = &self.items[i];
            let r = r.pad(0.0, c.snap(1.0), 0.0, c.snap(1.0));
            let edge = if state.focused { c.snap(1.0) } else { 0.0 };
            c.border(r, 6.0, edge, Color::hex(0xB88A00), if state.selected { Color::WHITE } else if state.hot { Color::hex(0xE9E9E9) } else { Color::CLEAR });
            let r = r.inset(edge);
            let swatch = Rect::new(r.x + c.snap(10.0), r.y + c.snap(11.0), c.snap(22.0), c.snap(22.0));
            c.border(swatch, 3.0, 1.0, Color(0x1A000000), item.swatch);
            c.fill_round(Rect::new(swatch.x + c.snap(1.0), swatch.y + c.snap(1.0), swatch.w - 2.0 * c.snap(1.0), c.snap(6.0)), Corners::top(3.0), item.strip_swatch);
            let (x, mut y) = (swatch.right() + 12.0, r.y + c.snap(9.0));
            let width = (r.w - 44.0 - 8.0 - 6.0 - if self.archive { 56.0 } else { 28.0 }).max(0.0);
            c.text(&Text::new(&item.title, &TEXT.weight(SEMIBOLD), Fit::Trim(width)), Point::new(c.snap(x), c.snap(y)), Color::hex(0x1F1F1F));
            y += c.snap(TEXT.height());
            if !item.preview.is_empty() {
                y += c.snap(2.0);
                c.text(&Text::new(&item.preview, &TEXT, Fit::Trim(width)), Point::new(c.snap(x), c.snap(y)), Color::hex(0x5E5E5E));
                y += c.snap(TEXT.height());
            }
            y += c.snap(3.0);
            c.clip(Rect::new(x, y, width, c.snap(META.height())), |c| {
                c.text(&Text::single(&item.meta, &META), Point::new(c.snap(x), c.snap(y)), Color::hex(0x9A9A9A));
            });
            for action in 0..if self.archive { 2 } else { 1 } {
                if let Some(r) = self.button_rect(i, action) {
                    let glyph = if !self.archive { '\u{E7B8}' } else if action == 0 { '\u{E7A7}' } else { '\u{E74D}' };
                    let mut button = widgets::Button::icon(glyph, 12.0, Color::hex(0x444444), "");
                    button.press = Press { rect: r, hot: self.row_button == Some((i, action)), held: self.row_held == Some((i, action)) };
                    button.paint(c);
                }
            }
        });
    }
}

impl View for Rc<RefCell<NotesList>> {
    fn event(&mut self, app: &mut App, e: &Event) -> bool { self.borrow_mut().event(app, e) }
    fn paint(&mut self, c: &Canvas) { self.borrow_mut().paint(c); }
    fn reopened(&mut self, _app: &mut App) { self.borrow_mut().focus(Focus::Search); }
    fn notes_changed(&mut self, _app: &mut App) {
        let weak = Rc::downgrade(self);
        let win = self.borrow().win;
        time::timer((win, "refresh-list"), 250.0, move |app: &mut App| {
            if let Some(list) = weak.upgrade() { list.borrow_mut().refresh(app); }
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use opennote_core::{DateTime, Note, NoteState};

    #[test]
    fn search_and_order_match_the_list_including_hidden_and_stable_ties() {
        let old = DateTime::parse_iso("2026-12-01T00:00:00Z").unwrap();
        let recent = DateTime::parse_iso("2026-12-02T00:00:00Z").unwrap();
        let notes = vec![
            Note { heading: "Ghi chú".into(), modified_utc: recent, ..Default::default() },
            Note { heading: "Ghi chú cũ".into(), modified_utc: old, is_important: true, state: NoteState::Hidden, ..Default::default() },
            Note { heading: "Ghi chú khác".into(), modified_utc: recent, ..Default::default() },
            Note { heading: "Ghi chú lưu trữ".into(), state: NoteState::Archived, ..Default::default() },
        ];
        assert_eq!(matching_notes(&notes, false, "ghi chu").iter().map(|n| n.id).collect::<Vec<_>>(), [notes[1].id, notes[0].id, notes[2].id]);
        assert_eq!(matching_notes(&notes, true, "ghi chu")[0].id, notes[3].id);
        assert!(matching_notes(&notes, false, "missing").is_empty());
    }

    #[test]
    fn delete_title_limits_utf16_and_does_not_panic_on_a_split_surrogate() {
        assert_eq!(delete_title(&"a".repeat(40)), "a".repeat(40));
        assert_eq!(delete_title(&"a".repeat(41)), format!("{}…", "a".repeat(40)));
        assert_eq!(delete_title(&format!("{}😀", "a".repeat(39))), format!("{}�…", "a".repeat(39)));
    }
}
