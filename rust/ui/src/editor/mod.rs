//! The text editor: a note's rich text with pictures and players in it, and, with one line or plain
//! text, every other text box of the app. It behaves like WPF's RichTextBox and TextBox.
//!
//! The view that owns an [`Editor`] gives it its place ([`Editor::set_rect`]), its window's events
//! ([`Editor::event`]) and paints it ([`Editor::paint`]).

mod doc;
mod input;
mod layout;
mod paint;
pub mod rtf;
#[cfg(test)]
mod tests;
pub mod words;

pub use doc::{Attachment, Document, Embed, Line, Pos, Selection, Style};
pub use layout::Look;

use crate::data::{Data, DataOut};
use crate::gfx::{self, Point, Rect};
use crate::run::WinId;
use crate::time;
use crate::widgets::{BarLook, ScrollBar};
use input::{AutoWord, Drag};
use layout::Layout;
use opennote_core::checklist::{self, TextEdit};
use opennote_core::{image_store, inline_markup, quick_insert, StyledSpan};
use std::ops::Range;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Kind {
    /// A note: styles, lists, attachments.
    Rich,
    /// Plain text of several lines.
    Plain,
    /// One line of plain text: Enter, Tab, Up and Down are left to the view.
    Line,
}

/// What became of an event.
#[derive(Clone)]
pub enum Reply {
    /// Not the editor's: an unhandled key still becomes a character.
    Ignored,
    Handled,
    /// An attachment was double-clicked: open its file.
    Open(Embed),
    /// Ctrl+V with [`Editor::ask_paste`] on: look at the clipboard for pictures, else call [`Editor::paste`].
    Paste,
    /// Selected text is being dragged. Call `data.drag()` in [`crate::outside`], then [`Editor::drag_finished`].
    DragOut(DataOut),
}

impl Reply {
    pub fn handled(&self) -> bool {
        !matches!(self, Reply::Ignored)
    }
}

pub struct Editor {
    pub kind: Kind,
    /// Text can be selected and copied but not changed, and no caret shows.
    pub read_only: bool,
    /// Most characters it takes (0: any number).
    pub max_len: usize,
    /// Answer Ctrl+V with [`Reply::Paste`] instead of pasting.
    pub ask_paste: bool,
    win: WinId,
    rect: Rect,
    doc: Document,
    layout: Layout,
    /// The versions, viewport and picture selection used for the last layout.
    laid: (u64, u32, Rect, Option<(Pos, Pos)>),
    /// Where the text shows: the rectangle without padding and scroll bars.
    view: Rect,
    shown: std::ops::Range<usize>,
    scroll: Point,
    bar: ScrollBar,
    across: ScrollBar,
    focused: bool,
    /// The caret is at the end of a row that goes on, not at the start of the next.
    behind: bool,
    /// The column Up and Down keep to.
    goal_x: Option<f32>,
    /// Style chosen for what is typed next (Ctrl+B without a selection).
    pending: Option<Style>,
    overtype: bool,
    drag: Drag,
    auto: AutoWord,
    hovered: Option<usize>,
    /// What an input method is composing: where, and how long.
    composing: Option<(Pos, usize, doc::Preview)>,
    drop_at: Option<Pos>,
    /// Mark of the text being dragged.
    dragged: Option<u32>,
    caret_since: f64,
    seen_version: u64,
    spelling: bool,
}

impl Editor {
    pub fn new(win: WinId, kind: Kind, look: Look) -> Editor {
        let bars = if kind == Kind::Rich { BarLook::Thin(look.ink) } else { BarLook::Classic };
        Editor {
            kind,
            read_only: false,
            max_len: 0,
            ask_paste: false,
            win,
            rect: Rect::default(),
            doc: Document::default(),
            layout: Layout::new(look),
            laid: (u64::MAX, 0, Rect::default(), None),
            view: Rect::default(),
            shown: 0..0,
            scroll: Point::default(),
            bar: ScrollBar::new(bars, false),
            across: ScrollBar::new(bars, true),
            focused: false,
            behind: false,
            goal_x: None,
            pending: None,
            overtype: false,
            drag: Drag::None,
            auto: AutoWord::default(),
            hovered: None,
            composing: None,
            drop_at: None,
            dragged: None,
            caret_since: 0.0,
            seen_version: 0,
            spelling: false,
        }
    }

    // ---------- Content ----------

    /// Shows stored text: markup, and a line of its own for each attachment, which `attach` makes from
    /// its path (None: the line shows as text). The undo history starts empty, the caret at the top.
    pub fn load(&mut self, text: &str, attach: impl FnMut(&str) -> Option<Embed>) {
        self.loaded(Self::markup_lines(text, attach));
    }

    /// Reloads existing markup after an append, keeping pending insertions in the old text.
    pub fn reload_markup(&mut self, text: &str, attach: impl FnMut(&str) -> Option<Embed>) {
        self.cancel_composition();
        self.doc.reload(Self::markup_lines(text, attach));
        self.reset_after_load();
    }

    fn markup_lines(text: &str, mut attach: impl FnMut(&str) -> Option<Embed>) -> Vec<Line> {
        let lines = text.split('\n').map(|line| match image_store::image_line(line).and_then(&mut attach) {
            Some(embed) => Line::attachment(embed),
            None => Line::new(&inline_markup::parse(line.trim_end_matches('\r'))),
        });
        lines.collect()
    }

    /// The text as it is stored, lines separated by CRLF.
    pub fn markup(&self) -> String {
        self.doc.lines().iter().map(Line::markup).collect::<Vec<_>>().join("\r\n")
    }

    /// Replaces everything with plain text.
    pub fn set_text(&mut self, text: &str) {
        let plain = |l: &str| Line::new(&[StyledSpan { text: l.trim_end_matches('\r').into(), ..Default::default() }]);
        self.loaded(text.split('\n').map(plain).collect());
    }

    fn loaded(&mut self, lines: Vec<Line>) {
        self.doc.load(lines);
        self.reset_after_load();
    }

    fn reset_after_load(&mut self) {
        self.seen_version = self.doc.version;
        self.scroll = Point::default();
        (self.behind, self.goal_x, self.pending, self.composing, self.hovered) = (false, None, None, None, None);
        (self.drag, self.dragged) = (Drag::None, None);
        self.win.invalidate();
    }

    /// The plain text, lines separated by CRLF.
    pub fn text(&self) -> String {
        self.doc.text_in(Pos::default(), self.doc.end())
    }

    pub fn is_empty(&self) -> bool {
        self.doc.lines().len() == 1 && self.doc.line(0).is_empty()
    }

    /// True once after each change of the content (typing, undo, an attachment removed… not loading).
    pub fn take_changed(&mut self) -> bool {
        self.composing.is_none() && std::mem::replace(&mut self.seen_version, self.doc.version) != self.doc.version
    }

    pub fn document(&self) -> &Document {
        &self.doc
    }

    /// Every attachment, in order.
    pub fn attachments(&self) -> impl Iterator<Item = &Embed> {
        self.doc.lines().iter().filter_map(Line::embed)
    }

    /// An attachment wants another size (its picture was read).
    pub fn attachment_resized(&mut self) {
        self.layout.epoch += 1;
        self.win.invalidate();
    }

    // ---------- Look and place ----------

    pub fn look(&self) -> &Look {
        &self.layout.look
    }

    pub fn set_look(&mut self, look: Look) {
        if self.layout.look == look {
            return;
        }
        self.layout.look = look;
        self.layout.epoch += 1;
        if let BarLook::Thin(_) = self.bar.look {
            self.set_bars(BarLook::Thin(look.ink));
        }
        self.win.invalidate();
    }

    /// The scroll bars' look (a note's are thin, other boxes have Windows' own).
    pub fn set_bars(&mut self, look: BarLook) {
        (self.bar.look, self.across.look) = (look, look);
        self.layout.epoch += 1;
    }

    /// Its place in the window, padding included.
    pub fn set_rect(&mut self, r: Rect) {
        self.rect = r;
    }

    pub fn rect(&self) -> Rect {
        self.rect
    }

    /// How tall all of the text is, padding included (a box that grows with its text).
    pub fn content_height(&mut self) -> f32 {
        self.refresh();
        let [_, top, _, bottom] = self.layout.look.padding;
        self.layout.height() + top + bottom
    }

    /// Lays out what changed.
    fn refresh(&mut self) {
        let scale = self.win.scale();
        if self.layout.scale != scale {
            self.layout.scale = scale;
            self.layout.epoch += 1;
        }
        let sel = self.doc.sel;
        let selection = (!sel.is_empty() && self.doc.embeds_in(sel.start(), sel.end()).any(|e| e.borrow().is_picture()))
            .then(|| (sel.start(), sel.end()));
        let now = (self.doc.version, self.layout.epoch, self.rect, selection);
        if std::mem::replace(&mut self.laid, now) == now {
            return;
        }
        let [left, top, right, bottom] = self.layout.look.padding;
        let px = |v| gfx::snap(v, scale);
        let r = self.rect;
        let inner = Rect::new(r.x + px(left), r.y + px(top), r.w - px(left + right), r.h - px(top + bottom));
        self.layout.embed_width = (r.w - left - right - 2.0 * self.layout.look.inset).max(40.0);
        let wide = px(self.bar.look.width());
        // A bar takes room from the text, which may then need it: try as it was, then the other way.
        let mut bar = self.bar.view > 0.0;
        for _ in 0..3 {
            self.layout.width = inner.w - if bar { wide } else { 0.0 };
            self.layout.measure(&mut self.doc);
            let needed = self.kind != Kind::Line && self.layout.height() > inner.h + 0.01;
            if needed == bar {
                break;
            }
            bar = needed;
        }
        self.view = Rect { w: self.layout.width, ..inner };
        let widest = self.widest();
        let across = self.kind == Kind::Plain && widest > self.view.w;
        if across {
            self.view.h -= wide;
        }
        self.bar.rect = Rect::new(r.right() - wide, r.y, wide, r.h - if across { wide } else { 0.0 });
        (self.bar.extent, self.bar.view) = if bar { (self.layout.height(), self.view.h) } else { (0.0, 0.0) };
        self.across.rect = Rect::new(r.x, r.bottom() - wide, r.w - if bar { wide } else { 0.0 }, wide);
        (self.across.extent, self.across.view) = if across { (widest, self.view.w) } else { (0.0, 0.0) };
        self.set_scroll(self.scroll);
    }

    /// Width of the longest line when lines aren't wrapped.
    fn widest(&self) -> f32 {
        if self.layout.look.wrap { 0.0 } else { self.layout.widest(&self.doc) }
    }

    fn set_scroll(&mut self, to: Point) {
        self.scroll = Point::new(to.x.min(self.widest() - self.view.w).max(0.0), to.y.min(self.layout.height() - self.view.h).max(0.0));
        (self.bar.value, self.across.value) = (self.scroll.y, self.scroll.x);
        self.win.invalidate();
    }

    pub fn scroll_to_end(&mut self) {
        self.refresh();
        self.set_scroll(Point::new(0.0, f32::MAX));
    }

    /// Scrolls as little as it takes to show the caret.
    pub fn show_caret(&mut self) {
        self.refresh();
        if self.view.h <= 0.0 {
            return;
        }
        let c = self.caret();
        let spare = (self.layout.look.text.height() - c.h).max(0.0);
        let top = c.y - self.layout.baseline(spare); // where its row begins
        let y = self.scroll.y.max(top + c.h + spare - self.view.h).min(top);
        let edge = self.layout.look.inset;
        let x = self.scroll.x.max(c.x + edge - self.view.w).min(c.x - edge);
        self.set_scroll(Point::new(x, y));
    }

    /// From the window's coordinates to the text's.
    fn inside(&self, p: Point) -> Point {
        p.offset(self.scroll.x - self.view.x, self.scroll.y - self.view.y)
    }

    /// From the text's coordinates to the window's.
    fn on_window(&self, r: Rect) -> Rect {
        r.offset(self.view.x - self.scroll.x, self.view.y - self.scroll.y)
    }

    /// The caret, in the text's coordinates.
    fn caret(&mut self) -> Rect {
        let at = self.doc.sel.caret;
        self.layout.caret(&mut self.doc, at, self.behind)
    }

    /// The place nearest to a point of the window, and whether it is the end of a row that goes on.
    fn hit(&mut self, p: Point) -> (Pos, bool) {
        let p = self.inside(p);
        self.layout.hit(&mut self.doc, p)
    }

    /// The place in the text nearest to a point of the window.
    pub fn position_at(&mut self, p: Point) -> Pos {
        self.refresh();
        self.hit(p).0
    }

    /// Where the caret is in the window.
    pub fn caret_rect(&mut self) -> Rect {
        self.refresh();
        let c = self.caret();
        self.on_window(c)
    }

    /// Where the caret would be at `p` (a popup goes below the end of a selection).
    pub fn rect_of(&mut self, p: Pos) -> Rect {
        self.refresh();
        let c = self.layout.caret(&mut self.doc, p, true);
        self.on_window(c)
    }

    /// The attachment at a point of the window, with its box.
    pub fn attachment_at(&mut self, p: Point) -> Option<(Embed, Rect)> {
        let (line, r) = self.embed_at(p)?;
        Some((self.doc.line(line).embed()?.clone(), r))
    }

    fn embed_at(&mut self, p: Point) -> Option<(usize, Rect)> {
        self.refresh();
        if !self.view.contains(p) {
            return None;
        }
        let y = self.inside(p).y;
        let line = self.layout.lines_between(y, y).start;
        let r = self.on_window(self.layout.embed_box(&self.doc, line)?);
        r.contains(p).then_some((line, r))
    }

    // ---------- Focus and selection ----------

    pub fn set_focus(&mut self, on: bool) {
        if std::mem::replace(&mut self.focused, on) != on {
            self.cancel_composition();
            self.caret_since = time::now();
            self.win.invalidate();
        }
    }

    pub fn focused(&self) -> bool {
        self.focused
    }

    pub fn selection(&self) -> Selection {
        self.doc.sel
    }

    pub fn select(&mut self, anchor: Pos, caret: Pos) {
        self.doc.sel = Selection { anchor: self.doc.clamp(anchor), caret: self.doc.clamp(caret) };
        self.moved(false);
    }

    /// The view stays where it is.
    pub fn select_all(&mut self) {
        self.doc.sel = Selection { anchor: Pos::default(), caret: self.doc.end() };
        self.settle();
    }

    /// The whole line the caret is in (what "Check this line with AI" takes).
    pub fn select_line(&mut self) {
        let line = self.doc.sel.caret.line;
        self.select(Pos::new(line, 0), Pos::new(line, self.doc.line(line).len()));
    }

    /// The selected plain text, lines separated by CRLF.
    pub fn selected_text(&self) -> String {
        self.doc.text_in(self.doc.sel.start(), self.doc.sel.end())
    }

    /// Marks a part of the text: the mark moves along while the text around it changes.
    pub fn add_mark(&mut self, start: Pos, end: Pos) -> u32 {
        self.doc.add_mark(start, end)
    }

    pub fn mark(&self, id: u32) -> Option<(Pos, Pos)> {
        self.doc.mark(id)
    }

    pub fn drop_mark(&mut self, id: u32) {
        self.doc.drop_mark(id);
    }

    /// The caret was put somewhere.
    fn moved(&mut self, behind: bool) {
        (self.behind, self.goal_x) = (behind, None);
        self.settle();
        self.show_caret();
    }

    /// Typing starts a new undo step, the chosen style is forgotten, the caret is lit.
    fn settle(&mut self) {
        self.doc.end_typing();
        self.pending = None;
        self.caret_since = time::now();
        self.win.invalidate();
    }

    fn go(&mut self, to: Pos, behind: bool, extend: bool) {
        self.doc.sel = if extend { Selection { caret: to, ..self.doc.sel } } else { Selection::at(to) };
        self.moved(behind);
    }

    // ---------- Editing ----------

    /// After a change: the caret is lit and shows.
    fn edited(&mut self) {
        (self.behind, self.goal_x) = (false, None);
        self.caret_since = time::now();
        self.show_caret();
        self.win.invalidate();
    }

    /// How typed text will look.
    pub fn typing_style(&self) -> Style {
        let sel = self.doc.sel;
        let line = self.doc.line(sel.start().line);
        let near = line.style_for(sel.start().at);
        if sel.is_empty() { self.pending.unwrap_or(near) } else { line.style_at(sel.start().at).unwrap_or(near) }
    }

    /// Types text at the caret, replacing the selection; joins the typing before it as one undo step.
    pub fn type_text(&mut self, text: &str) {
        if self.read_only {
            return;
        }
        let sel = self.doc.sel;
        let line = self.doc.line(sel.caret.line);
        if self.kind == Kind::Rich && sel.is_empty() && line.embed().is_none() {
            // "/-" becomes a bullet and "/>" a checkbox as you type.
            if let Some(edit) = quick_insert::try_expand(&line.plain(), sel.caret.at, text) {
                return self.edit_line(sel.caret.line, &edit, true);
            }
        }
        let style = self.typing_style();
        let units = self.fitting(text);
        if units.is_empty() {
            return;
        }
        let over = self.overtype && sel.is_empty() && sel.caret.at < line.len();
        self.doc.edit(true, |d| {
            let end = if over { d.next(sel.caret) } else { sel.end() };
            let at = d.clear(sel.start(), end);
            d.sel = Selection::at(d.insert(at, &units, style));
        });
        self.pending = None;
        self.edited();
    }

    /// As much of a text as `max_len` leaves room for.
    fn fitting(&self, text: &str) -> Vec<u16> {
        let mut units: Vec<u16> = text.encode_utf16().collect();
        if self.max_len > 0 {
            let full = self.text().encode_utf16().count() - self.selected_text().encode_utf16().count();
            units.truncate(self.max_len.saturating_sub(full));
            if units.last().is_some_and(|u| (0xD800..0xDC00).contains(u)) {
                units.pop();
            }
        }
        units
    }

    /// Puts styled text in place of the selection, as one undo step (pasting).
    pub fn insert_spans(&mut self, spans: &[StyledSpan]) {
        if self.read_only {
            return;
        }
        let sel = self.doc.sel;
        self.doc.edit(false, |d| {
            let at = d.clear(sel.start(), sel.end());
            d.sel = Selection::at(d.insert_spans(at, spans));
        });
        self.pending = None;
        self.edited();
    }

    /// Replaces a part of the text, which keeps the look of its first character, and puts the caret after it.
    pub fn replace(&mut self, start: Pos, end: Pos, text: &str) {
        self.doc.sel = Selection { anchor: start, caret: end };
        let s = self.typing_style();
        self.insert_spans(&[StyledSpan { text: text.into(), bold: s.bold, italic: s.italic, strike: s.strike, color: s.color }]);
    }

    /// Puts attachments on lines of their own at the caret, in place of the selection.
    pub fn insert_attachments(&mut self, all: Vec<Embed>) {
        if self.read_only || all.is_empty() {
            return;
        }
        let sel = self.doc.sel;
        self.doc.edit(false, |d| {
            let at = d.delete(sel.start(), sel.end());
            d.sel = Selection::at(all.into_iter().fold(at, |at, embed| d.insert_embed(at, embed)));
        });
        self.edited();
    }

    /// Pastes rich text (bold, italic, strikethrough and text colors are kept) or plain text.
    pub fn paste(&mut self, data: &Data) {
        if self.read_only {
            return;
        }
        if let Some(spans) = self.offered_spans(data) {
            self.insert_spans(&spans);
        }
    }

    pub fn paste_markup(&mut self, text: &str, attach: impl FnMut(&str) -> Option<Embed>) {
        if self.read_only {
            return;
        }
        self.cancel_composition();
        let lines = Self::markup_lines(text, attach);
        let sel = self.doc.sel;
        self.doc.edit(false, |doc| {
            let mut at = doc.clear(sel.start(), sel.end());
            let mut needs_break = false;
            for line in lines {
                if let Some(embed) = line.embed {
                    if needs_break && at.at == 0 {
                        at = doc.split(at);
                    }
                    at = doc.insert_embed(at, embed);
                    needs_break = false;
                } else {
                    if needs_break {
                        at = doc.split(at);
                    }
                    at = doc.insert_spans(at, &line.spans());
                    needs_break = true;
                }
            }
            doc.sel = Selection::at(at);
        });
        self.pending = None;
        self.edited();
    }

    fn offered_spans(&self, data: &Data) -> Option<Vec<StyledSpan>> {
        if self.kind == Kind::Rich {
            if let Some(spans) = data.rtf().and_then(|r| rtf::read(&r)) {
                return Some(spans);
            }
        }
        let mut text = data.text()?;
        if self.kind == Kind::Line {
            text.truncate(text.find(['\r', '\n']).unwrap_or(text.len()));
        }
        Some(vec![StyledSpan { text: String::from_utf16_lossy(&self.fitting(&text)), ..Default::default() }])
    }

    /// What copying gives: the text, its rich form, and the files of attachments (a single picture also as itself).
    pub fn copied(&self) -> DataOut {
        let (a, b) = (self.doc.sel.start(), self.doc.sel.end());
        if a == b {
            return DataOut::default();
        }
        let mut out = DataOut::text(self.selected_text());
        if self.kind != Kind::Rich {
            return out;
        }
        let part = |i: usize| if i == a.line { a.at } else { 0 }..if i == b.line { b.at } else { self.doc.line(i).len() };
        let lines: Vec<_> = (a.line..=b.line).map(|i| self.doc.line(i).shown_spans(part(i))).collect();
        out.rtf = Some(rtf::write(&lines, self.layout.look.text.fonts, self.layout.look.text.size));
        let embeds: Vec<_> = self.doc.embeds_in(a, b).collect();
        out.files = embeds.iter().filter_map(|e| e.borrow().file()).filter(|f| f.exists()).collect();
        if !out.files.is_empty() && out.text.as_ref().is_some_and(|s| !s.trim().is_empty()) {
            let markup = (a.line..=b.line).zip(&lines).map(|(i, spans)| {
                let range = part(i);
                if !range.is_empty() {
                    if let Some(embed) = &self.doc.line(i).embed {
                        if embed.borrow().file().is_some_and(|file| out.files.contains(&file)) {
                            return embed.borrow().markup();
                        }
                    }
                }
                inline_markup::write(spans)
            }).collect::<Vec<_>>().join("\r\n");
            out.note_selection = Some(markup);
        }
        if let ([file], [embed]) = (&out.files[..], &embeds[..]) {
            if embed.borrow().is_picture() && self.selected_text().trim().is_empty() {
                out.picture = gfx::decode_file(file, 0).ok(); // without it the file alone still works
            }
        }
        out
    }

    pub fn copy(&self) -> bool {
        let out = self.copied();
        !out.is_empty() && out.copy()
    }

    pub fn cut(&mut self) {
        if self.copy() && !self.read_only {
            self.delete_selection();
        }
    }

    /// What is typed after it starts plain when nothing is left on the line.
    pub fn delete_selection(&mut self) {
        let sel = self.doc.sel;
        if self.read_only || sel.is_empty() {
            return;
        }
        self.doc.edit(false, |d| {
            let at = d.delete(sel.start(), sel.end());
            d.forget_blank_style(at.line);
            d.sel = Selection::at(at);
        });
        self.pending = None;
        self.edited();
    }

    /// Deletes between the caret and another place.
    fn delete_to(&mut self, to: Pos) {
        let from = self.doc.sel.caret;
        if self.read_only || from == to {
            return;
        }
        self.doc.edit(false, |d| d.sel = Selection::at(d.delete(from.min(to), from.max(to))));
        self.pending = None;
        self.edited();
    }

    pub fn backspace(&mut self, word: bool) {
        if !self.doc.sel.is_empty() {
            return self.delete_selection();
        }
        let p = self.doc.sel.caret;
        let line = self.doc.line(p.line);
        if p.at == 0 && line.is_indented() {
            return self.indent(p.line..p.line + 1, |first, level| if !std::mem::take(first) { *level -= 1 });
        }
        let to = if p.at == 0 || line.embed().is_some() {
            self.doc.previous(p)
        } else if word {
            self.doc.previous_word(p)
        } else {
            Pos::new(p.line, words::before_backspace(line.units(), p.at))
        };
        self.delete_to(to);
    }

    pub fn delete(&mut self, word: bool) {
        if !self.doc.sel.is_empty() {
            return self.delete_selection();
        }
        let p = self.doc.sel.caret;
        let (line, next) = (self.doc.line(p.line), self.doc.next(p));
        let beside_embed = line.embed().is_some() || self.doc.line(next.line).embed().is_some();
        if p.at == line.len() && !line.is_empty() && next != p && beside_embed {
            // A line and an attachment can't be joined: the caret goes over to it, and the next press takes it.
            return self.go(next, false, false);
        }
        self.delete_to(if word { self.doc.next_word(p) } else { next });
    }

    /// Enter; `plain`: without going on with a list (Shift+Enter).
    pub fn enter(&mut self, plain: bool) {
        if self.read_only || (self.kind == Kind::Rich && !plain && self.continue_list()) {
            return;
        }
        let (sel, style) = (self.doc.sel, self.typing_style());
        self.doc.edit(false, |d| {
            let at = d.delete(sel.start(), sel.end());
            d.sel = Selection::at(d.split(at));
        });
        self.pending = Some(style); // what is typed goes on as before, also in front of other text
        self.edited();
    }

    /// Enter on a list line starts the next item; on an empty item it ends the list.
    fn continue_list(&mut self) -> bool {
        let p = self.doc.sel.caret;
        let line = self.doc.line(p.line);
        if !self.doc.sel.is_empty() || line.embed().is_some() {
            return false;
        }
        let Some(edit) = checklist::continue_on_enter(&line.plain(), p.at, "\n") else { return false };
        if edit.replacement.is_empty() {
            self.edit_line(p.line, &edit, true);
            return true;
        }
        // The marker is never bold, italic or struck through, and neither is what is typed after it.
        let style = Style { color: line.style_for(p.at).color, ..Style::default() };
        self.doc.edit(false, |d| {
            let at = d.split(p);
            let marker: Vec<u16> = edit.replacement.trim_start_matches('\n').encode_utf16().collect();
            d.sel = Selection::at(d.insert(at, &marker, style));
        });
        self.pending = None;
        self.edited();
        true
    }

    /// A change of one line by the list logic, as one undo step; its new text is never bold or italic.
    fn edit_line(&mut self, line: usize, edit: &TextEdit, move_caret: bool) {
        let l = self.doc.line(line);
        let like = if edit.length > 0 { l.style_at(edit.start).unwrap_or_default() } else { l.style_for(edit.start) };
        let style = Style { bold: false, italic: false, ..like };
        let sel = self.doc.sel;
        self.doc.edit(false, |d| {
            let at = d.delete(Pos::new(line, edit.start), Pos::new(line, edit.start + edit.length));
            d.insert(at, &edit.replacement.encode_utf16().collect::<Vec<_>>(), style);
            d.sel = if move_caret { Selection::at(d.clamp(Pos::new(line, edit.caret_after))) } else { sel };
        });
        self.pending = None;
        if move_caret {
            self.edited();
        } else {
            self.win.invalidate();
        }
    }

    /// Ctrl+Enter: the caret's line becomes a checklist item, or its box is ticked or unticked.
    pub fn toggle_checklist(&mut self) {
        let p = self.doc.sel.caret;
        if !self.read_only && self.doc.line(p.line).embed().is_none() {
            let edit = checklist::toggle(&self.doc.line(p.line).plain(), p.at);
            self.edit_line(p.line, &edit, true);
        }
    }

    /// Changes the look of the selection; without one, of the word the caret is in, or of what is typed next.
    fn restyle(&mut self, change: impl Fn(&mut Style)) {
        if self.read_only || self.kind != Kind::Rich {
            return;
        }
        let sel = self.doc.sel;
        let (a, b) = if !sel.is_empty() {
            (sel.start(), sel.end())
        } else if words::inside_word(self.doc.line(sel.caret.line).units(), sel.caret.at) {
            self.doc.word_at(sel.caret)
        } else {
            let mut style = self.typing_style();
            change(&mut style);
            self.doc.end_typing();
            self.pending = Some(style);
            return;
        };
        self.doc.edit(false, |d| d.restyle(a, b, change));
        self.doc.end_typing();
        self.win.invalidate();
    }

    /// On when the selection begins without it, for all of the selection.
    pub fn toggle_bold(&mut self) {
        let on = !self.typing_style().bold;
        self.restyle(|s| s.bold = on);
    }

    pub fn toggle_italic(&mut self) {
        let on = !self.typing_style().italic;
        self.restyle(|s| s.italic = on);
    }

    /// Off only when all of the selection is struck through.
    pub fn toggle_strike(&mut self) {
        let sel = self.doc.sel;
        let all = if sel.is_empty() { self.typing_style().strike } else { self.doc.all(sel.start(), sel.end(), |s| s.strike) };
        self.restyle(|s| s.strike = !all);
    }

    /// Colors the selection or what is typed next; None gives the note's ink again.
    pub fn set_color(&mut self, tag: Option<&'static str>) {
        self.restyle(|s| s.color = tag);
    }

    /// The text color of all of the selection, None when it has several or none.
    pub fn color(&self) -> Option<&'static str> {
        let (sel, first) = (self.doc.sel, self.typing_style().color);
        first.filter(|tag| sel.is_empty() || self.doc.all(sel.start(), sel.end(), |s| s.color == Some(tag)))
    }

    /// No bold, italic, strikethrough or color any more (Ctrl+Space).
    pub fn clear_style(&mut self) {
        self.restyle(|s| *s = Style::default());
    }

    pub fn undo(&mut self) {
        if !self.read_only && self.doc.undo() {
            self.pending = None;
            self.edited();
        }
    }

    pub fn redo(&mut self) {
        if !self.read_only && self.doc.redo() {
            self.pending = None;
            self.edited();
        }
    }

    pub fn can_undo(&self) -> bool {
        self.doc.can_undo()
    }

    pub fn can_redo(&self) -> bool {
        self.doc.can_redo()
    }

    /// Tab inside a line types one; at its start, or with a selection, it indents (only to look at, it isn't saved).
    fn tab(&mut self, back: bool) {
        let (a, b) = (self.doc.sel.start(), self.doc.sel.end());
        if a == b && a.at > 0 {
            return self.type_text("\t");
        }
        let whole = a != b;
        self.indent(a.line..b.line + 1, |first, level| {
            if back {
                *first = false;
                *level = level.saturating_sub(1);
            } else if !whole && !*first {
                *first = true;
            } else {
                *level = (*level + 1).min(20);
            }
        });
    }

    fn indent(&mut self, lines: Range<usize>, change: impl Fn(&mut bool, &mut u8)) {
        if !self.read_only {
            self.doc.edit(false, |d| d.indent(lines, change));
            self.edited();
        }
    }

    // ---------- Spelling ----------

    /// Red lines under what [`Editor::set_spelling`] says, or not.
    pub fn show_spelling(&mut self, on: bool) {
        if std::mem::replace(&mut self.spelling, on) != on {
            self.recheck_spelling();
        }
    }

    /// Everything has to be checked again (another language, a word to ignore).
    pub fn recheck_spelling(&mut self) {
        self.doc.forget_spelling();
        self.win.invalidate();
    }

    /// Lines nobody checked yet. Check them on another thread and bring the answers to [`Editor::set_spelling`].
    pub fn spelling_wanted(&self) -> Vec<String> {
        if !self.spelling {
            return vec![];
        }
        self.doc.lines().iter().filter(|l| l.wants_spelling()).map(Line::plain).collect()
    }

    /// The wrong words of a line with this text (UTF-16 offsets). Ignored when no line says that any more.
    pub fn set_spelling(&mut self, text: &str, wrong: &[Range<usize>]) {
        if self.doc.set_spelling(text, wrong) {
            self.win.invalidate();
        }
    }

    /// The word marked as wrong at a place.
    pub fn misspelled_at(&self, p: Pos) -> Option<(Pos, Pos, String)> {
        let line = self.doc.line(p.line);
        let r = line.wrong.iter().find(|r| self.spelling && r.start <= p.at && p.at <= r.end)?;
        Some((Pos::new(p.line, r.start), Pos::new(p.line, r.end), String::from_utf16_lossy(&line.units()[r.clone()])))
    }
}
