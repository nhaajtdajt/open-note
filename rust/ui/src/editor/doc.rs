//! The text being edited: lines of styled text or one attachment, the selection, and undo.

use super::words;
use crate::gfx::{Canvas, Color, Point, Rect, Size, TextStyle};
use opennote_core::checklist;
use opennote_core::{inline_markup, StyledSpan};
use std::cell::RefCell;
use std::ops::Range;
use std::path::PathBuf;
use std::rc::Rc;

/// How a run of text looks. `color` is a text color's tag, None the note's ink.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub struct Style {
    pub bold: bool,
    pub italic: bool,
    pub strike: bool,
    pub color: Option<&'static str>,
}

/// A place between two characters: the line, and how many UTF-16 units of it come before.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Debug, Default, Hash)]
pub struct Pos {
    pub line: usize,
    pub at: usize,
}

impl Pos {
    pub const fn new(line: usize, at: usize) -> Self {
        Self { line, at }
    }
}

/// What is selected: from where it began to where the caret is.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub struct Selection {
    pub anchor: Pos,
    pub caret: Pos,
}

impl Selection {
    pub fn at(p: Pos) -> Self {
        Self { anchor: p, caret: p }
    }

    pub fn is_empty(&self) -> bool {
        self.anchor == self.caret
    }

    pub fn start(&self) -> Pos {
        self.anchor.min(self.caret)
    }

    pub fn end(&self) -> Pos {
        self.anchor.max(self.caret)
    }
}

/// Something that sits in the text like one big character: a picture, a video, a voice recording.
/// Points are in its own coordinates.
pub trait Attachment {
    /// The line of the stored text that stands for it, `![image](images/….png)`.
    fn markup(&self) -> String;
    /// Its file, for the clipboard and for opening it.
    fn file(&self) -> Option<PathBuf>;
    /// How big it is where `width` is free. `scale`: device pixels per DIP.
    fn size(&self, width: f32, scale: f32) -> Size;
    fn size_with_text(&self, width: f32, scale: f32, _text: TextStyle) -> Size {
        self.size(width, scale)
    }
    /// Pictures measure again when selection changes the thickness of their frame.
    fn size_selected(&self, width: f32, scale: f32, text: TextStyle, _selected: bool) -> Size {
        self.size_with_text(width, scale, text)
    }
    /// `ink`: the color of the note's text.
    fn paint(&self, c: &Canvas, r: Rect, selected: bool, ink: Color);
    /// A click; true when it was on a control (play, the timeline…), which then gets [`Attachment::drag`] until the button is up.
    fn press(&mut self, _at: Point, _size: Size) -> bool {
        false
    }
    fn drag(&mut self, _at: Point, _size: Size) {}
    /// The mouse is over it, or left it (None). True when it looks different now.
    fn hover(&mut self, _at: Option<Point>, _size: Size) -> bool {
        false
    }
    /// The editor scrolled this line out of view.
    fn scrolled_away(&self) {}
    /// Stops playing and lets go of the file: the note is closing, or another tab is shown.
    fn stop(&mut self) {}
    /// A double-click opens its file.
    fn opens(&self) -> bool {
        true
    }
    /// The tip while the mouse is over it.
    fn tip(&self) -> Option<String> {
        None
    }
    /// The picture itself goes to the clipboard too, when it alone is copied.
    fn is_picture(&self) -> bool {
        false
    }
}

pub type Embed = Rc<RefCell<dyn Attachment>>;

/// Stands for an attachment in a line's text.
pub const EMBED_CHAR: u16 = 0xFFFC;

#[derive(Clone, PartialEq, Debug)]
pub(super) struct Run {
    pub len: usize,
    pub style: Style,
}

/// One paragraph. Its layout is kept beside it, never copied with it.
#[derive(Default)]
pub struct Line {
    pub(super) text: Vec<u16>,
    pub(super) runs: Vec<Run>,
    pub(super) embed: Option<Embed>,
    /// What is typed on it looks like this while it is empty.
    pub(super) blank: Style,
    /// Tab at its start: seen, but not saved (as in the original). The first level moves only the first row.
    pub(super) first_indent: bool,
    pub(super) indent: u8,
    /// Wrong words, as the spelling checker said. Kept in place while the line changes, until it says again.
    pub(super) wrong: Vec<Range<usize>>,
    pub(super) checked: bool,
    pub(super) cache: super::layout::Cache,
}

impl Clone for Line {
    fn clone(&self) -> Self {
        Line {
            text: self.text.clone(),
            runs: self.runs.clone(),
            embed: self.embed.clone(),
            wrong: self.wrong.clone(),
            cache: Default::default(),
            ..*self
        }
    }
}

impl Line {
    pub fn new(spans: &[StyledSpan]) -> Line {
        let mut line = Line::default();
        for s in spans {
            let units: Vec<u16> = s.text.encode_utf16().collect();
            line.insert(line.len(), &units, style_of(s));
        }
        line
    }

    pub fn attachment(embed: Embed) -> Line {
        Line { text: vec![EMBED_CHAR], runs: vec![Run { len: 1, style: Style::default() }], embed: Some(embed), ..Default::default() }
    }

    pub fn len(&self) -> usize {
        self.text.len()
    }

    pub fn is_empty(&self) -> bool {
        self.text.is_empty()
    }

    pub fn embed(&self) -> Option<&Embed> {
        self.embed.as_ref()
    }

    pub fn units(&self) -> &[u16] {
        &self.text
    }

    pub(super) fn is_indented(&self) -> bool {
        self.first_indent || self.indent > 0
    }

    pub(super) fn wants_spelling(&self) -> bool {
        !self.checked && self.embed.is_none() && !self.is_empty()
    }

    /// The plain text, an attachment being U+FFFC.
    pub fn plain(&self) -> String {
        String::from_utf16_lossy(&self.text)
    }

    pub fn spans(&self) -> Vec<StyledSpan> {
        self.pieces()
            .map(|(r, s)| {
                let text = String::from_utf16_lossy(&self.text[r]);
                StyledSpan { text, bold: s.bold, italic: s.italic, color: s.color, strike: s.strike }
            })
            .collect()
    }

    /// A part of it as it looks, the line through a ticked item included; nothing for an attachment.
    pub(super) fn shown_spans(&self, range: Range<usize>) -> Vec<StyledSpan> {
        if self.embed.is_some() {
            return vec![];
        }
        let mut part = Line { text: self.text.clone(), runs: self.runs.clone(), ..Default::default() };
        if let Some(done) = self.done_part() {
            part.restyle(done, &|s| s.strike = true);
        }
        part.remove(range.end..part.len());
        part.remove(0..range.start);
        part.spans()
    }

    /// The line as it is stored.
    pub fn markup(&self) -> String {
        match &self.embed {
            Some(e) => e.borrow().markup(),
            None => inline_markup::write(&self.spans()),
        }
    }

    pub(super) fn pieces(&self) -> impl Iterator<Item = (Range<usize>, Style)> + '_ {
        let mut at = 0;
        self.runs.iter().map(move |r| {
            at += r.len;
            (at - r.len..at, r.style)
        })
    }

    /// The text of a ticked item: drawn struck through, whatever its own style says.
    pub(super) fn done_part(&self) -> Option<Range<usize>> {
        if self.text.first() != Some(&(checklist::DONE as u16)) {
            return None;
        }
        checklist::items(&self.plain()).first().filter(|i| i.2).map(|i| i.0..i.1)
    }

    /// How the character at `at` looks.
    pub(super) fn style_at(&self, at: usize) -> Option<Style> {
        self.pieces().find(|(r, _)| r.contains(&at)).map(|(_, s)| s)
    }

    /// How text typed at `at` looks: like what is before it, at the start like what follows.
    pub(super) fn style_for(&self, at: usize) -> Style {
        self.style_at(at.saturating_sub(1)).unwrap_or(self.blank)
    }

    fn insert(&mut self, at: usize, text: &[u16], style: Style) {
        if text.is_empty() {
            return;
        }
        self.text.splice(at..at, text.iter().copied());
        self.changed(at..at, text.len());
        let i = self.cut(at);
        self.runs.insert(i, Run { len: text.len(), style });
        self.tidy();
    }

    /// `len` units came instead of a part: words it touched are no longer known to be wrong.
    fn changed(&mut self, part: Range<usize>, len: usize) {
        self.checked = false;
        self.wrong.retain(|r| r.end < part.start || r.start > part.end);
        for r in self.wrong.iter_mut().filter(|r| r.start > part.start) {
            *r = r.start + len - part.len()..r.end + len - part.len();
        }
    }

    /// Makes a run begin at `at` and says which.
    fn cut(&mut self, at: usize) -> usize {
        let mut start = 0;
        for i in 0..self.runs.len() {
            if start == at {
                return i;
            }
            let end = start + self.runs[i].len;
            if at < end {
                let style = self.runs[i].style;
                self.runs[i].len = at - start;
                self.runs.insert(i + 1, Run { len: end - at, style });
                return i + 1;
            }
            start = end;
        }
        self.runs.len()
    }

    /// Joins runs that look the same.
    fn tidy(&mut self) {
        self.runs.retain(|r| r.len > 0);
        let mut i = 1;
        while i < self.runs.len() {
            if self.runs[i].style == self.runs[i - 1].style {
                self.runs[i - 1].len += self.runs.remove(i).len;
            } else {
                i += 1;
            }
        }
        self.cache = Default::default();
    }

    fn remove(&mut self, range: Range<usize>) {
        if range.is_empty() {
            return;
        }
        self.changed(range.clone(), 0);
        let (a, b) = (self.cut(range.start), self.cut(range.end));
        let gone = self.runs.drain(a..b).next();
        self.text.drain(range);
        if self.text.is_empty() {
            self.blank = gone.map(|r| r.style).unwrap_or_default();
        }
        self.tidy();
    }

    /// Takes off and gives back everything from `at` on.
    fn split_off(&mut self, at: usize) -> Line {
        let blank = self.style_for(at);
        let i = self.cut(at);
        let mut rest = Line { text: self.text.split_off(at), runs: self.runs.split_off(i), blank, first_indent: self.first_indent, indent: self.indent, ..Default::default() };
        self.blank = blank;
        self.changed(at..usize::MAX / 2, 0);
        self.tidy();
        rest.tidy();
        rest
    }

    fn append(&mut self, other: Line) {
        if self.is_empty() {
            self.blank = other.blank;
        }
        self.changed(self.len()..self.len(), 0);
        self.text.extend(other.text);
        self.runs.extend(other.runs);
        self.tidy();
    }

    fn restyle(&mut self, range: Range<usize>, change: &dyn Fn(&mut Style)) {
        let (a, b) = (self.cut(range.start), self.cut(range.end));
        self.runs[a..b].iter_mut().for_each(|r| change(&mut r.style));
        self.tidy();
    }
}

pub(super) fn style_of(s: &StyledSpan) -> Style {
    Style { bold: s.bold, italic: s.italic, strike: s.strike, color: s.color }
}

/// Some lines as they were before a change, and which ones stand there now.
struct Step {
    first: usize,
    lines: Vec<Line>,
    /// How many lines are there instead.
    now: usize,
    before: Selection,
    after: Selection,
}

/// A part of the text that stays marked while the text around it changes.
#[derive(Clone)]
struct Mark {
    id: u32,
    start: Pos,
    end: Pos,
}

pub(super) struct Preview {
    step: Step,
    marks: Vec<Mark>,
}

#[derive(Default)]
struct Change {
    depth: u32,
    typing: bool,
    step: Option<Step>,
    before: Selection,
    /// An attachment was taken out: the history starts again from here.
    forget: bool,
    preview: bool,
}

pub struct Document {
    lines: Vec<Line>,
    pub sel: Selection,
    undo: Vec<Step>,
    redo: Vec<Step>,
    change: Change,
    /// The last undo step is typing that may still grow.
    typing: bool,
    marks: Vec<Mark>,
    next_mark: u32,
    /// Counts changes of the content, so others can tell whether what they know is old.
    pub version: u64,
}

/// WPF's UndoLimit on the notes.
const UNDO_LIMIT: usize = 100;

impl Default for Document {
    fn default() -> Self {
        Document {
            lines: vec![Line::default()],
            sel: Selection::default(),
            undo: vec![],
            redo: vec![],
            change: Change::default(),
            typing: false,
            marks: vec![],
            next_mark: 0,
            version: 0,
        }
    }
}

impl Document {
    /// Never empty.
    pub fn lines(&self) -> &[Line] {
        &self.lines
    }

    /// Everything anew, with an empty history and the caret at the top.
    pub fn load(&mut self, lines: Vec<Line>) {
        let version = self.version;
        *self = Document { version: version + 1, ..Default::default() };
        if !lines.is_empty() {
            self.lines = lines;
        }
    }

    pub(super) fn reload(&mut self, lines: Vec<Line>) {
        let marks = std::mem::take(&mut self.marks);
        let next_mark = self.next_mark;
        self.load(lines);
        self.marks = marks.into_iter().map(|m| Mark { start: self.clamp(m.start), end: self.clamp(m.end), ..m }).collect();
        self.next_mark = next_mark;
    }

    pub fn line(&self, i: usize) -> &Line {
        &self.lines[i]
    }

    /// Only for its layout: changes of the text go through edit().
    pub(super) fn line_mut(&mut self, i: usize) -> &mut Line {
        &mut self.lines[i]
    }

    pub fn end(&self) -> Pos {
        let last = self.lines.len() - 1;
        Pos::new(last, self.lines[last].len())
    }

    /// The nearest place that exists.
    pub fn clamp(&self, p: Pos) -> Pos {
        if p.line >= self.lines.len() {
            return self.end();
        }
        Pos::new(p.line, p.at.min(self.lines[p.line].len()))
    }

    /// Text between two places, lines joined with CRLF, attachments left out.
    pub fn text_in(&self, a: Pos, b: Pos) -> String {
        let mut out = String::new();
        for i in a.line..=b.line {
            let line = &self.lines[i];
            let from = if i == a.line { a.at } else { 0 };
            let to = if i == b.line { b.at } else { line.len() };
            if line.embed.is_none() {
                out.push_str(&String::from_utf16_lossy(&line.text[from..to]));
            } else if from < to {
                out.push(' '); // as WPF's own text of a picture
            }
            if i < b.line {
                out.push_str("\r\n");
            }
        }
        out
    }

    pub fn embeds_in(&self, a: Pos, b: Pos) -> impl Iterator<Item = &Embed> {
        self.lines[a.line..=b.line].iter().enumerate().filter_map(move |(i, l)| {
            let line = a.line + i;
            let inside = (line > a.line || a.at == 0) && (line < b.line || b.at > 0);
            l.embed.as_ref().filter(|_| inside)
        })
    }

    // ---------- Changes and undo ----------

    /// Everything `f` changes is one undo step. With `typing` it joins the typing just before it.
    pub fn edit<R>(&mut self, typing: bool, f: impl FnOnce(&mut Self) -> R) -> R {
        if self.change.depth == 0 {
            self.change = Change { typing, before: self.sel, ..Default::default() };
            if typing && self.typing {
                self.change.step = self.undo.pop();
            }
        }
        self.change.depth += 1;
        let r = f(self);
        self.change.depth -= 1;
        if self.change.depth == 0 {
            let change = std::mem::take(&mut self.change);
            if change.forget {
                self.undo.clear();
                self.redo.clear();
            }
            if let Some(mut step) = change.step {
                step.after = self.sel;
                self.undo.push(step);
                self.redo.clear();
                if self.undo.len() > UNDO_LIMIT {
                    self.undo.remove(0);
                }
                self.typing = change.typing;
            }
        }
        r
    }

    pub(super) fn is_typing(&self) -> bool {
        self.typing
    }

    /// Show an IME's provisional text without changing the undo or redo history.
    pub(super) fn preview(&mut self, f: impl FnOnce(&mut Self)) -> Preview {
        let marks = self.marks.clone();
        self.change = Change { depth: 1, before: self.sel, preview: true, ..Default::default() };
        f(self);
        let change = std::mem::take(&mut self.change);
        let step = change.step.expect("a preview inserts text");
        Preview { step, marks }
    }

    pub(super) fn cancel_preview(&mut self, mut preview: Preview) {
        let typing = self.typing;
        self.swap(&mut preview.step);
        self.typing = typing;
        self.sel = preview.step.before;
        self.marks = preview.marks;
    }

    /// What is typed next starts an undo step of its own (the caret was moved).
    pub fn end_typing(&mut self) {
        self.typing = false;
    }

    /// Keeps lines as they are for undo, before they change.
    fn touch(&mut self, first: usize, count: usize) {
        debug_assert!(self.change.depth > 0, "changes happen inside edit()");
        self.version += 1;
        let lines = &self.lines;
        let step = self.change.step.get_or_insert_with(|| Step { first, lines: vec![], now: 0, before: self.change.before, after: Selection::default() });
        if first < step.first {
            step.lines.splice(0..0, lines[first..step.first].iter().cloned());
            step.now += step.first - first;
            step.first = first;
        }
        let (end, kept) = (first + count, step.first + step.now);
        if end > kept {
            step.lines.extend(lines[kept..end].iter().cloned());
            step.now += end - kept;
        }
    }

    fn splice(&mut self, range: Range<usize>, with: Vec<Line>) {
        let step = self.change.step.as_mut().expect("touched before");
        step.now = step.now + with.len() - range.len();
        self.lines.splice(range, with);
    }

    pub fn can_undo(&self) -> bool {
        !self.undo.is_empty()
    }

    pub fn can_redo(&self) -> bool {
        !self.redo.is_empty()
    }

    pub fn undo(&mut self) -> bool {
        let Some(mut step) = self.undo.pop() else { return false };
        self.swap(&mut step);
        self.sel = step.before;
        self.redo.push(step);
        true
    }

    pub fn redo(&mut self) -> bool {
        let Some(mut step) = self.redo.pop() else { return false };
        self.swap(&mut step);
        self.sel = step.after;
        self.undo.push(step);
        true
    }

    fn swap(&mut self, step: &mut Step) {
        self.typing = false;
        self.version += 1;
        let old = std::mem::take(&mut step.lines);
        let now = old.len();
        step.lines = self.lines.splice(step.first..step.first + step.now, old).collect();
        step.now = now;
        let marks = std::mem::take(&mut self.marks);
        self.marks = marks.into_iter().map(|m| Mark { start: self.clamp(m.start), end: self.clamp(m.end), ..m }).collect();
    }

    // ---------- Marks ----------

    pub fn add_mark(&mut self, start: Pos, end: Pos) -> u32 {
        self.next_mark += 1;
        self.marks.push(Mark { id: self.next_mark, start, end });
        self.next_mark
    }

    pub fn mark(&self, id: u32) -> Option<(Pos, Pos)> {
        self.marks.iter().find(|m| m.id == id).map(|m| (m.start, m.end.max(m.start)))
    }

    pub fn drop_mark(&mut self, id: u32) {
        self.marks.retain(|m| m.id != id);
    }

    /// After text came in at `at`, reaching to `to`.
    fn grown(&mut self, at: Pos, to: Pos) {
        let moved = |p: Pos, also_at: bool| {
            if p < at || (p == at && !also_at) {
                p
            } else if p.line == at.line {
                Pos::new(to.line, to.at + p.at - at.at)
            } else {
                Pos::new(p.line + to.line - at.line, p.at)
            }
        };
        for m in &mut self.marks {
            (m.start, m.end) = (moved(m.start, true), moved(m.end, false));
        }
    }

    // ---------- What edits are made of (inside edit()) ----------

    /// Removes what is between two places and gives the place that is left.
    pub fn delete(&mut self, a: Pos, b: Pos) -> Pos {
        if a >= b {
            return a;
        }
        let (a, b) = self.remove_embeds(a, b);
        if a >= b {
            return a;
        }
        self.touch(a.line, b.line - a.line + 1);
        if a.line == b.line {
            self.lines[a.line].remove(a.at..b.at);
        } else {
            // An attachment at either end stays (what was inside is gone by now) and keeps its own line.
            let rest = if self.lines[b.line].embed.is_some() { None } else { Some(self.lines[b.line].split_off(b.at)) };
            let first = &mut self.lines[a.line];
            match (first.embed.is_some(), rest) {
                (false, Some(rest)) => {
                    if a.at < first.len() {
                        first.remove(a.at..first.len());
                    }
                    if first.is_empty() {
                        (first.first_indent, first.indent) = (rest.first_indent, rest.indent);
                    }
                    first.append(rest);
                    self.splice(a.line + 1..b.line + 1, vec![]);
                }
                (true, Some(rest)) if rest.is_empty() => self.splice(a.line + 1..b.line + 1, vec![]),
                (true, Some(rest)) => self.splice(a.line + 1..b.line + 1, vec![rest]),
                (false, None) => {
                    if a.at < first.len() {
                        first.remove(a.at..first.len());
                    }
                    let from = if first.is_empty() { a.line } else { a.line + 1 };
                    self.splice(from..b.line, vec![]);
                }
                (true, None) => self.splice(a.line + 1..b.line, vec![]),
            }
        }
        for m in &mut self.marks {
            for p in [&mut m.start, &mut m.end] {
                if *p >= b {
                    *p = if p.line == b.line { Pos::new(a.line, a.at + p.at - b.at) } else { Pos::new(p.line + a.line - b.line, p.at) };
                } else if *p > a {
                    *p = a;
                }
            }
        }
        self.clamp(a)
    }

    /// Removes what is between two places to put something else there: in place of a whole attachment
    /// that is a line of its own.
    pub fn clear(&mut self, a: Pos, b: Pos) -> Pos {
        if a.line == b.line && a < b && self.lines[a.line].embed.is_some() {
            self.split(b);
            self.delete(a, b);
            return Pos::new(a.line, 0);
        }
        self.delete(a, b)
    }

    /// Takes out the attachments between two places. That can't be undone, and the history starts
    /// again after it, as in the original. Gives the two places as they are then.
    pub fn remove_embeds(&mut self, a: Pos, b: Pos) -> (Pos, Pos) {
        let (mut a, mut b) = (a, b);
        for i in (a.line..=b.line).rev() {
            let inside = (i > a.line || a.at == 0) && (i < b.line || b.at > 0);
            let Some(embed) = self.lines[i].embed.as_ref().filter(|_| inside) else {
                continue;
            };
            if self.change.preview {
                self.touch(i, 1);
                let only = self.lines.len() == 1;
                let replacement = if only { vec![Line::default()] } else { vec![] };
                self.splice(i..i + 1, replacement);
                if only {
                    return (Pos::default(), Pos::default());
                }
            } else {
                embed.borrow_mut().stop();
                self.change.forget = true;
                self.change.step = None;
                self.version += 1;
                if self.lines.len() == 1 {
                    self.lines[0] = Line::default();
                    return (Pos::default(), Pos::default());
                }
                self.lines.remove(i);
            }
            // The end falls back to the line before; the start goes on to the line after, if any.
            let (before, after) = (i.checked_sub(1).map(|p| Pos::new(p, self.lines[p].len())), Pos::new(i, 0));
            let after = if i < self.lines.len() { after } else { before.expect("another line") };
            let before = before.unwrap_or(after);
            let moved = |p: Pos, to: Pos| if p.line > i { Pos::new(p.line - 1, p.at) } else if p.line == i { to } else { p };
            (a, b) = (moved(a, after), moved(b, before));
            for m in &mut self.marks {
                (m.start, m.end) = (moved(m.start, after), moved(m.end, before));
            }
        }
        if a > b {
            a = b;
        }
        if self.change.forget {
            self.change.before = Selection { anchor: a, caret: b };
        }
        (a, b)
    }

    /// Puts text without line breaks at a place. Beside an attachment it gets a line of its own.
    pub fn insert(&mut self, at: Pos, text: &[u16], style: Style) -> Pos {
        if text.is_empty() {
            return at;
        }
        let at = self.beside_embed(at);
        self.touch(at.line, 1);
        self.lines[at.line].insert(at.at, text, style);
        let to = Pos::new(at.line, at.at + text.len());
        self.grown(at, to);
        to
    }

    /// Where text can go: a new line before or after an attachment, anything else as it is.
    fn beside_embed(&mut self, at: Pos) -> Pos {
        if self.lines[at.line].embed.is_none() {
            return at;
        }
        self.touch(at.line, 1);
        let i = at.line + at.at;
        self.splice(i..i, vec![Line::default()]);
        if at.at == 0 {
            self.grown(at, Pos::new(at.line + 1, 0));
        }
        Pos::new(i, 0)
    }

    /// Enter: gives the start of the new line.
    pub fn split(&mut self, at: Pos) -> Pos {
        self.touch(at.line, 1);
        let next = Pos::new(at.line + 1, 0);
        if self.lines[at.line].embed.is_some() {
            let i = at.line + at.at;
            self.splice(i..i, vec![Line::default()]);
        } else {
            let rest = self.lines[at.line].split_off(at.at);
            self.splice(next.line..next.line, vec![rest]);
        }
        self.grown(at, next);
        next
    }

    /// Puts styled text in, with its line breaks.
    pub fn insert_spans(&mut self, mut at: Pos, spans: &[StyledSpan]) -> Pos {
        for s in spans {
            let text = s.text.replace("\r\n", "\n").replace('\r', "\n");
            for (i, part) in text.split('\n').enumerate() {
                if i > 0 {
                    at = self.split(at);
                }
                at = self.insert(at, &part.encode_utf16().collect::<Vec<_>>(), style_of(s));
            }
        }
        at
    }

    /// Puts an attachment on a line of its own and the caret on the line after it: above the line when
    /// the caret is at its start, else between its two halves.
    pub fn insert_embed(&mut self, at: Pos, embed: Embed) -> Pos {
        self.touch(at.line, 1);
        let line = Line::attachment(embed);
        let after = if at.at == 0 { Pos::new(at.line + 1, 0) } else { Pos::new(at.line + 2, 0) };
        if at.at == 0 {
            self.splice(at.line..at.line, vec![line]);
        } else if self.lines[at.line].embed.is_some() {
            self.splice(at.line + 1..at.line + 1, vec![line, Line::default()]);
        } else {
            let rest = self.lines[at.line].split_off(at.at);
            self.splice(at.line + 1..at.line + 1, vec![line, rest]);
        }
        self.grown(at, after);
        after
    }

    /// Changes how the text between two places looks.
    pub fn restyle(&mut self, a: Pos, b: Pos, change: impl Fn(&mut Style)) {
        for i in a.line..=b.line {
            let line = &self.lines[i];
            let from = if i == a.line { a.at } else { 0 };
            let to = if i == b.line { b.at } else { line.len() };
            if line.embed.is_some() {
                continue;
            }
            if from < to {
                let same = line.pieces().all(|(r, s)| {
                    let mut t = s;
                    change(&mut t);
                    t == s || r.end <= from || r.start >= to
                });
                if !same {
                    self.touch(i, 1);
                    self.lines[i].restyle(from..to, &change);
                }
            }
            if self.lines[i].is_empty() {
                change(&mut self.lines[i].blank);
            }
        }
    }

    /// Text typed on this line, if it is empty, will look plain.
    pub(super) fn forget_blank_style(&mut self, line: usize) {
        self.lines[line].blank = Style::default();
    }

    /// Changes the indent of whole lines.
    pub fn indent(&mut self, lines: Range<usize>, change: impl Fn(&mut bool, &mut u8)) {
        self.touch(lines.start, lines.len());
        for line in &mut self.lines[lines] {
            change(&mut line.first_indent, &mut line.indent);
            line.cache = Default::default();
        }
    }

    /// True when all the text between two places satisfies `test`. Empty lines don't count.
    pub fn all(&self, a: Pos, b: Pos, test: impl Fn(&Style) -> bool) -> bool {
        (a.line..=b.line).all(|i| {
            let from = if i == a.line { a.at } else { 0 };
            let to = if i == b.line { b.at } else { self.lines[i].len() };
            self.lines[i].embed.is_some() || self.lines[i].pieces().all(|(r, s)| r.end <= from || r.start >= to || test(&s))
        })
    }

    pub(super) fn forget_spelling(&mut self) {
        for line in &mut self.lines {
            (line.checked, line.wrong) = (false, vec![]);
        }
    }

    /// True when a line with this text took the answer.
    pub(super) fn set_spelling(&mut self, text: &str, wrong: &[Range<usize>]) -> bool {
        let units: Vec<u16> = text.encode_utf16().collect();
        let mut any = false;
        for line in self.lines.iter_mut().filter(|l| l.wants_spelling() && l.text == units) {
            line.wrong = wrong.iter().filter(|r| r.start < r.end && r.end <= units.len()).cloned().collect();
            (line.checked, any) = (true, true);
        }
        any
    }

    // ---------- Walking ----------

    /// One character on (a line's end is one).
    pub fn next(&self, p: Pos) -> Pos {
        let line = &self.lines[p.line];
        if p.at < line.len() {
            Pos::new(p.line, words::next_stop(&line.text, p.at))
        } else if p.line + 1 < self.lines.len() {
            Pos::new(p.line + 1, 0)
        } else {
            p
        }
    }

    pub fn previous(&self, p: Pos) -> Pos {
        if p.at > 0 {
            Pos::new(p.line, words::previous_stop(&self.lines[p.line].text, p.at))
        } else if p.line > 0 {
            Pos::new(p.line - 1, self.lines[p.line - 1].len())
        } else {
            p
        }
    }

    /// One word on; a line's end stops it.
    pub fn next_word(&self, p: Pos) -> Pos {
        let line = &self.lines[p.line];
        if p.at < line.len() { Pos::new(p.line, words::next_word(&line.text, p.at)) } else { self.next(p) }
    }

    pub fn previous_word(&self, p: Pos) -> Pos {
        if p.at > 0 { Pos::new(p.line, words::previous_word(&self.lines[p.line].text, p.at)) } else { self.previous(p) }
    }

    /// The word at a place, with the spaces after it.
    pub fn word_at(&self, p: Pos) -> (Pos, Pos) {
        let (a, b) = words::word_at(&self.lines[p.line].text, p.at);
        (Pos::new(p.line, a), Pos::new(p.line, b))
    }

    pub fn at_word_boundary(&self, p: Pos) -> bool {
        words::is_word_boundary(&self.lines[p.line].text, p.at)
    }
}
