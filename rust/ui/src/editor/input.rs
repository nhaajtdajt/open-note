//! The editor's keys, mouse, input methods and drag and drop.

use super::*;
use crate::data::Effect;
use crate::event::{Button, Cursor, Event, Ime, Key, Mods};
use std::cmp::Ordering;
use windows::Win32::UI::WindowsAndMessaging::{GetSystemMetrics, SM_CXDRAG};

/// What the held mouse button does.
#[derive(Clone)]
pub(super) enum Drag {
    None,
    /// Selecting, by `clicks`: characters, words, lines.
    Select(u32),
    /// Pressed inside the selection: dragging it, or just a click.
    Text(Point),
    /// A control of the attachment on this line.
    Control(Embed, usize),
}

/// WPF's automatic word selection: dragging past the end of a word takes whole words, until the mouse goes back.
#[derive(Default)]
pub(super) struct AutoWord {
    pub anchor: Pos,
    last: Option<Pos>,
    came_back: Option<Pos>,
    fixed_anchor: bool,
}

const AUTOSCROLL: &str = "ui autoscroll";

impl Editor {
    pub fn event(&mut self, e: &Event) -> Reply {
        self.refresh();
        match e {
            Event::KeyDown { key, mods, .. } if self.focused => {
                if !matches!(*key, Key::CTRL | Key::SHIFT) {
                    self.cancel_composition();
                }
                return self.key(*key, *mods);
            }
            Event::Char(c) if self.focused => {
                self.cancel_composition();
                if *c == '\u{8}' {
                    self.backspace(false);
                } else {
                    self.type_text(c.encode_utf8(&mut [0; 4]));
                }
            }
            Event::Ime(ime) if self.focused => self.ime(ime),
            Event::MouseMove { at, mods } => return self.mouse_move(*at, *mods),
            Event::MouseDown { at, button: Button::Left, clicks, mods } => return self.mouse_down(*at, *clicks, *mods),
            Event::MouseUp { at, button: Button::Left, .. } => return self.mouse_up(*at),
            Event::Wheel { at, notches, horizontal: false, mods } if !mods.ctrl && self.rect.contains(*at) => {
                // WPF: three lines of 16 for every notch
                self.set_scroll(self.scroll.offset(0.0, -48.0 * notches));
            }
            Event::Wheel { at, notches, horizontal: true, .. } if !self.layout.look.wrap && self.rect.contains(*at) => {
                self.set_scroll(self.scroll.offset(48.0 * notches, 0.0));
            }
            Event::DragOver { data, at, mods } => return self.drag_over(data, *at, *mods),
            Event::Drop { data, at, mods } => {
                self.cancel_composition();
                return self.drop(data, *at, *mods);
            }
            _ => {
                self.notice(e);
                return Reply::Ignored;
            }
        }
        Reply::Handled
    }

    /// Events others want to know about too.
    fn notice(&mut self, e: &Event) {
        match e {
            Event::CaptureLost => {
                self.bars_event(e);
                self.drag = Drag::None;
            }
            Event::MouseLeave => {
                self.bars_event(e);
                self.hover(None, Point::default());
            }
            Event::Activated | Event::Deactivated if self.focused => {
                if matches!(e, Event::Deactivated) {
                    self.cancel_composition();
                }
                self.caret_since = time::now();
                self.win.invalidate();
            }
            Event::DragLeave if self.drop_at.take().is_some() => self.win.invalidate(),
            _ => {}
        }
    }

    /// True when a scroll bar took it.
    fn bars_event(&mut self, e: &Event) -> bool {
        let took = self.bar.event(self.win, e) | self.across.event(self.win, e);
        if took && (self.bar.value, self.across.value) != (self.scroll.y, self.scroll.x) {
            self.set_scroll(Point::new(self.across.value, self.bar.value));
        }
        took
    }

    // ---------- Keyboard ----------

    fn key(&mut self, key: Key, mods: Mods) -> Reply {
        let (ctrl, shift, rich) = (mods.ctrl, mods.shift, self.kind == Kind::Rich);
        if mods.alt || mods.win || matches!(key, Key::CTRL | Key::SHIFT) {
            return Reply::Ignored;
        }
        if self.read_only && self.doc.sel.is_empty() && !shift && self.scroll_key(key, ctrl) {
            return Reply::Handled;
        }
        let sel = self.doc.sel;
        match key {
            Key::LEFT if !ctrl && !shift && !sel.is_empty() => self.go(sel.start(), false, false),
            Key::RIGHT if !ctrl && !shift && !sel.is_empty() => self.go(sel.end(), false, false),
            Key::LEFT => {
                let from = if shift { sel.caret } else { sel.start() };
                self.go(if ctrl { self.doc.previous_word(from) } else { self.doc.previous(from) }, false, shift);
            }
            Key::RIGHT => {
                let from = if shift { sel.caret } else { sel.end() };
                self.go(if ctrl { self.doc.next_word(from) } else { self.doc.next(from) }, false, shift);
            }
            Key::UP | Key::DOWN | Key::PAGE_UP | Key::PAGE_DOWN if self.kind == Kind::Line => return Reply::Ignored,
            Key::UP if ctrl => self.go(Pos::new(sel.caret.line.saturating_sub((sel.caret.at == 0) as usize), 0), false, shift),
            Key::DOWN if ctrl => {
                let next = Pos::new(sel.caret.line + 1, 0);
                self.go(if next.line < self.doc.lines().len() { next } else { self.doc.end() }, false, shift);
            }
            Key::UP | Key::DOWN => self.beside(key == Key::DOWN, shift),
            Key::PAGE_UP | Key::PAGE_DOWN => self.page(key == Key::PAGE_DOWN, shift),
            Key::HOME if ctrl => self.go(Pos::default(), false, shift),
            Key::END if ctrl => self.go(self.doc.end(), false, shift),
            Key::HOME | Key::END => {
                let (row, goes_on) = self.layout.row_range(&mut self.doc, sel.caret, self.behind);
                let end = key == Key::END;
                self.go(Pos::new(sel.caret.line, if end { row.end } else { row.start }), end && goes_on, shift);
            }
            Key::BACK => self.backspace(ctrl),
            Key::DELETE if shift => self.cut(),
            Key::DELETE => self.delete(ctrl),
            Key::ENTER if self.kind == Kind::Line || ctrl => return Reply::Ignored,
            Key::ENTER => self.enter(shift),
            Key::TAB if rich && !ctrl => self.tab(shift),
            Key::INSERT if ctrl => drop(self.copy()),
            Key::INSERT if shift => return self.paste_key(),
            Key::INSERT => self.overtype = !self.overtype,
            Key::SPACE if ctrl && rich => self.clear_style(),
            _ if !ctrl => return Reply::Ignored,
            _ if shift && key == Key::of('Z') => self.redo(),
            _ if shift => return Reply::Ignored,
            _ => match char::from_u32(key.0 as u32) {
                Some('A') => self.select_all(),
                Some('C') => drop(self.copy()),
                Some('X') => self.cut(),
                Some('V') => return self.paste_key(),
                Some('Z') => self.undo(),
                Some('Y') => self.redo(),
                Some('B') if rich => self.toggle_bold(),
                Some('I') if rich => self.toggle_italic(),
                _ => return Reply::Ignored,
            },
        }
        Reply::Handled
    }

    fn paste_key(&mut self) -> Reply {
        if self.ask_paste && !self.read_only {
            return Reply::Paste;
        }
        if let Some(data) = Data::clipboard() {
            self.paste(&data);
        }
        Reply::Handled
    }

    /// Text that can't be changed has no caret: the keys scroll it.
    fn scroll_key(&mut self, key: Key, ctrl: bool) -> bool {
        let y = match key {
            Key::UP => self.scroll.y - 16.0,
            Key::DOWN => self.scroll.y + 16.0,
            Key::PAGE_UP => self.scroll.y - self.view.h,
            Key::PAGE_DOWN => self.scroll.y + self.view.h,
            Key::HOME if ctrl => 0.0,
            Key::END if ctrl => f32::MAX,
            Key::LEFT | Key::RIGHT | Key::HOME | Key::END => self.scroll.y,
            _ => return false,
        };
        self.set_scroll(Point::new(self.scroll.x, y));
        true
    }

    /// Up and Down keep to the column they started in.
    fn beside(&mut self, down: bool, extend: bool) {
        let p = self.doc.sel.caret;
        let x = match self.goal_x {
            Some(x) => x,
            None => self.caret().x,
        };
        if let Some((to, behind)) = self.layout.row_beside(&mut self.doc, p, self.behind, x, down) {
            self.go(to, behind, extend);
            self.goal_x = Some(x);
        }
    }

    fn page(&mut self, down: bool, extend: bool) {
        let c = self.caret();
        let x = self.goal_x.unwrap_or(c.x);
        let by = if down { self.view.h } else { -self.view.h };
        let y = (c.y + c.h / 2.0 + by).clamp(0.0, (self.layout.height() - 1.0).max(0.0));
        let (to, behind) = self.layout.hit(&mut self.doc, Point::new(x, y));
        self.set_scroll(self.scroll.offset(0.0, by));
        self.go(to, behind, extend);
        self.goal_x = Some(x);
    }

    // ---------- Input methods ----------

    fn ime(&mut self, e: &Ime) {
        self.cancel_composition();
        if self.read_only {
            return;
        }
        match e {
            Ime::Compose { text, caret } if !text.is_empty() => {
                let style = self.typing_style();
                let units = self.fitting(text);
                if units.is_empty() {
                    return;
                }
                let sel = self.doc.sel;
                let mut start = sel.start();
                let preview = self.doc.preview(|d| {
                    let at = d.clear(sel.start(), sel.end());
                    let end = d.insert(at, &units, style);
                    start = Pos::new(end.line, end.at - units.len());
                    d.sel = Selection::at(Pos::new(start.line, start.at + (*caret).min(units.len())));
                });
                self.composing = Some((start, units.len(), preview));
                self.edited();
            }
            Ime::Commit(text) => {
                self.doc.end_typing();
                self.type_text(text);
                self.doc.end_typing();
            }
            _ => {}
        }
    }

    pub fn cancel_composition(&mut self) {
        if let Some((_, _, preview)) = self.composing.take() {
            self.doc.cancel_preview(preview);
            self.edited();
        }
    }

    // ---------- Mouse ----------

    fn mouse_down(&mut self, at: Point, clicks: u32, mods: Mods) -> Reply {
        if self.bars_event(&Event::MouseDown { at, button: Button::Left, clicks, mods }) {
            return Reply::Handled;
        }
        if !self.rect.contains(at) {
            return Reply::Ignored;
        }
        self.set_focus(true);
        self.cancel_composition();
        if let Some((line, r)) = self.embed_at(at) {
            return self.press_embed(line, r, at, clicks);
        }
        if let Some(line) = self.box_at(at) {
            let edit = checklist::toggle(&self.doc.line(line).plain(), 0);
            self.edit_line(line, &edit, false);
            self.doc.end_typing();
            return Reply::Handled;
        }
        self.win.capture_mouse();
        if clicks == 1 && !mods.shift && self.over_selection(at) {
            self.drag = Drag::Text(at);
            return Reply::Handled;
        }
        let (p, behind) = self.hit(at);
        self.drag = Drag::Select(clicks);
        self.auto = AutoWord { anchor: p, ..Default::default() };
        match clicks {
            1 if mods.shift => {
                self.auto.anchor = self.doc.sel.anchor;
                self.go(p, behind, true);
            }
            1 => self.go(p, behind, false),
            2 => {
                let (a, b) = self.doc.word_at(p);
                self.doc.sel = Selection { anchor: a, caret: b };
                self.moved(false);
            }
            _ => {
                self.doc.sel = Selection { anchor: Pos::new(p.line, 0), caret: Pos::new(p.line, self.doc.line(p.line).len()) };
                self.settle();
            }
        }
        Reply::Handled
    }

    /// Play buttons and timelines take their clicks first; a click selects an attachment, two open it.
    fn press_embed(&mut self, line: usize, r: Rect, at: Point, clicks: u32) -> Reply {
        let Some(embed) = self.doc.line(line).embed().cloned() else { return Reply::Ignored };
        self.win.invalidate();
        if embed.borrow_mut().press(at.offset(-r.x, -r.y), r.size()) {
            self.drag = Drag::Control(embed, line);
            self.win.capture_mouse();
            return Reply::Handled;
        }
        if clicks >= 2 && embed.borrow().opens() {
            embed.borrow_mut().stop();
            return Reply::Open(embed);
        }
        self.doc.sel = Selection { anchor: Pos::new(line, 0), caret: Pos::new(line, 1) };
        self.settle();
        Reply::Handled
    }

    /// The line whose checkbox is under a point, when it can be ticked.
    fn box_at(&mut self, at: Point) -> Option<usize> {
        let p = self.inside(at);
        if self.read_only || self.kind != Kind::Rich || !self.view.contains(at) || p.y >= self.layout.height() {
            return None;
        }
        let line = self.layout.lines_between(p.y, p.y).start;
        let first = *self.doc.line(line).units().first()? as u32;
        if first != checklist::OPEN as u32 && first != checklist::DONE as u32 || !checklist::is_box_at(&self.doc.line(line).plain(), 0) {
            return None;
        }
        // Over the box, or nearer to it than to the text after the space.
        let tick = *self.layout.boxes(&mut self.doc, line, 0..1, false).first()?;
        let space = self.layout.boxes(&mut self.doc, line, 1..2, false).first().map_or(0.0, |r| r.w / 2.0);
        Rect { w: tick.w + space, ..tick }.contains(p).then_some(line)
    }

    fn over_selection(&mut self, at: Point) -> bool {
        let p = self.inside(at);
        let line = self.layout.lines_between(p.y, p.y).start;
        !self.doc.sel.is_empty() && self.selected_boxes(line).iter().any(|r| r.contains(p))
    }

    /// What the selection covers of a line, in the text's coordinates.
    pub(super) fn selected_boxes(&mut self, line: usize) -> Vec<Rect> {
        let (a, b) = (self.doc.sel.start(), self.doc.sel.end());
        if line < a.line || line > b.line {
            return vec![];
        }
        let from = if line == a.line { a.at } else { 0 };
        let to = if line == b.line { b.at } else { self.doc.line(line).len() };
        self.layout.boxes(&mut self.doc, line, from..to, line < b.line)
    }

    fn mouse_move(&mut self, at: Point, mods: Mods) -> Reply {
        match self.drag.clone() {
            Drag::None => {}
            Drag::Control(embed, line) => {
                if let Some(r) = self.layout.embed_box(&self.doc, line).map(|r| self.on_window(r)) {
                    embed.borrow_mut().drag(at.offset(-r.x, -r.y), r.size());
                    self.win.invalidate();
                }
                return Reply::Handled;
            }
            Drag::Select(clicks) => {
                self.win.set_cursor(Cursor::Text);
                self.drag_selection(at, mods, clicks);
                return Reply::Handled;
            }
            Drag::Text(from) => {
                if from.distance(at) * self.win.scale() < unsafe { GetSystemMetrics(SM_CXDRAG) } as f32 {
                    return Reply::Handled;
                }
                self.drag = Drag::None;
                self.win.release_mouse();
                self.dragged = Some(self.doc.add_mark(self.doc.sel.start(), self.doc.sel.end()));
                return Reply::DragOut(self.copied());
            }
        }
        let over_bar = self.bars_event(&Event::MouseMove { at, mods });
        if over_bar || !self.rect.contains(at) {
            self.hover(None, at);
            return if over_bar { Reply::Handled } else { Reply::Ignored };
        }
        let embed = self.embed_at(at);
        let (line, r) = embed.unzip();
        let corner = r.unwrap_or_default();
        self.hover(line, at.offset(-corner.x, -corner.y));
        if let Some((line, r)) = embed {
            self.win.set_cursor(Cursor::Hand);
            if let Some(tip) = self.doc.line(line).embed().and_then(|e| e.borrow().tip()) {
                self.win.tip(r, tip);
            }
        } else if self.box_at(at).is_some() {
            self.win.set_cursor(Cursor::Hand);
        } else if !self.over_selection(at) {
            self.win.set_cursor(Cursor::Text);
        }
        Reply::Handled
    }

    /// Tells the attachment under the mouse, and the one the mouse left.
    fn hover(&mut self, line: Option<usize>, at: Point) {
        let mut changed = false;
        let before = std::mem::replace(&mut self.hovered, line).filter(|b| Some(*b) != line);
        for (line, at) in [(before, None), (line, Some(at))] {
            let Some(line) = line.filter(|l| *l < self.doc.lines().len()) else { continue };
            let size = self.layout.embed_box(&self.doc, line).unwrap_or_default().size();
            if let Some(e) = self.doc.line(line).embed() {
                changed |= e.borrow_mut().hover(at, size);
            }
        }
        if changed {
            self.win.invalidate();
        }
    }

    fn drag_selection(&mut self, at: Point, mods: Mods, clicks: u32) {
        // Outside the box the text scrolls towards the mouse, for as long as it stays there.
        let step = |v: f32, from: f32, to: f32| {
            let beyond = if v < from { v - from } else { (v - to).max(0.0) };
            if beyond == 0.0 { 0.0 } else { beyond.signum() * (beyond.abs() / 2.0).clamp(2.0, 40.0) }
        };
        let before = self.scroll;
        let by = (step(at.x, self.view.x, self.view.right()), step(at.y, self.view.y, self.view.bottom()));
        if by != (0.0, 0.0) {
            self.set_scroll(self.scroll.offset(by.0, by.1));
        }
        if self.scroll != before {
            let win = self.win;
            let again = Event::MouseMove { at, mods };
            time::timer_raw((win, AUTOSCROLL), 30.0, Box::new(move |_| {
                crate::run::ui().dispatch(win, again);
            }));
        }
        let (p, behind) = self.hit(at);
        self.extend_to(p, clicks, mods);
        self.behind = behind && self.doc.sel.caret == p;
        self.goal_x = None;
        self.win.invalidate();
    }

    /// WPF's rules for selecting with the mouse: whole words once it crosses into another word,
    /// characters again as soon as it comes back.
    pub(super) fn extend_to(&mut self, p: Pos, clicks: u32, mods: Mods) {
        if clicks >= 3 || self.auto.last == Some(p) {
            return;
        }
        let (d, anchor) = (&self.doc, self.auto.anchor);
        let holds = |(a, b): (Pos, Pos), p: Pos| a <= p && p <= b;
        let (from, to) = if clicks == 2 {
            (d.word_at(anchor), d.word_at(p))
        } else if self.kind != Kind::Rich || mods == Mods::CTRL_SHIFT {
            ((anchor, anchor), (p, p))
        } else {
            let word = d.word_at(anchor);
            let returning = self.auto.last.is_some_and(|last| {
                let (a, b) = (anchor.cmp(&p), p.cmp(&last));
                a == b && a != Ordering::Equal
            });
            if returning {
                self.auto.came_back = Some(p);
                self.auto.fixed_anchor |= holds(word, p);
            } else if self.auto.came_back.is_some_and(|b| !holds(d.word_at(b), p)) {
                self.auto.came_back = None;
            }
            if holds(word, p) {
                ((anchor, anchor), (p, p))
            } else {
                let whole = !d.at_word_boundary(anchor) && !self.auto.fixed_anchor;
                let exact = d.at_word_boundary(p) || self.auto.came_back.is_some();
                (if whole { word } else { (anchor, anchor) }, if exact { (p, p) } else { d.word_at(p) })
            }
        };
        self.doc.sel = if from.0 <= to.0 { Selection { anchor: from.0, caret: to.1 } } else { Selection { anchor: from.1, caret: to.0 } };
        self.auto.last = Some(p);
    }

    /// For tests: a press at a place, without a point.
    #[cfg(test)]
    pub(super) fn press_at(&mut self, p: Pos) {
        self.doc.sel = Selection::at(p);
        self.auto = AutoWord { anchor: p, ..Default::default() };
    }

    fn mouse_up(&mut self, at: Point) -> Reply {
        if self.bars_event(&Event::MouseUp { at, button: Button::Left, mods: Mods::NONE }) {
            return Reply::Handled;
        }
        match std::mem::replace(&mut self.drag, Drag::None) {
            Drag::None => return Reply::Ignored,
            Drag::Text(_) => {
                // Only a click, after all: it puts the caret there.
                let (p, behind) = self.hit(at);
                self.go(p, behind, false);
            }
            Drag::Select(_) => time::cancel((self.win, AUTOSCROLL)),
            Drag::Control(..) => {}
        }
        self.win.release_mouse();
        Reply::Handled
    }

    // ---------- Dragging text ----------

    fn drag_over(&mut self, data: &Data, at: Point, mods: Mods) -> Reply {
        let fits = !self.read_only && self.rect.contains(at) && data.has_text();
        let p = fits.then(|| self.position_at(at));
        if std::mem::replace(&mut self.drop_at, p) != p {
            self.win.invalidate();
        }
        if !fits {
            return Reply::Ignored;
        }
        data.accept(if mods.ctrl { Effect::Copy } else { Effect::Move });
        if data.effect() == Effect::None {
            data.accept(Effect::Copy);
        }
        Reply::Handled
    }

    pub(super) fn drop(&mut self, data: &Data, at: Point, mods: Mods) -> Reply {
        self.drag_over(data, at, mods);
        let Some(p) = self.drop_at.take() else { return Reply::Ignored };
        let own = self.dragged.take().and_then(|id| {
            let range = self.doc.mark(id);
            self.doc.drop_mark(id);
            range
        });
        if own.is_some() {
            data.accept(Effect::Copy); // moved right here: the source has nothing left to do
        }
        let spans = self.offered_spans(data).unwrap_or_default();
        if !own.is_some_and(|(a, b)| a <= p && p <= b) {
            self.doc.edit(false, |d| {
                let target = d.add_mark(p, p);
                if let Some((a, b)) = own.filter(|_| !mods.ctrl) {
                    d.delete(a, b);
                }
                let at = d.mark(target).map_or(p, |m| m.0);
                d.drop_mark(target);
                d.sel = Selection { anchor: at, caret: d.insert_spans(at, &spans) };
            });
        }
        self.set_focus(true);
        self.edited();
        Reply::Handled
    }

    /// The drag asked for with [`Reply::DragOut`] is over.
    pub fn drag_finished(&mut self, effect: Effect) {
        let Some(id) = self.dragged.take() else { return };
        let range = self.doc.mark(id);
        self.doc.drop_mark(id);
        if let (Effect::Move, Some((a, b)), false) = (effect, range, self.read_only) {
            self.doc.edit(false, |d| d.sel = Selection::at(d.delete(a, b)));
            self.edited();
        }
    }
}
