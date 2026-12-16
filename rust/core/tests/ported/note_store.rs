use crate::facade::Folder;
use opennote_core::*;
use std::fs;

fn note(text: &str) -> Note {
    Note { text: text.into(), ..Default::default() }
}

fn with(notes: Vec<Note>) -> StoreData {
    StoreData { notes, ..Default::default() }
}

fn load(dir: &Folder) -> StoreData {
    NoteStore::new(&dir.0).load().unwrap()
}

/// The files set aside as damaged.
fn corrupt(dir: &Folder, extension: &str) -> Vec<String> {
    let names = fs::read_dir(&dir.0).unwrap().map(|f| f.unwrap().file_name().into_string().unwrap());
    names.filter(|n| n.starts_with("notes.corrupt-") && n.ends_with(extension)).collect()
}

#[test]
fn first_load_is_empty_and_marked_first_run() {
    let dir = Folder::new();
    let mut store = NoteStore::new(dir.0.join("new"));
    assert!(store.load().unwrap().notes.is_empty());
    assert!(store.is_first_run);
}

#[test]
fn save_then_load_round_trips_everything() {
    let dir = Folder::new();
    let note = Note {
        color: "#C3E4FF".into(),
        opacity: 0.6,
        font_size: 18.0,
        x: -1500,
        y: 40,
        width: 300,
        height: 280,
        is_locked: true,
        state: NoteState::Archived,
        ..note("Ghi chú tiếng Việt\r\n☐ mua sữa")
    };
    let mut store = NoteStore::new(&dir.0);
    store.save(&with(vec![note.clone()])).unwrap();
    assert_eq!(store.load().unwrap().notes, [note]);
    assert!(!store.is_first_run);
}

#[test]
fn old_notes_migrate_handwriting_flag_and_default_to_mono() {
    let dir = Folder::new();
    let store = NoteStore::new(&dir.0);
    let json = r#"{ "version": 1, "notes": [ { "text": "a", "handwriting": true }, { "text": "b", "handwriting": false } ] }"#;
    fs::write(store.file_path(), json).unwrap();
    let data = load(&dir);
    assert_eq!((data.notes[0].font, data.notes[1].font), (NoteFont::Hand, NoteFont::Mono));
    assert!(data.notes.iter().all(|n| n.heading.is_empty()));
    store.save(&data).unwrap();
    assert!(!fs::read_to_string(store.file_path()).unwrap().contains("handwriting"));
}

#[test]
fn closed_notes_stay_closed_after_reload() {
    let dir = Folder::new();
    let json = r#"{ "version": 1, "notes": [ { "text": "a", "state": "Hidden" }, { "text": "b", "state": "Archived" } ] }"#;
    fs::write(NoteStore::new(&dir.0).file_path(), json).unwrap();
    let notes = load(&dir).notes;
    assert_eq!((notes[0].state, notes[1].state), (NoteState::Hidden, NoteState::Archived));
}

#[test]
fn heading_round_trips_and_is_used_as_title() {
    let dir = Folder::new();
    let saved = Note { heading: "Việc cần làm".into(), ..note("☐ a\r\n☐ b") };
    NoteStore::new(&dir.0).save(&with(vec![saved])).unwrap();
    let [note] = &load(&dir).notes[..] else { panic!() };
    assert_eq!(note.heading, "Việc cần làm");
    assert_eq!(note.title(), "Việc cần làm");
    assert!(note.preview().starts_with("☐ a"));
    assert!(note_search::matches(note, "viec can"));
}

#[test]
fn the_star_is_off_by_default_and_is_remembered() {
    let dir = Folder::new();
    let notes = vec![note("plain"), Note { is_important: true, ..note("matters") }];
    NoteStore::new(&dir.0).save(&with(notes)).unwrap();
    let notes = load(&dir).notes;
    assert!(!Note::default().is_important);
    assert_eq!((notes[0].is_important, notes[1].is_important), (false, true));
}

#[test]
fn the_mark_is_the_star_by_default_and_a_flower_is_remembered() {
    let dir = Folder::new();
    let starred = Note { is_important: true, ..Default::default() };
    NoteStore::new(&dir.0).save(&with(vec![starred.clone(), Note { mark: "clover".into(), ..starred }])).unwrap();
    let notes = load(&dir).notes;
    assert_eq!((notes[0].mark.as_str(), notes[1].mark.as_str()), (note_marks::STAR, "clover"));
    assert!(note_marks::is_flower("clover"));
    assert!(!note_marks::is_flower("tulip")); // a hand-edited unknown mark shows the star
}

#[test]
fn save_keeps_non_ascii_readable_in_file() {
    let dir = Folder::new();
    let store = NoteStore::new(&dir.0);
    store.save(&with(vec![note("Ghi chú")])).unwrap();
    assert!(fs::read_to_string(store.file_path()).unwrap().contains("Ghi chú"));
}

#[test]
fn second_save_keeps_previous_version_as_backup() {
    let dir = Folder::new();
    let store = NoteStore::new(&dir.0);
    store.save(&with(vec![note("v1")])).unwrap();
    store.save(&with(vec![note("v2")])).unwrap();
    assert!(fs::read_to_string(store.file_path()).unwrap().contains("v2"));
    assert!(fs::read_to_string(store.backup_path()).unwrap().contains("v1"));
    assert!(!dir.0.join("notes.json.tmp").exists());
}

#[test]
fn restart_promotes_the_completed_temp_save() {
    let dir = Folder::new();
    let mut store = NoteStore::new(&dir.0);
    store.save(&with(vec![note("before recording")])).unwrap();
    let staged = Folder::new();
    let newer = NoteStore::new(&staged.0);
    newer.save(&with(vec![note("![voice](voice/0123456789abcdef0123456789abcdef.wav)")])).unwrap();
    let temp = dir.0.join("notes.json.tmp");
    fs::write(&temp, fs::read(newer.file_path()).unwrap()).unwrap();
    let later = fs::metadata(store.file_path()).unwrap().modified().unwrap() + std::time::Duration::from_secs(2);
    fs::OpenOptions::new().write(true).open(temp).unwrap().set_modified(later).unwrap();
    let loaded = store.load().unwrap();
    assert_eq!(loaded.notes[0].text, "![voice](voice/0123456789abcdef0123456789abcdef.wav)");
    assert!(fs::read_to_string(store.backup_path()).unwrap().contains("before recording"));
}

#[test]
fn duplicate_note_ids_are_repaired_without_dropping_records() {
    let dir = Folder::new();
    let store = NoteStore::new(&dir.0);
    let first = note("first");
    let second = Note { id: first.id, ..note("second") };
    store.save(&with(vec![first.clone(), second])).unwrap();
    let data = load(&dir);
    assert_eq!(data.notes[0].id, first.id);
    assert_ne!(data.notes[1].id, first.id);
    assert_ne!(&data.notes[1].id.0[..4], &first.id.0[..4]);
    assert_eq!(&data.notes[1].text, "second");
    assert_eq!(load(&dir).notes[1].id, data.notes[1].id);
}

#[test]
fn recovery_refuses_a_future_backup_even_without_a_primary() {
    let dir = Folder::new();
    let store = NoteStore::new(&dir.0);
    let future = br#"{"version":999,"notes":{"format":"changed"}}"#;
    fs::write(store.backup_path(), future).unwrap();
    let temp = dir.0.join("notes.json.tmp");
    fs::write(&temp, br#"{"version":2,"notes":[{"text":"staged"}]}"#).unwrap();
    let later = fs::metadata(store.backup_path()).unwrap().modified().unwrap() + std::time::Duration::from_secs(2);
    fs::OpenOptions::new().write(true).open(&temp).unwrap().set_modified(later).unwrap();
    assert!(NoteStore::new(&dir.0).load().unwrap_err().message.contains("newer Open Note"));
    assert_eq!(fs::read(store.backup_path()).unwrap(), future);
    assert!(temp.exists());
    assert!(!store.file_path().exists());
}

#[test]
fn a_tied_temp_does_not_replace_the_primary() {
    let dir = Folder::new();
    let store = NoteStore::new(&dir.0);
    store.save(&with(vec![note("committed")])).unwrap();
    let modified = fs::metadata(store.file_path()).unwrap().modified().unwrap();
    let temp = dir.0.join("notes.json.tmp");
    let staged = br#"{"version":2,"notes":[{"text":"stale"}]}"#;
    fs::write(&temp, staged).unwrap();
    fs::OpenOptions::new().write(true).open(temp).unwrap().set_modified(modified).unwrap();
    assert_eq!(load(&dir).notes[0].text, "committed");
    let [name] = &corrupt(&dir, ".tmp.json")[..] else { panic!() };
    assert_eq!(fs::read(dir.0.join(name)).unwrap(), staged);
}

#[test]
fn recovery_keeps_the_backup_that_predates_the_primary() {
    let dir = Folder::new();
    let store = NoteStore::new(&dir.0);
    store.save(&with(vec![note("old")])).unwrap();
    store.save(&with(vec![note("committed")])).unwrap();
    let old = fs::read(store.backup_path()).unwrap();
    let temp = dir.0.join("notes.json.tmp");
    fs::write(&temp, br#"{"version":2,"notes":[{"text":"staged"}]}"#).unwrap();
    let later = fs::metadata(store.file_path()).unwrap().modified().unwrap() + std::time::Duration::from_secs(2);
    fs::OpenOptions::new().write(true).open(temp).unwrap().set_modified(later).unwrap();
    assert_eq!(load(&dir).notes[0].text, "staged");
    assert!(fs::read_to_string(store.backup_path()).unwrap().contains("committed"));
    let [name] = &corrupt(&dir, ".bak.json")[..] else { panic!() };
    assert_eq!(fs::read(dir.0.join(name)).unwrap(), old);
}

#[test]
fn recovering_without_a_primary_keeps_the_older_backup_across_restarts() {
    let dir = Folder::new();
    let store = NoteStore::new(&dir.0);
    let old = br#"{"version":2,"notes":[{"text":"backup"}]}"#;
    fs::write(store.backup_path(), old).unwrap();
    let temp = dir.0.join("notes.json.tmp");
    fs::write(&temp, br#"{"version":2,"notes":[{"text":"staged"}]}"#).unwrap();
    let later = fs::metadata(store.backup_path()).unwrap().modified().unwrap() + std::time::Duration::from_secs(2);
    fs::OpenOptions::new().write(true).open(temp).unwrap().set_modified(later).unwrap();
    assert_eq!(load(&dir).notes[0].text, "staged");
    assert_eq!(load(&dir).notes[0].text, "staged");
    store.save(&with(vec![note("edited")])).unwrap();
    let [name] = &corrupt(&dir, ".bak.json")[..] else { panic!() };
    assert_eq!(fs::read(dir.0.join(name)).unwrap(), old);
}

#[test]
fn a_locked_recovery_file_cannot_block_reading_a_healthy_primary() {
    use std::os::windows::fs::OpenOptionsExt;
    for name in ["notes.json.bak", "notes.json.tmp"] {
        let dir = Folder::new();
        let mut store = NoteStore::new(&dir.0);
        store.save(&with(vec![note("committed")])).unwrap();
        let path = dir.0.join(name);
        let staged = br#"{"version":2,"notes":[{"text":"recovery"}]}"#;
        fs::write(&path, staged).unwrap();
        let held = fs::OpenOptions::new().write(true).share_mode(0).open(&path).unwrap();
        assert_eq!(store.load().unwrap().notes[0].text, "committed");
        assert!(store.other_note_files().contains(&None));
        assert!(store.save(&with(vec![note("edited")])).is_err());
        drop(held);
        store.save(&with(vec![note("edited")])).unwrap();
        assert!(store.other_note_files().iter().flatten().any(|s| s.as_bytes() == staged));
    }
}

#[test]
fn future_store_is_preserved_without_downgrading_it() {
    let dir = Folder::new();
    let store = NoteStore::new(&dir.0);
    for original in [
        br#"{"version":999,"notes":[{"text":"hello","futureField":true}]}"#.as_slice(),
        br#"{"version":999,"notes":{"format":"changed"}}"#,
    ] {
        fs::write(store.file_path(), original).unwrap();
        assert!(NoteStore::new(&dir.0).load().is_err());
        assert_eq!(fs::read(store.file_path()).unwrap(), original);
    }
}

#[test]
fn unavailable_recovery_listing_suppresses_cleanup() {
    let dir = Folder::new();
    let store = NoteStore::new(dir.0.join("missing"));
    assert_eq!(store.other_note_files(), [None]);
}

#[test]
fn corrupt_file_falls_back_to_backup_and_sets_corrupt_file_aside() {
    let dir = Folder::new();
    let store = NoteStore::new(&dir.0);
    store.save(&with(vec![note("good")])).unwrap();
    store.save(&with(vec![note("newer")])).unwrap();
    fs::write(store.file_path(), "{ this is not json").unwrap();
    assert_eq!(load(&dir).notes.iter().map(|n| n.text.as_str()).collect::<Vec<_>>(), ["good"]);
    assert_eq!(corrupt(&dir, ".json").len(), 1);
}

#[test]
fn corrupt_file_without_backup_loads_empty_but_keeps_the_file() {
    let dir = Folder::new();
    let mut store = NoteStore::new(&dir.0);
    fs::write(store.file_path(), "garbage").unwrap();
    assert!(store.load().unwrap().notes.is_empty());
    assert!(!store.is_first_run);
    assert_eq!(corrupt(&dir, ".json").len(), 1);
}

#[test]
fn settings_with_nulls_in_lists_load_and_build_the_ai_checker() {
    let dir = Folder::new();
    let json = r#"{ "aiServices": [null, { "baseUrl": "https://x", "models": [null, "m"] }], "geminiApiKeys": [null, "k"], "geminiModels": [null], "defaultOpacity": 1e999, "defaultFontSize": -1e999 }"#;
    fs::write(AppSettings::path_in(&dir.0), json).unwrap();
    let (s, error) = AppSettings::load(&dir.0);
    assert_eq!(error, None);
    assert_eq!(s.ai_services.len(), 1);
    assert_eq!((s.default_opacity, s.default_font_size), (0.9, 14.0));
    assert_eq!(s.ai_services[0].models, ["m"]);
    assert_eq!(s.gemini_api_keys, ["k"]);
    assert_eq!(s.gemini_models, AppSettings::default().gemini_models);
    s.create_ai_corrector(); // used to throw on the null service
}

#[test]
fn settings_that_cant_be_read_keep_ai_agents_out() {
    let dir = Folder::new();
    fs::write(AppSettings::path_in(&dir.0), r#"{ "allowAgents": false, oops }"#).unwrap();
    let (s, error) = AppSettings::load(&dir.0);
    assert!(error.is_some() && s.read_failed && !s.allow_agents);
}

#[test]
fn settings_are_created_with_defaults_and_hand_edits_are_read() {
    let dir = Folder::new();
    let hotkey = |key: &str| format!("{}{key}", AppIdentity::HOTKEY_PREFIX);
    let (created, error) = AppSettings::load(&dir.0);
    assert_eq!(error, None);
    assert_eq!(created.new_note_hotkey, hotkey("N"));
    assert!(AppSettings::path_in(&dir.0).exists());

    fs::write(AppSettings::path_in(&dir.0), r#"{ "newNoteHotkey": "Win+Shift+N" }"#).unwrap();
    let (edited, error) = AppSettings::load(&dir.0);
    assert_eq!(error, None);
    assert_eq!((edited.new_note_hotkey, edited.toggle_all_hotkey), ("Win+Shift+N".into(), hotkey("H")));
}

#[test]
fn broken_settings_fall_back_to_defaults_with_error() {
    let dir = Folder::new();
    fs::write(AppSettings::path_in(&dir.0), "{ nope").unwrap();
    let (settings, error) = AppSettings::load(&dir.0);
    assert!(error.is_some() && settings.read_failed);
    assert_eq!(settings.new_note_hotkey, format!("{}N", AppIdentity::HOTKEY_PREFIX));
}

#[test]
fn only_a_clean_load_allows_cleaning_up_pictures() {
    let dir = Folder::new();
    let mut store = NoteStore::new(&dir.0);
    store.load().unwrap();
    assert!(store.loaded_cleanly); // first run

    store.save(&with(vec![note("old")])).unwrap();
    store.save(&with(vec![note("new")])).unwrap();
    let mut clean = NoteStore::new(&dir.0);
    clean.load().unwrap();
    assert!(clean.loaded_cleanly);

    fs::write(store.file_path(), r#"{ "notes": [ { "text": "x", "font": "FromANewerVersion" } ] }"#).unwrap();
    let mut fallback = NoteStore::new(&dir.0);
    assert_eq!(fallback.load().unwrap().notes[0].text, "old");
    assert!(!fallback.loaded_cleanly); // pictures only "new" used must survive
}

#[test]
fn unreadable_backup_too_is_set_aside_so_later_saves_dont_overwrite_it() {
    let dir = Folder::new();
    let mut store = NoteStore::new(&dir.0);
    fs::write(store.file_path(), "garbage").unwrap();
    fs::write(store.backup_path(), "more garbage").unwrap();
    assert!(store.load().unwrap().notes.is_empty());
    store.save(&StoreData::default()).unwrap();
    store.save(&StoreData::default()).unwrap();
    assert_eq!(corrupt(&dir, "").len(), 2);
    let [name] = &corrupt(&dir, ".bak.json")[..] else { panic!() };
    assert_eq!(fs::read_to_string(dir.0.join(name)).unwrap(), "more garbage");
    // Both, and the backup the second save made, are asked what pictures they use.
    let mut others = store.other_note_files();
    others.sort_by_key(|f| f.as_ref().unwrap().len());
    assert_eq!(others[..2], [Some("garbage".to_string()), Some("more garbage".to_string())]);
    assert_eq!(others.len(), 3);
}

#[test]
fn locked_notes_file_is_not_mistaken_for_damage() {
    use std::os::windows::fs::OpenOptionsExt;
    let dir = Folder::new();
    let store = NoteStore::new(&dir.0);
    store.save(&with(vec![note("a")])).unwrap();
    let path = store.file_path();
    let held = fs::OpenOptions::new().read(true).share_mode(0).open(&path).unwrap();
    let error = NoteStore::new(&dir.0).load().unwrap_err();
    let message = format!("The process cannot access the file '{}' because it is being used by another process.", path.display());
    assert_eq!(error, FileError { unauthorized: false, message });
    drop(held);
    assert!(corrupt(&dir, "").is_empty());
    assert_eq!(load(&dir).notes[0].text, "a");
}

#[test]
fn settings_update_keeps_hand_edits_and_allows_comments_and_trailing_commas() {
    let dir = Folder::new();
    let (mut settings, _) = AppSettings::load(&dir.0);
    let json = "{\r\n  // my own shortcut\r\n  \"newNoteHotkey\": \"Win+Shift+N\",\r\n}";
    fs::write(AppSettings::path_in(&dir.0), json).unwrap();
    assert_eq!(settings.update(&dir.0, |s| s.keep_notes_on_top = false), None);
    let (reloaded, error) = AppSettings::load(&dir.0);
    assert_eq!(error, None);
    assert_eq!(reloaded.new_note_hotkey, "Win+Shift+N"); // not overwritten by the stale copy in memory
    assert!(!reloaded.keep_notes_on_top && !settings.keep_notes_on_top);
}

#[test]
fn files_saved_with_a_byte_order_mark_still_load() {
    let dir = Folder::new();
    let mut store = NoteStore::new(&dir.0);
    fs::write(store.file_path(), "\u{FEFF}{ \"notes\": [ { \"text\": \"Ghi chú\" } ] }").unwrap();
    fs::write(AppSettings::path_in(&dir.0), "\u{FEFF}{ \"newNoteHotkey\": \"Win+Shift+N\" }").unwrap();
    assert_eq!(store.load().unwrap().notes[0].text, "Ghi chú");
    assert!(store.loaded_cleanly);
    let (settings, error) = AppSettings::load(&dir.0);
    assert_eq!((settings.new_note_hotkey.as_str(), error), ("Win+Shift+N", None));
}

#[test]
fn settings_update_never_overwrites_a_broken_file() {
    let dir = Folder::new();
    fs::write(AppSettings::path_in(&dir.0), r#"{ "geminiApiKeys": ["k1"] oops"#).unwrap();
    let (mut settings, _) = AppSettings::load(&dir.0);
    assert!(settings.update(&dir.0, |s| s.auto_start_configured = true).is_some());
    assert!(fs::read_to_string(AppSettings::path_in(&dir.0)).unwrap().contains("\"k1\""));
}

#[test]
fn numbers_too_big_to_write_are_replaced_so_saving_keeps_working() {
    let dir = Folder::new();
    fs::create_dir_all(&dir.0).unwrap();
    fs::write(dir.0.join("notes.json"), r#"{ "version": 2, "notes": [{ "text": "x", "opacity": 1e999, "fontSize": -1e999 }] }"#).unwrap();
    let data = load(&dir);
    assert_eq!((data.notes[0].opacity, data.notes[0].font_size), (0.9, 14.0));
    NoteStore::new(&dir.0).save(&data).unwrap();
    assert_eq!(load(&dir).notes[0].text, "x");
}

#[test]
fn save_replaces_an_existing_file_on_a_long_path() {
    let dir = Folder::new();
    let path = ["a".repeat(100), "b".repeat(100), "c".repeat(100)].iter().fold(dir.0.clone(), |p, name| p.join(name));
    let mut store = NoteStore::new(path);
    store.save(&with(vec![note("first")])).unwrap();
    store.save(&with(vec![note("second")])).unwrap();
    assert_eq!(store.load().unwrap().notes[0].text, "second");
    assert!(fs::read_to_string(store.backup_path()).unwrap().contains("first"));
}

#[test]
fn malformed_settings_literal_does_not_disclose_later_values() {
    let dir = Folder::new();
    let input = r#"{"allowAgents": falze, "geminiApiKeys": ["marker-for-test"]}"#;
    fs::write(AppSettings::path_in(&dir.0), input).unwrap();
    let (settings, message) = AppSettings::load(&dir.0);
    assert!(settings.read_failed);
    let message = message.unwrap();
    assert!(message.contains("allowAgents") && !message.contains("marker-for-test"));
}
