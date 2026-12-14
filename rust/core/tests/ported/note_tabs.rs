use opennote_core::note_tabs::*;
use opennote_core::*;

struct Window {
    data: StoreData,
    ids: [Guid; 4],
}

/// Notes a, b, c (and d), each on its own.
fn window() -> Window {
    let note = |heading: &str| Note { heading: heading.into(), ..Default::default() };
    let notes = vec![
        Note { is_important: true, ..note("a") },
        Note { is_important: true, mark: "daisy".into(), ..note("b") },
        note("c"),
        note("d"),
    ];
    Window { ids: [0, 1, 2, 3].map(|i: usize| notes[i].id), data: StoreData { notes, ..Default::default() } }
}

impl Window {
    fn tabs(&self, id: Guid) -> String {
        tabs(&self.data, id).into_iter().map(|id| self.data.note(id).unwrap().heading.as_str()).collect()
    }
    fn front(&self, id: Guid) -> &str {
        &self.data.note(front(&self.data, id)).unwrap().heading
    }
}

#[test]
fn merge_puts_the_note_after_the_active_tab_and_changes_no_note() {
    let mut w = window();
    let [a, b, c, _] = w.ids;
    let before = w.data.notes.clone();
    merge(&mut w.data, b, a);
    activate(&mut w.data, a);
    merge(&mut w.data, c, b); // dropped on the window, whichever tab is meant
    assert_eq!((w.tabs(a).as_str(), w.front(b)), ("acb", "c"));
    assert_eq!(w.data.notes, before);
    merge(&mut w.data, a, b); // already together
    merge(&mut w.data, a, a);
    assert_eq!(w.tabs(a), "acb");
}

#[test]
fn merge_of_two_groups_keeps_all_tabs_and_the_dragged_one_in_front() {
    let mut w = window();
    let [a, b, c, d] = w.ids;
    merge(&mut w.data, b, a);
    merge(&mut w.data, d, c);
    activate(&mut w.data, c);
    merge(&mut w.data, c, a);
    assert_eq!((w.tabs(a).as_str(), w.front(a)), ("abcd", "c"));
    assert_eq!(w.data.groups.len(), 1);
}

#[test]
fn closed_tab_leaves_the_others_showing_and_comes_back_in_its_place() {
    let mut w = window();
    let [a, b, c, _] = w.ids;
    merge(&mut w.data, b, a);
    merge(&mut w.data, c, b);
    w.data.notes[1].state = NoteState::Hidden;
    assert_eq!(w.tabs(a), "ac");
    activate(&mut w.data, b);
    assert_eq!(w.front(c), "a"); // the active one isn't showing: the first is
    w.data.notes[1].state = NoteState::Visible;
    assert_eq!((w.tabs(c).as_str(), w.front(c)), ("abc", "b"));
}

#[test]
fn detach_and_move() {
    let mut w = window();
    let [a, b, c, _] = w.ids;
    merge(&mut w.data, b, a);
    merge(&mut w.data, c, b);
    move_to(&mut w.data, c, 0);
    assert_eq!(w.tabs(a), "cab");
    move_to(&mut w.data, c, 9);
    assert_eq!(w.tabs(a), "abc");
    detach(&mut w.data, c);
    assert_eq!((w.tabs(a).as_str(), w.front(a), w.tabs(c).as_str()), ("ab", "b", "c"));
    detach(&mut w.data, a);
    assert!(w.data.groups.is_empty()); // one note is no group
    assert_eq!(w.tabs(b), "b");
}

#[test]
fn clean_drops_unknown_and_repeated_notes() {
    let mut w = window();
    let [a, b, c, _] = w.ids;
    let group = |notes: &[Guid]| NoteGroup { notes: notes.into(), active: Guid::default() };
    w.data.groups = vec![group(&[a, Guid::new(), b, a]), group(&[b, c])]; // a null group is dropped when reading the file
    clean(&mut w.data);
    assert_eq!((w.tabs(a).as_str(), w.tabs(c).as_str()), ("ab", "c"));
    assert_eq!(w.data.groups.len(), 1);
}
