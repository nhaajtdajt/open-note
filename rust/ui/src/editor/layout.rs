//! Lines of the document laid out with DirectWrite, and the way between places in the text and
//! places on the screen. A line is laid out again only when it, the width or the look changes;
//! layouts of lines out of sight are let go, their heights are kept.

use super::doc::{Document, Line, Pos};
use crate::gfx::{factories, font, text_range, Color, Fit, Point, Rect, Text, TextStyle, BOLD};
use opennote_core::palette;
use std::ops::Range;
use windows::core::BOOL;
use windows::Win32::Graphics::DirectWrite::*;
use windows_core::Interface;

/// How the text looks.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Look {
    /// Font, size, weight. With a `line_height` all rows are that tall, as WPF's BlockLineHeight.
    pub text: TextStyle,
    pub ink: Color,
    /// Text colors in their shades for a dark note.
    pub dark: bool,
    pub selection: Color,
    /// Left, top, right, bottom, as the control's Padding.
    pub padding: [f32; 4],
    /// Room WPF keeps free beside the text for the caret: 5 in a RichTextBox, 2 in a TextBox.
    pub inset: f32,
    /// Lines that don't fit go on in a new row; otherwise the text scrolls sideways.
    pub wrap: bool,
}

impl Look {
    /// A note's text: line spacing 1.45, padding 11,9,6,6.
    pub fn note(fonts: &'static str, size: f32) -> Look {
        Look {
            text: TextStyle::new(fonts, size).line_height(size * 1.45),
            ink: Color::BLACK,
            dark: false,
            selection: Color::hex(0x0078D7).fade(0.35),
            padding: [11.0, 9.0, 6.0, 6.0],
            inset: 5.0,
            wrap: true,
        }
    }

    /// A plain WPF TextBox.
    pub fn plain(text: TextStyle) -> Look {
        Look { text, selection: Color::hex(0x0078D7).fade(0.4), padding: [0.0; 4], inset: 2.0, wrap: false, ..Look::note("Segoe UI", 12.0) }
    }

    /// What a text color's tag looks like on this paper.
    pub fn color(&self, tag: &str) -> Color {
        let c = palette::TEXT_COLORS.iter().find(|c| c.tag == tag).unwrap_or(&palette::TEXT_COLORS[0]);
        let (r, g, b) = palette::parse_rgb(if self.dark { c.dark_paper_hex } else { c.hex });
        Color::rgb(r, g, b)
    }
}

/// One level of indent (Tab at the start of a line).
const INDENT: f32 = 20.0;

/// A row of a wrapped line: its part of the text, spaces at its end included.
pub(super) struct Row {
    pub range: Range<usize>,
    pub top: f32,
    pub height: f32,
}

pub(super) struct Laid {
    pub text: Text,
    pub rows: Vec<Row>,
}

/// What is known about a line's place. `epoch` 0: nothing yet.
#[derive(Default)]
pub(super) struct Cache {
    epoch: u32,
    width: f32,
    /// The text's own width when it fits in one row: any wider area changes nothing.
    single: Option<f32>,
    pub height: f32,
    laid: Option<Laid>,
    selected: bool,
}

/// Lays a document out for a width. `epoch` counts the changes of look.
pub(super) struct Layout {
    pub look: Look,
    pub scale: f32,
    pub width: f32,
    /// What attachments may fill: the same with and without a scroll bar, so they don't change size for one.
    pub embed_width: f32,
    pub epoch: u32,
    /// Top of every line, and the bottom of the last.
    pub tops: Vec<f32>,
}

fn line_metrics(layout: &IDWriteTextLayout) -> Vec<DWRITE_LINE_METRICS> {
    unsafe {
        let mut n = 0;
        let _ = layout.GetLineMetrics(None, &mut n);
        let mut found = vec![DWRITE_LINE_METRICS::default(); n as usize];
        let _ = layout.GetLineMetrics(Some(&mut found), &mut n);
        found
    }
}

impl Layout {
    pub fn new(look: Look) -> Layout {
        Layout { look, scale: 1.0, width: 0.0, embed_width: 0.0, epoch: 1, tops: vec![0.0] }
    }

    pub fn height(&self) -> f32 {
        self.tops.last().copied().unwrap_or(0.0)
    }

    /// How far in a line's text begins. (WPF moves only the first row for the first level; it is the
    /// same for lines of one row, and never saved.)
    fn indent(&self, line: &Line) -> f32 {
        self.look.inset + INDENT * (line.indent as f32 + line.first_indent as u8 as f32)
    }

    fn area(&self, line: &Line) -> f32 {
        (self.width - self.indent(line) - self.look.inset).max(1.0)
    }

    /// Measures what changed since the last time.
    pub fn measure(&mut self, doc: &mut Document) {
        self.tops.clear();
        let mut top = 0.0;
        for i in 0..doc.lines().len() {
            self.tops.push(top);
            let width = self.area(doc.line(i));
            let cache = &doc.line(i).cache;
            let fits = cache.width == width || cache.single.is_some_and(|w| w <= width && w <= cache.width);
            let selected = selected_picture(doc, i);
            if cache.epoch != self.epoch || !fits || cache.selected != selected {
                self.lay(doc.line_mut(i), width, selected);
            }
            top += doc.line(i).cache.height;
        }
        self.tops.push(top);
    }

    fn lay(&self, line: &mut Line, width: f32, selected: bool) {
        if let Some(embed) = &line.embed {
            // The row follows the attachment (WPF's MaxHeight stacking), which has a margin of 3 above and below.
            let height = (embed.borrow().size_selected(self.embed_width, self.scale, self.look.text, selected).h + 6.0).max(self.look.text.height());
            line.cache = Cache { epoch: self.epoch, width, single: None, height, laid: None, selected };
            return;
        }
        let laid = self.lay_text(line, width);
        let height = laid.rows.last().map_or(0.0, |r| r.top + r.height);
        let single = (laid.rows.len() == 1).then_some(laid.text.size.w);
        line.cache = Cache { epoch: self.epoch, width, single, height, laid: Some(laid), selected: false };
    }

    fn lay_text(&self, line: &Line, width: f32) -> Laid {
        let fit = if self.look.wrap { Fit::Wrap(width) } else { Fit::Single };
        let mut text = Text::from_wide(&line.text, &self.look.text, fit);
        let layout = &text.layout;
        unsafe {
            for (range, s) in line.pieces() {
                let r = text_range(range);
                if s.bold {
                    let _ = layout.SetFontWeight(DWRITE_FONT_WEIGHT(BOLD as i32), r);
                }
                if s.italic {
                    let _ = layout.SetFontStyle(DWRITE_FONT_STYLE_ITALIC, r);
                }
                if let Some(tag) = s.color {
                    let _ = layout.SetDrawingEffect(&factories().brush(self.look.color(tag)), r);
                }
            }
            self.space_as_wpf(line, layout);
            text.measure();
            let found = line_metrics(&text.layout);
            let (mut at, mut top) = (0, 0.0);
            let rows = found
                .iter()
                .map(|m| {
                    let row = Row { range: at..at + m.length as usize, top, height: m.height };
                    (at, top) = (row.range.end, top + m.height);
                    row
                })
                .collect();
            Laid { text, rows }
        }
    }

    /// WPF takes neighbors of one font file for one font: where regular and bold are in the same file (Segoe UI
    /// Variable), all of them are spaced like the first in the row, until a tab, a slant or another font's character.
    fn space_as_wpf(&self, line: &Line, layout: &IDWriteTextLayout) {
        let mut styles = vec![(false, false); line.text.len()];
        for (range, s) in line.pieces() {
            styles[range].fill((s.bold, s.italic));
        }
        if styles.iter().all(|s| s.0) || !styles.iter().any(|s| s.0) {
            return;
        }
        let Some(extra) = font(self.look.text.fonts).bold_extra(&line.text) else { return };
        let Ok(layout) = layout.cast::<IDWriteTextLayout1>() else { return };
        let mut row = 0;
        while row < styles.len() {
            let mut first: Option<(bool, bool)> = None;
            for i in row..styles.len() {
                let (bold, italic) = styles[i];
                let Some(extra) = extra[i].filter(|_| line.text[i] != b'\t' as u16) else {
                    first = None;
                    continue;
                };
                let as_bold = first.filter(|f| f.1 == italic).unwrap_or((bold, italic));
                first = Some(as_bold);
                let more = match (bold, as_bold.0) {
                    (true, false) => -extra,
                    (false, true) => extra,
                    _ => 0.0,
                };
                let _ = unsafe { layout.SetCharacterSpacing(0.0, more * self.look.text.size, 0.0, text_range(i..i + 1)) };
            }
            let mut ends = line_metrics(&layout).into_iter().scan(0, |end, m| {
                *end += m.length as usize;
                Some(*end)
            });
            row = ends.find(|end| *end > row).unwrap_or(usize::MAX);
        }
    }

    /// A line's layout, made again if it was let go.
    pub fn laid<'a>(&self, doc: &'a mut Document, line: usize) -> Option<&'a Laid> {
        let width = self.area(doc.line(line));
        let l = doc.line_mut(line);
        if l.embed.is_none() && l.cache.laid.is_none() {
            l.cache.laid = Some(self.lay_text(l, width));
        }
        l.cache.laid.as_ref()
    }

    /// Lets the layouts of lines outside go (a long note would otherwise hold thousands).
    pub fn trim(&self, doc: &mut Document, seen: Range<usize>) {
        for i in 0..doc.lines().len() {
            if !seen.contains(&i) && doc.line(i).cache.laid.is_some() {
                doc.line_mut(i).cache.laid = None;
            }
        }
    }

    /// The lines that show between two heights of the text.
    pub fn lines_between(&self, top: f32, bottom: f32) -> Range<usize> {
        let count = self.tops.len().saturating_sub(1);
        let first = self.tops.partition_point(|t| *t <= top).saturating_sub(1).min(count.saturating_sub(1));
        let last = self.tops.partition_point(|t| *t < bottom).min(count);
        first..last.max(first + 1).min(count)
    }

    /// An attachment's box, from the top left corner of the text.
    pub fn embed_box(&self, doc: &Document, line: usize) -> Option<Rect> {
        let l = doc.line(line);
        let size = l.embed.as_ref()?.borrow().size_selected(self.embed_width, self.scale, self.look.text, l.cache.selected);
        Some(Rect::new(self.indent(l), self.tops[line] + 3.0, size.w, size.h))
    }

    /// The row of its line a place is in. `behind`: at a row's end rather than the start of the next.
    fn row(laid: &Laid, at: usize, behind: bool) -> usize {
        let i = laid.rows.partition_point(|r| r.range.end <= at).min(laid.rows.len() - 1);
        if behind && i > 0 && laid.rows[i].range.start == at { i - 1 } else { i }
    }

    /// Where the caret stands: as tall as the font, on the row's baseline.
    pub fn caret(&self, doc: &mut Document, p: Pos, behind: bool) -> Rect {
        let top = self.tops[p.line];
        let f = font(self.look.text.fonts);
        let natural = f.natural(self.look.text.size);
        if let Some(b) = self.embed_box(doc, p.line) {
            return Rect::new(if p.at == 0 { b.x } else { b.right() }, b.bottom() + 3.0 - natural, 0.0, natural);
        }
        let indent = self.indent(doc.line(p.line));
        let len = doc.line(p.line).len();
        let laid = self.laid(doc, p.line).expect("a line of text");
        let row = &laid.rows[Self::row(laid, p.at, behind)];
        // Measured from the character before at the end of a row, else from the one after.
        let after = p.at > 0 && (p.at == len || p.at == row.range.end);
        let (mut x, mut y, mut m) = (0.0, 0.0, DWRITE_HIT_TEST_METRICS::default());
        let _ = unsafe { laid.text.layout.HitTestTextPosition(p.at as u32 - after as u32, after, &mut x, &mut y, &mut m) };
        let lift = (row.height - natural) * f.ascent / f.spacing;
        Rect::new(indent + x, top + row.top + lift, 0.0, natural)
    }

    /// The place nearest to a point of the text, and whether it is the end of a row that goes on.
    pub fn hit(&self, doc: &mut Document, at: Point) -> (Pos, bool) {
        let line = self.lines_between(at.y, at.y).start;
        if let Some(b) = self.embed_box(doc, line) {
            return (Pos::new(line, (at.x > b.center().x) as usize), false);
        }
        let x = at.x - self.indent(doc.line(line));
        let y = at.y - self.tops[line];
        self.hit_row(doc, line, None, x, y)
    }

    fn hit_row(&self, doc: &mut Document, line: usize, row: Option<usize>, x: f32, y: f32) -> (Pos, bool) {
        let laid = self.laid(doc, line).expect("a line of text");
        let i = row.unwrap_or_else(|| laid.rows.partition_point(|r| r.top + r.height <= y).min(laid.rows.len() - 1));
        let row = &laid.rows[i];
        let (mut trailing, mut inside, mut m) = (BOOL(0), BOOL(0), DWRITE_HIT_TEST_METRICS::default());
        let _ = unsafe { laid.text.layout.HitTestPoint(x, row.top + row.height / 2.0, &mut trailing, &mut inside, &mut m) };
        let mut at = m.textPosition as usize + if trailing.as_bool() { m.length as usize } else { 0 };
        at = at.clamp(row.range.start, row.range.end);
        let behind = at == row.range.end && i + 1 < laid.rows.len();
        let text = &doc.line(line).text;
        while !super::words::is_stop(text, at) {
            at -= 1;
        }
        (Pos::new(line, at), behind)
    }

    /// The same distance across in the row above or below; None at the first or last row.
    pub fn row_beside(&self, doc: &mut Document, p: Pos, behind: bool, x: f32, down: bool) -> Option<(Pos, bool)> {
        if doc.line(p.line).embed.is_none() {
            let laid = self.laid(doc, p.line).expect("a line of text");
            let (row, count) = (Self::row(laid, p.at, behind), laid.rows.len());
            if if down { row + 1 < count } else { row > 0 } {
                let x = x - self.indent(doc.line(p.line));
                return Some(self.hit_row(doc, p.line, Some(if down { row + 1 } else { row - 1 }), x, 0.0));
            }
        }
        let line = if down { p.line + 1 } else { p.line.checked_sub(1)? };
        if line >= doc.lines().len() {
            return None;
        }
        if let Some(b) = self.embed_box(doc, line) {
            return Some((Pos::new(line, (x > b.center().x) as usize), false));
        }
        let last = self.laid(doc, line).expect("a line of text").rows.len() - 1;
        let x = x - self.indent(doc.line(line));
        Some(self.hit_row(doc, line, Some(if down { 0 } else { last }), x, 0.0))
    }

    /// The part of its line that the row of a place holds.
    pub fn row_range(&self, doc: &mut Document, p: Pos, behind: bool) -> (Range<usize>, bool) {
        match self.laid(doc, p.line) {
            Some(laid) => {
                let i = Self::row(laid, p.at, behind);
                (laid.rows[i].range.clone(), i + 1 < laid.rows.len())
            }
            None => (0..1, false),
        }
    }

    /// The boxes a part of a line covers: whole rows tall. With `and_break` the end of the line is marked too.
    pub fn boxes(&self, doc: &mut Document, line: usize, range: Range<usize>, and_break: bool) -> Vec<Rect> {
        let (top, indent) = (self.tops[line], self.indent(doc.line(line)));
        let len = doc.line(line).len();
        let mark = self.look.text.size / 2.0; // how wide a selected line break looks
        if let Some(b) = self.embed_box(doc, line) {
            let (from, to) = (if range.start == 0 { b.x } else { b.right() }, b.right() + if and_break { mark } else { 0.0 });
            return if range.is_empty() && !and_break { vec![] } else { vec![Rect::new(from, top, to - from, doc.line(line).cache.height)] };
        }
        let Some(laid) = self.laid(doc, line) else { return vec![] };
        let across = |at: usize, after: bool| {
            let (mut x, mut y, mut m) = (0.0, 0.0, DWRITE_HIT_TEST_METRICS::default());
            let _ = unsafe { laid.text.layout.HitTestTextPosition(at as u32 - after as u32, after, &mut x, &mut y, &mut m) };
            x
        };
        let mut boxes = vec![];
        for row in &laid.rows {
            let (from, to) = (range.start.max(row.range.start), range.end.min(row.range.end));
            let breaks = and_break && row.range.end == len && range.end == len;
            if from > to || (from == to && !breaks) {
                continue;
            }
            let left = if from == len && len > 0 { across(from, true) } else { across(from, false) };
            let right = if to > from { across(to, true) } else { left };
                        boxes.push(Rect::new(indent + left.min(right), top + row.top, (right - left).abs() + if breaks { mark } else { 0.0 }, row.height));
        }
        boxes
    }

    /// The lines through struck text and ticked items of a line, with their colors, each standing on the
    /// baseline: draw it `strike` em higher. DirectWrite would put them half their thickness lower than WPF.
    pub fn strikes(&self, doc: &mut Document, line: usize) -> Vec<(Rect, Color)> {
        let l = doc.line(line);
        let done = l.done_part().unwrap_or(0..0);
        let mut struck = vec![];
        for (r, s) in l.pieces() {
            let color = s.color.map_or(self.look.ink, |tag| self.look.color(tag));
            let r = if s.strike { r } else { r.start.max(done.start)..r.end.min(done.end) };
            if r.start < r.end {
                struck.push((r, color));
            }
        }
        let thick = font(self.look.text.fonts).strike.1 * self.look.text.size;
        let mut lines = vec![];
        for (range, color) in struck {
            for b in self.boxes(doc, line, range, false) {
                lines.push((Rect::new(b.x, b.y + self.baseline(b.h), b.w, thick), color));
            }
        }
        lines
    }

    /// Where the text of a line is drawn.
    pub fn origin(&self, doc: &Document, line: usize) -> Point {
        Point::new(self.indent(doc.line(line)), self.tops[line])
    }

    /// The widest line, for scrolling sideways.
    pub fn widest(&self, doc: &Document) -> f32 {
        doc.lines().iter().map(|l| l.cache.single.unwrap_or(0.0) + self.indent(l) + self.look.inset).fold(0.0, f32::max)
    }

    /// From the top of a row to its baseline.
    pub fn baseline(&self, row_height: f32) -> f32 {
        let f = font(self.look.text.fonts);
        row_height * f.ascent / f.spacing
    }
}

fn selected_picture(doc: &Document, line: usize) -> bool {
    let sel = doc.sel;
    sel.start() <= Pos::new(line, 0) && sel.end() >= Pos::new(line, 1)
        && doc.line(line).embed().is_some_and(|e| e.borrow().is_picture())
}
