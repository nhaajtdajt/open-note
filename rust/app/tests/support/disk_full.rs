use super::*;
use opennote_ui::run;
use std::{cell::Cell, path::PathBuf, time::{Duration, Instant}};

thread_local! {
    static FAILURES: Cell<usize> = const { Cell::new(0) };
}

fn disk_full(store: &NoteStore, _: &StoreData) -> Result<(), FileError> {
    FAILURES.set(FAILURES.get() + 1);
    Err(FileError::new(&std::io::Error::from_raw_os_error(112), &store.directory.join("notes.json.tmp")))
}

fn until(mut done: impl FnMut() -> bool) {
    let deadline = Instant::now() + Duration::from_secs(8);
    loop {
        run::pump();
        if done() {
            return;
        }
        assert!(Instant::now() < deadline, "save retry timed out");
        std::thread::sleep(Duration::from_millis(15));
    }
}

#[test]
#[ignore = "requires OPENNOTE_MOTION_CHECK_DIR and Windows desktop"]
fn disk_full_retries_keeps_edits_and_warns_once_per_streak() {
    let root = PathBuf::from(std::env::var_os("OPENNOTE_MOTION_CHECK_DIR").unwrap());
    assert_eq!(root, PathBuf::from(r"D:\onl-test\stress"));
    let dir = root.join(format!("disk-full-{}", Guid::new().to_n()));
    let note = Note { text: "before".into(), state: NoteState::Hidden, ..Default::default() };
    let id = note.id;
    let store = NoteStore::new(&dir);
    store.save(&StoreData { notes: vec![note], ..Default::default() }).unwrap();
    let saved = std::fs::read(store.file_path()).unwrap();
    run::install(App::scripted(dir.clone()));
    run::with(|a: &mut App| {
        a.notes.save = disk_full;
        a.notes.append_text(id, "edit while full");
    });
    until(|| FAILURES.get() >= 2);
    run::with(|a: &mut App| {
        assert_eq!(a.save_warnings, 1);
        assert_eq!(a.notes.note(id).unwrap().text, "before\r\nedit while full");
        assert_eq!(std::fs::read(store.file_path()).unwrap(), saved);
        a.notes.save = NoteStore::save;
    });
    until(|| std::fs::read(store.file_path()).unwrap() != saved);
    assert_eq!(NoteStore::new(&dir).load().unwrap().note(id).unwrap().text, "before\r\nedit while full");
    run::with(|a: &mut App| {
        a.notes.save = disk_full;
        a.notes.append_text(id, "second failure streak");
    });
    until(|| run::with(|a: &mut App| a.save_warnings) == 2);
    run::with(|a: &mut App| {
        a.notes.save = NoteStore::save;
        a.notes.shutdown();
    });
}
