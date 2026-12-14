use crate::apply;
use opennote_core::checklist::*;

#[test]
fn toggle_plain_line_becomes_open_item_and_caret_shifts() {
    let text = "first\r\nbuy milk";
    let edit = toggle(text, text.len());
    assert_eq!(apply(text, &edit), "first\r\n☐ buy milk");
    assert_eq!(edit.caret_after, text.len() + 2);
}

#[test]
fn toggle_cycles_open_and_done() {
    let text = "☐ eggs";
    let done = apply(text, &toggle(text, 3));
    assert_eq!(done, "☑ eggs");
    assert_eq!(apply(&done, &toggle(&done, 3)), "☐ eggs");
}

#[test]
fn items_are_the_text_after_each_box_done_ones_marked() {
    assert_eq!(items("☐ eggs\n☑ milk\n• bread\nplain"), [(2, 6, false), (9, 13, true)]);
}

#[test]
fn items_done_text_stops_at_the_line_end() {
    assert_eq!(items("☑ call mom\r\nnext line"), [(2, 10, true)]);
    assert_eq!(items("☑ "), [(2, 2, true)]);
    assert_eq!(items(""), []);
    assert_eq!(items("☑no space is not a box"), []);
}

#[test]
fn is_box_at_only_at_line_start() {
    let text = "a ☐ b\r\n☐ c";
    assert!(!is_box_at(text, 2));
    assert!(is_box_at(text, 7));
    assert!(!is_box_at(text, 8));
    assert!(!is_box_at(text, -1));
}

#[test]
fn enter_on_item_starts_new_item() {
    let edit = continue_on_enter("☑ milk", 6, "\r\n").unwrap();
    assert_eq!(apply("☑ milk", &edit), "☑ milk\r\n☐ ");
    assert_eq!(edit.caret_after, 6 + 4);
}

#[test]
fn enter_on_empty_item_ends_list() {
    let text = "☐ milk\r\n☐ ";
    assert_eq!(apply(text, &continue_on_enter(text, 10, "\r\n").unwrap()), "☐ milk\r\n");
}

#[test]
fn enter_on_plain_line_is_normal() {
    assert_eq!(continue_on_enter("hello", 5, "\r\n"), None);
    assert_eq!(continue_on_enter("☐ x", 1, "\r\n"), None); // caret inside the box prefix
}
