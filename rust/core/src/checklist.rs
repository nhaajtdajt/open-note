//! Lightweight lists inside plain text: a line starting with "☐ " is an open item, "☑ " a
//! done item, "• " a bullet. The note stays plain text, so nothing is lost if the feature changes.
//! Offsets are in UTF-16 code units.

use crate::text::{byte_at, len16};

/// A text replacement to apply to the editor (kept as an edit so undo still works).
#[derive(Debug, Clone, PartialEq)]
pub struct TextEdit {
    pub start: usize,
    pub length: usize,
    pub replacement: String,
    pub caret_after: usize,
}

pub const OPEN: char = '☐';
pub const DONE: char = '☑';
pub const BULLET: char = '•';
const PREFIX_LENGTH: usize = 2; // marker + space

/// Plain line → open item; bullet → open item; open ↔ done.
pub fn toggle(text: &str, caret: usize) -> TextEdit {
    let start = line_start(text, byte_at(text, caret));
    let at = len16(&text[..start]);
    match marker(&text[start..]) {
        Some(m) => TextEdit { start: at, length: 1, replacement: if m == OPEN { DONE } else { OPEN }.into(), caret_after: caret },
        None => TextEdit { start: at, length: 0, replacement: format!("{OPEN} "), caret_after: caret + PREFIX_LENGTH },
    }
}

/// True when `index` is the box character at the start of a checklist line.
pub fn is_box_at(text: &str, index: isize) -> bool {
    let Ok(index) = usize::try_from(index) else { return false };
    let at = byte_at(text, index);
    at < text.len() && len16(&text[..at]) == index && line_start(text, at) == at && matches!(marker(&text[at..]), Some(OPEN | DONE))
}

/// Enter on a list line starts a new item of the same kind (a done item continues as an
/// open one); Enter on an empty item removes the marker, ending the list.
/// Returns None when Enter should behave normally.
pub fn continue_on_enter(text: &str, caret: usize, newline: &str) -> Option<TextEdit> {
    let start = line_start(text, byte_at(text, caret));
    let marker = marker(&text[start..])?;
    let at = len16(&text[..start]);
    if caret < at + PREFIX_LENGTH {
        return None;
    }
    let line = &text[start..line_end(text, start)];
    if line.chars().skip(PREFIX_LENGTH).all(char::is_whitespace) {
        return Some(TextEdit { start: at, length: len16(line), replacement: String::new(), caret_after: at });
    }
    let insert = format!("{newline}{} ", if marker == BULLET { BULLET } else { OPEN });
    Some(TextEdit { start: caret, length: 0, caret_after: caret + len16(&insert), replacement: insert })
}

/// Every checklist item's text, after its "☐ "/"☑ " marker up to the end of its line (start, end),
/// and whether it is done (a done item is shown struck through).
pub fn items(text: &str) -> Vec<(usize, usize, bool)> {
    let mut items = vec![];
    let mut at = 0;
    for line in text.split(['\r', '\n']) {
        let end = at + len16(line);
        if let Some(m @ (OPEN | DONE)) = marker(line) {
            items.push((at + PREFIX_LENGTH, end, m == DONE));
        }
        at = end + 1;
    }
    items
}

fn marker(line: &str) -> Option<char> {
    let mut chars = line.chars();
    let m = chars.next()?;
    (chars.next()? == ' ' && matches!(m, OPEN | DONE | BULLET)).then_some(m)
}

fn line_start(text: &str, at: usize) -> usize {
    text[..at].rfind('\n').map_or(0, |i| i + 1)
}

fn line_end(text: &str, start: usize) -> usize {
    text[start..].find(['\r', '\n']).map_or(text.len(), |i| start + i)
}
