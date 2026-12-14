use crate::apply;
use opennote_core::checklist::{continue_on_enter, is_box_at, toggle};
use opennote_core::quick_insert::try_expand;
use opennote_core::text::len16;

#[test]
fn slash_shortcuts_expand() {
    for (before, typed, after) in [("/", "-", "• "), ("/", ">", "☐ "), ("todo\r\n/", ">", "todo\r\n☐ "), ("a /", "-", "a • ")] {
        let edit = try_expand(before, before.len(), typed).unwrap();
        assert_eq!(apply(before, &edit), after);
        assert_eq!(edit.caret_after, len16(after));
    }
}

#[test]
fn other_input_is_left_alone() {
    for (before, typed) in [
        ("", "-"),   // nothing before
        ("a", "-"),  // no slash
        ("/", "x"),  // not a shortcut key
        ("//", "-"), // doubled slash stays literal
        ("/", "->"), // pasted text, not a keystroke
    ] {
        assert_eq!(try_expand(before, before.len(), typed), None, "{before} {typed}");
    }
}

#[test]
fn enter_on_bullet_continues_bullets() {
    assert_eq!(apply("• milk", &continue_on_enter("• milk", 6, "\r\n").unwrap()), "• milk\r\n• ");
}

#[test]
fn enter_on_empty_bullet_ends_list() {
    let text = "• milk\r\n• ";
    assert_eq!(apply(text, &continue_on_enter(text, 10, "\r\n").unwrap()), "• milk\r\n");
}

#[test]
fn bullet_is_not_a_clickable_box_but_ctrl_enter_turns_it_into_one() {
    assert!(!is_box_at("• milk", 0));
    assert_eq!(apply("• milk", &toggle("• milk", 3)), "☐ milk");
}
