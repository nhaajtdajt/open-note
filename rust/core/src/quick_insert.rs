//! Notion-style typing shortcuts: type "/" then a key and the pair turns into a symbol.
//! "/-" → bullet, "/>" → checkbox.

use crate::checklist::{TextEdit, BULLET, OPEN};
use crate::text::{byte_at, len16};

pub const SHORTCUTS: [(char, char); 2] = [('-', BULLET), ('>', OPEN)];

/// The edit to apply when `typed` is about to be typed at `caret` (UTF-16), or None.
pub fn try_expand(text: &str, caret: usize, typed: &str) -> Option<TextEdit> {
    let before = &text[..byte_at(text, caret)];
    // "//-" stays literal, so paths and URLs with "/-" can still be typed after a second slash.
    if len16(before) != caret || !before.ends_with('/') || before.ends_with("//") {
        return None;
    }
    let mut typed = typed.chars();
    let key = typed.next().filter(|_| typed.next().is_none())?;
    let (_, symbol) = SHORTCUTS.iter().find(|s| s.0 == key)?;
    Some(TextEdit { start: caret - 1, length: 1, replacement: format!("{symbol} "), caret_after: caret + 1 })
}
