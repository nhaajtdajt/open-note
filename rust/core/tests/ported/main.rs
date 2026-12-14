//! The xUnit tests of `tests/OpenNote.Tests` that test Core, with the same cases and expected values.

#[path = "../../../oracle/gate/src/facade.rs"]
#[allow(dead_code)]
mod facade;

mod agent_commands;
mod ai_context;
mod ai_corrector;
mod ai_provider;
mod checklist;
mod gemini_key_checker;
mod hotkey_and_search;
mod inline_markup;
mod language;
mod motion;
mod note_file;
mod note_store;
mod note_tabs;
mod note_visibility;
mod pictures;
mod quick_insert;
mod screen_math;
mod size_toggle;
mod wave_file;

/// The text after an edit.
fn apply(text: &str, edit: &opennote_core::TextEdit) -> String {
    use opennote_core::text::byte_at;
    let (start, end) = (byte_at(text, edit.start), byte_at(text, edit.start + edit.length));
    format!("{}{}{}", &text[..start], edit.replacement, &text[end..])
}
