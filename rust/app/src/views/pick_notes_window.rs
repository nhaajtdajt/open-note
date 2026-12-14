//! Views/PickNotesWindow.xaml + .xaml.cs: which notes to keep on screen.
use crate::app::App;
use crate::views::{notes_list_window::NoteItem, View};
use opennote_core::{ui::t, Guid};
use opennote_ui::gfx::*;
use opennote_ui::widgets::{BarLook, List};
use opennote_ui::{Event, Key, Mods, PixelRect, Place, WinId, WindowSpec};

const WIDTH: f32 = 390.0;
const MAX_HEIGHT: f32 = 620.0;
const FONT: &str = "Segoe UI Variable Text, Segoe UI, Segoe UI Symbol";
const TEXT: TextStyle = TextStyle::new(FONT, 13.0).display();
const HEADING: TextStyle = TextStyle::new(FONT, 15.0).weight(SEMIBOLD).display();
const INK: Color = Color::hex(0x1F1F1F);

fn make_list(notes: &[Guid], preselected: &[Guid], row_height: f32) -> List {
    let mut list = List::new(BarLook::Thin(Color::BLACK));
    list.multiple = true;
    list.focused = true;
    list.set_rows(vec![row_height; notes.len()]);
    list.selected = notes.iter().enumerate().filter_map(|(i, id)| preselected.contains(id).then_some(i)).collect();
    list.current = list.selection().unwrap_or(0);
    list
}

fn list_event(list: &mut List, win: WinId, e: &Event) -> bool {
    match *e {
        Event::MouseDown { at, button: opennote_ui::Button::Right, clicks, mods } => {
            list.event(win, &Event::MouseDown { at, button: opennote_ui::Button::Left, clicks, mods })
        }
        Event::KeyDown { key, mods, repeat } => {
            let navigation = matches!(key, Key::UP | Key::DOWN | Key::PAGE_UP | Key::PAGE_DOWN | Key::HOME | Key::END);
            if (navigation && !mods.alt) || (key == Key::SPACE && (!mods.alt || mods.ctrl)) {
                list.event(win, &Event::KeyDown { key, mods: Mods::NONE, repeat });
                true
            } else { false }
        }
        _ => list.event(win, e),
    }
}

fn layout(rows: usize, row_height: f32, header_height: f32, warning_height: f32, scale: f32) -> (f32, Rect) {
    let px = |n| snap(n, scale);
    let wanted = px(header_height + warning_height + px(rows as f32 * row_height + 2.0) + px(1.0) * 2.0 + 26.0);
    let height = (wanted + px(12.0) * 2.0).min(px(MAX_HEIGHT));
    let dock = content(Size::new(WIDTH, height), scale);
    let rows = Rect::new(dock.x + px(1.0), dock.y + header_height + px(1.0), px(dock.w - 2.0), px((dock.h - header_height - warning_height - 2.0).max(0.0)));
    (height, rows)
}

fn content(size: Size, scale: f32) -> Rect {
    let px = |n| snap(n, scale);
    let (margin, border) = (px(12.0), px(1.0));
    // Border rounds its thickness; its raw Padding is rounded with the child's slot.
    let at = margin + px(border + 14.0);
    Rect::new(at, at, px(px(size.w) - margin * 2.0 - border * 2.0 - 28.0), px(size.h - margin * 2.0 - border * 2.0 - 26.0))
}

/// Shows the picker with these notes (in this order), some already chosen. Confirming calls `app.notes.keep_only`.
pub fn open(app: &mut App, notes: &[Guid], preselected: &[Guid]) -> WinId {
    let items: Vec<_> = notes.iter().filter_map(|id| app.notes.note(*id)).map(NoteItem::new).collect();
    let win = WindowSpec {
        title: t("Choose notes"), place: Place::Center(Size::new(WIDTH, MAX_HEIGHT)), topmost: true, ..Default::default()
    }.create();
    let mut view = Picker {
        win, list: make_list(&items.iter().map(|i| i.note.id).collect::<Vec<_>>(), preselected, 40.0), items,
        heading: None, hint: None, warning: None, header_height: 0.0, row_height: 40.0, warned: false, closing: false,
    };
    view.measure();
    view.resize(true);
    if !view.list.is_empty() { view.list.show(view.list.current); }
    app.add_view(win, Box::new(view));
    win.show();
    win.activate();
    win
}

/// The shortcut pressed again while it is open: the same as Enter.
pub fn confirm(app: &mut App, picker: WinId) {
    use opennote_ui::Application;
    app.event(picker, &Event::KeyDown { key: Key::ENTER, mods: Mods::NONE, repeat: false });
}

struct Picker {
    win: WinId,
    items: Vec<NoteItem>,
    list: List,
    heading: Option<Text>,
    hint: Option<Text>,
    warning: Option<Text>,
    header_height: f32,
    row_height: f32,
    warned: bool,
    closing: bool,
}

impl Picker {
    fn measure(&mut self) {
        let scale = self.win.scale();
        // Display text must be measured at this window's DPI, before its first frame.
        draw_pixels(Size::new(1.0, 1.0), scale, |_| {
            self.heading = Some(Text::single(t("Keep these notes on screen"), &HEADING));
            self.hint = Some(Text::new(
                t("Space or click selects a note. Enter keeps the selected ones and hides the rest. Esc cancels."),
                &TEXT, Fit::Wrap(content(Size::new(WIDTH, MAX_HEIGHT), scale).w - snap(2.0, scale)),
            ));
            self.warning = Some(Text::single(t("Select at least one note."), &TEXT));
        });
        self.header_height = self.heading.as_ref().map_or(0.0, |x| snap(x.size.h, scale)) + snap(3.0, scale)
            + self.hint.as_ref().map_or(0.0, |x| snap(x.size.h, scale)) + snap(10.0, scale);
        self.row_height = snap(22.0, scale) + snap(7.0, scale) * 2.0 + snap(1.0, scale) * 4.0;
        self.list.set_rows(vec![self.row_height; self.items.len()]);
    }

    fn warning_height(&self) -> f32 {
        if self.warned { snap(8.0, self.win.scale()) + self.warning.as_ref().map_or(0.0, |x| snap(x.size.h, self.win.scale())) } else { 0.0 }
    }

    fn resize(&mut self, center: bool) {
        let scale = self.win.scale();
        let (height, rows) = layout(self.items.len(), self.row_height, self.header_height, self.warning_height(), scale);
        self.list.rect = rows;
        self.list.arrange();
        let before = self.win.bounds();
        let height = (height * scale).round_ties_even() as i32;
        self.win.set_bounds(PixelRect { y: before.y + if center { (before.height - height) / 2 } else { 0 }, height, ..before });
        self.win.invalidate();
    }

    fn close(&mut self) {
        self.closing = true;
        self.win.destroy();
    }

    fn confirm(&mut self, app: &mut App) {
        let chosen: Vec<_> = self.list.selected.iter().filter_map(|i| self.items.get(*i)).map(|i| i.note.id).collect();
        if chosen.is_empty() {
            if !self.warned {
                self.warned = true;
                self.resize(false);
            }
            self.win.activate();
        } else {
            self.closing = true;
            app.notes.keep_only(&chosen);
            self.win.destroy();
        }
    }
}

impl View for Picker {
    fn event(&mut self, app: &mut App, e: &Event) -> bool {
        if self.closing { return true; }
        match e {
            Event::Deactivated | Event::CloseRequested => { self.close(); return true; }
            Event::KeyDown { key: Key::ESC, .. } => { self.close(); return true; }
            Event::KeyDown { key: Key::ENTER, .. } => { self.confirm(app); return true; }
            Event::KeyDown { key, mods: Mods::CTRL, .. } if *key == Key::of('A') => {
                self.list.selected = (0..self.items.len()).collect();
                self.win.invalidate();
                return true;
            }
            Event::ScaleChanged => { self.measure(); self.resize(false); return true; }
            _ => {}
        }
        list_event(&mut self.list, self.win, e)
    }

    fn paint(&mut self, c: &Canvas) {
        let px = |n| c.snap(n);
        let body = Rect::at(Point::default(), c.size()).inset(px(12.0));
        c.shadow(body.offset(0.0, 5.0), 14.0, 22.0, Color::BLACK.fade(0.28));
        c.border(body, 14.0, 1.0, Color(0x24000000), Color::hex(0xFCFCFA));
        let dock = content(c.size(), c.scale());
        let at = Point::new(dock.x + px(2.0), dock.y);
        if let Some(heading) = &self.heading { c.text(heading, at, INK); }
        if let Some(hint) = &self.hint {
            let y = at.y + self.heading.as_ref().map_or(0.0, |x| px(x.size.h)) + px(3.0);
            c.text(hint, Point::new(at.x, y), Color::hex(0x666666));
        }
        if self.warned {
            if let Some(warning) = &self.warning {
                let y = dock.bottom() - px(warning.size.h);
                c.text(warning, Point::new(at.x, y), Color::hex(0x9A3412));
            }
        }
        self.list.paint(c, |c, i, r, state| {
            let r = r.pad(0.0, px(1.0), 0.0, px(1.0));
            let back = if state.selected { Color::hex(0xFFE680) } else if state.hot { Color(0x14000000) } else { Color::CLEAR };
            let edge = if state.focused { Color::hex(0x8A6A00) } else { Color::CLEAR };
            c.border(r, 8.0, 1.0, edge, back);
            let inner = r.inset(px(1.0));
            let swatch = Rect::new(inner.x + px(8.0), inner.y + px(7.0), px(22.0), px(22.0));
            let item = &self.items[i];
            c.border(swatch, 5.0, 1.0, Color(0x1A000000), item.swatch);
            c.fill_round(Rect::new(swatch.x + px(1.0), swatch.y + px(1.0), swatch.w - px(1.0) * 2.0, px(6.0)), Corners::top(5.0), item.strip_swatch);
            let title = Text::new(&item.title, &TEXT, Fit::Trim(px(250.0)));
            c.text(&title, Point::new(swatch.right() + px(10.0), px(inner.y + (inner.h - title.size.h) / 2.0)), INK);
            if state.selected {
                let tick = Text::single("\u{E73E}", &TextStyle::new(ICONS, 13.0).display());
                c.text(&tick, Point::new(px(inner.right() - px(12.0) - tick.size.w), px(inner.y + (inner.h - tick.size.h) / 2.0)), Color::BLACK);
            }
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use opennote_ui::{Event, Key, Mods};
    use std::collections::BTreeSet;

    #[test]
    fn saved_selection_uses_note_ids_and_focuses_the_first_match() {
        let notes = [Guid([1; 16]), Guid([2; 16]), Guid([3; 16]), Guid([4; 16])];
        let mut list = make_list(&notes, &[notes[3], notes[1], Guid([9; 16])], 40.0);
        assert_eq!(list.selected, BTreeSet::from([1, 3]));
        assert_eq!((list.current, list.len()), (1, 4));
        list.event(WinId::NONE, &Event::KeyDown { key: Key::DOWN, mods: Mods::NONE, repeat: false });
        assert_eq!((list.current, list.selected.clone()), (2, BTreeSet::from([1, 3])));
        list.event(WinId::NONE, &Event::KeyDown { key: Key::SPACE, mods: Mods::NONE, repeat: false });
        assert_eq!(list.selected, BTreeSet::from([1, 2, 3]));
    }

    #[test]
    fn no_saved_selection_focuses_the_first_row_without_picking_it() {
        let list = make_list(&[Guid([1; 16])], &[], 40.0);
        assert_eq!((list.current, list.len(), list.selected.is_empty()), (0, 1, true));
        let mut empty = make_list(&[], &[Guid([1; 16])], 40.0);
        empty.event(WinId::NONE, &Event::KeyDown { key: Key::SPACE, mods: Mods::NONE, repeat: false });
        assert!(empty.selected.is_empty());
    }

    #[test]
    fn warning_grows_a_short_picker_and_takes_list_space_at_the_height_limit() {
        let (short, rows) = layout(2, 40.0, 68.0, 0.0, 1.0);
        let (warned, warned_rows) = layout(2, 40.0, 68.0, 26.0, 1.0);
        assert_eq!((short, rows), (202.0, Rect::new(28.0, 96.0, 334.0, 80.0)));
        assert_eq!((warned, warned_rows), (228.0, rows));
        let (full, full_rows) = layout(100, 40.0, 68.0, 0.0, 1.0);
        let (full_warned, full_warned_rows) = layout(100, 40.0, 68.0, 26.0, 1.0);
        assert_eq!((full, full_warned), (620.0, 620.0));
        assert_eq!((full_rows.h, full_warned_rows.h), (498.0, 472.0));
        assert_eq!(layout(usize::MAX, 40.0, 68.0, 26.0, 1.0).0, 620.0);
    }

    #[test]
    fn nested_padding_rounds_at_the_parent_like_the_reference_at_125_percent() {
        let (height, rows) = layout(4, 40.0, 68.0, 0.0, 1.25);
        for (actual, expected) in [(height, 281.6), (rows.x, 27.2), (rows.y, 95.2), (rows.w, 334.4), (rows.h, 160.0)] {
            assert!((actual - expected).abs() < 0.001, "{actual} should be {expected}");
        }
    }

    #[test]
    fn right_click_and_modified_keys_keep_wpf_multiple_selection_behavior() {
        let mut list = make_list(&[Guid([1; 16]), Guid([2; 16])], &[], 40.0);
        list.rect = Rect::new(0.0, 0.0, 300.0, 80.0);
        list.arrange();
        let click = Event::MouseDown { at: Point::new(10.0, 10.0), button: opennote_ui::Button::Right, clicks: 1, mods: Mods::NONE };
        list_event(&mut list, WinId::NONE, &click);
        assert_eq!(list.selected, BTreeSet::from([0]));
        list_event(&mut list, WinId::NONE, &Event::KeyDown { key: Key::DOWN, mods: Mods::CTRL_SHIFT, repeat: false });
        assert_eq!((list.current, list.selected.clone()), (1, BTreeSet::from([0])));
        list_event(&mut list, WinId::NONE, &Event::KeyDown { key: Key::SPACE, mods: Mods::SHIFT, repeat: false });
        assert_eq!(list.selected, BTreeSet::from([0, 1]));
        list_event(&mut list, WinId::NONE, &Event::KeyDown { key: Key::SPACE, mods: Mods::ALT, repeat: false });
        assert_eq!(list.selected, BTreeSet::from([0, 1]));
    }
}
