use crate::facade::Folder;
use opennote_core::image_store::*;
use opennote_core::*;

const PATH: &str = "images/0123456789abcdef0123456789abcdef.png";

#[test]
fn image_lines_round_trip_and_only_our_own_paths_are_accepted() {
    assert_eq!(image_line(&line(PATH)), Some(PATH));
    for text in [
        "![image](../../Windows/system32/x.png)",
        "![image](C:/secret.png)",
        "see ![image](images/0123456789abcdef0123456789abcdef.png) inline",
    ] {
        assert_eq!(image_line(text), None, "{text}");
    }
    assert_eq!(ImageStore::new("x").full_path("../notes.json"), None);
}

#[test]
fn note_with_picture_shows_image_placeholder_in_lists() {
    let note = Note { text: format!("Bug screenshot\r\n{}", line(PATH)), ..Default::default() };
    assert_eq!((note.title().as_str(), note.preview().as_str()), ("Bug screenshot", "[image]"));
}

#[test]
fn unreferenced_pictures_are_cleaned_up_referenced_ones_kept() {
    let dir = Folder::new();
    let store = ImageStore::new(&dir.0);
    let (kept, dropped) = (store.save(&[1], "png").unwrap(), store.save(&[1], "png").unwrap());
    assert_eq!(store.delete_unreferenced([format!("hello\r\n{}", line(&kept)).as_str()], &[]), 1);
    assert!(store.full_path(&kept).unwrap().exists());
    assert!(!store.full_path(&dropped).unwrap().exists());
}

#[test]
fn cleanup_keeps_pictures_the_backup_still_uses_and_skips_when_one_cant_be_read() {
    let dir = Folder::new();
    let store = ImageStore::new(&dir.0);
    let (in_backup, unused) = (store.save(&[1], "png").unwrap(), store.save(&[1], "png").unwrap());
    // A backup that can't be read right now: nothing is deleted this time.
    assert_eq!(store.delete_unreferenced([], &[None]), 0);
    assert!(store.full_path(&unused).unwrap().exists());
    // The backup mentions one picture (inside escaped JSON text): only the other one goes.
    let backup = format!(r#"{{"notes":[{{"text":"old\r\n{}"}}]}}"#, line(&in_backup).replace('/', r"\/"));
    assert_eq!(store.delete_unreferenced([], &[Some(backup)]), 1);
    assert!(store.full_path(&in_backup).unwrap().exists());
    assert!(!store.full_path(&unused).unwrap().exists());
}

#[test]
fn videos_and_recordings_are_stored_referenced_and_cleaned_up_like_pictures() {
    for (extension, folder, start, shown) in
        [("mp4", "videos/", "![video](", "[video]"), ("wav", "voice/", "![voice](", "[voice recording]")]
    {
        let dir = Folder::new();
        let store = ImageStore::new(&dir.0);
        let (kept, dropped) = (store.save(&[1, 2, 3], extension).unwrap(), store.save(&[1, 2, 3], extension).unwrap());
        assert!(kept.starts_with(folder));
        assert!(line(&kept).starts_with(start));
        assert_eq!(referenced(&format!("x\r\n{}", line(&kept))).collect::<Vec<_>>(), [&kept]);
        let note = Note { heading: "t".into(), text: line(&kept), ..Default::default() };
        assert_eq!(note.preview(), shown);
        assert_eq!(image_line(&format!("![image]({kept})")), None); // the word must match the folder
        assert_eq!(store.delete_unreferenced([line(&kept).as_str()], &[]), 1);
        assert!(store.full_path(&kept).unwrap().exists());
        assert!(!store.full_path(&dropped).unwrap().exists());
        assert!(store.new_path("exe").is_err());
        assert_eq!(store.full_path(&format!("{folder}../notes.json")), None);
    }
}

/// Not in the C# tests: a read-only file stays, as C#'s File.Delete leaves it (Rust's would delete it).
#[test]
fn cleanup_leaves_read_only_files() {
    let dir = Folder::new();
    let store = ImageStore::new(&dir.0);
    let path = store.full_path(&store.save(&[1], "png").unwrap()).unwrap();
    let mut permissions = path.metadata().unwrap().permissions();
    permissions.set_readonly(true);
    std::fs::set_permissions(&path, permissions).unwrap();
    assert_eq!(store.delete_unreferenced([], &[]), 0);
    assert!(path.exists());
}

#[test]
fn cleanup_only_deletes_generated_attachments() {
    let dir = Folder::new();
    let store = ImageStore::new(&dir.0);
    let unused = store.full_path(&store.save(&[1], "png").unwrap()).unwrap();
    let unrelated = store.folder().join("family.png");
    std::fs::write(&unrelated, b"keep").unwrap();
    assert_eq!(store.delete_unreferenced([], &[]), 1);
    assert!(!unused.exists());
    assert_eq!(std::fs::read(unrelated).unwrap(), b"keep");
}

#[test]
fn cleanup_skips_a_junction_to_another_folder() {
    let dir = Folder::new();
    let sibling = Folder::new();
    let external = sibling.0.join("0123456789abcdef0123456789abcdef.mp4");
    std::fs::write(&external, b"keep").unwrap();
    let junction = dir.0.join("videos");
    assert!(std::process::Command::new("cmd").args(["/C", "mklink", "/J"])
        .arg(&junction).arg(&sibling.0).output().unwrap().status.success());
    let deleted = ImageStore::new(&dir.0).delete_unreferenced([], &[]);
    std::fs::remove_dir(junction).unwrap();
    assert_eq!(deleted, 0);
    assert_eq!(std::fs::read(external).unwrap(), b"keep");
}

#[test]
fn startup_preserves_an_unfinished_voice_capture() {
    let dir = Folder::new();
    let store = ImageStore::new(&dir.0);
    let path = store.full_path(&store.new_path("wav").unwrap()).unwrap();
    let pending = path.with_extension("wav.recording");
    std::fs::write(&pending, b"audio captured before a crash").unwrap();
    assert_eq!(store.delete_unreferenced([], &[]), 0);
    assert!(pending.is_file());
}

#[test]
fn startup_recovers_playable_audio_from_an_interrupted_wav() {
    let dir = Folder::new();
    let store = ImageStore::new(&dir.0);
    let path = store.full_path(&store.new_path("wav").unwrap()).unwrap();
    let pending = path.with_extension("wav.recording");
    let data = [0x16, 0x28, 0xFF, 0x7F];
    std::fs::write(&pending, [opennote_core::wave_file::header(0).as_slice(), &data].concat()).unwrap();
    assert_eq!(store.delete_unreferenced([], &[]), 0);
    assert_eq!(std::fs::read(&path).unwrap(), [opennote_core::wave_file::header(4).as_slice(), &data].concat());
    assert!(!pending.exists());
    assert_eq!(store.delete_unreferenced([], &[]), 0);
}
