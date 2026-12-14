use crate::inline_markup;
use crate::note::Note;
use crate::sys::contains_ignoring_case_and_accents;

/// Case- and accent-insensitive "contains" for every word in the query,
/// so "ghi chu" finds "Ghi chú" and "milk eggs" finds a note mentioning both.
pub fn matches(note: &Note, query: &str) -> bool {
    query.trim().is_empty() || matches_text(&format!("{}\n{}", note.heading, inline_markup::strip(&note.text)), query)
}

pub fn matches_text(text: &str, query: &str) -> bool {
    query.trim().is_empty() || query.split(' ').filter(|w| !w.is_empty()).all(|word| contains_ignoring_case_and_accents(text, word))
}
