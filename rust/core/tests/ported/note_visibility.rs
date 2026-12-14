use crate::facade::Folder;
use opennote_core::note_visibility::*;
use opennote_core::*;

#[test]
fn master_shortcut_hides_only_when_every_note_is_showing() {
    assert!(should_hide_all(&[true, true, true]));
    assert!(!should_hide_all(&[false, false, false])); // all hidden: show
    assert!(!should_hide_all(&[true, false, false])); // only a selection showing: show the rest
    assert!(!should_hide_all(&[])); // no notes: nothing to hide
}

#[test]
fn saved_shortcut_picks_first_then_shows_selection_then_hides() {
    let [a, b, c] = [Guid::new(), Guid::new(), Guid::new()];
    let action =
        |showing: &[Guid], saved: &[Guid]| for_focus_shortcut(&showing.iter().copied().collect(), &saved.iter().copied().collect());
    assert_eq!(action(&[a, b, c], &[]), FocusAction::Pick);
    assert_eq!(action(&[a, b, c], &[a]), FocusAction::ShowSet); // everything showing: narrow down
    assert_eq!(action(&[], &[a, b]), FocusAction::ShowSet); // all hidden: bring the selection back
    assert_eq!(action(&[a, b], &[a, b]), FocusAction::HideAll); // exactly the selection showing
}

#[test]
fn saved_selection_is_stored_once_and_survives_reload() {
    let dir = Folder::new();
    let mut store = NoteStore::new(&dir.0);
    let focus_set = vec![Guid::new(), Guid::new()];
    store.save(&StoreData { focus_set: focus_set.clone(), ..Default::default() }).unwrap();
    assert_eq!(store.load().unwrap().focus_set, focus_set);

    std::fs::write(store.file_path(), r#"{ "version": 1, "notes": [] }"#).unwrap(); // files from before this feature
    assert!(store.load().unwrap().focus_set.is_empty());
}
