use crate::facade::Folder;
use opennote_core::image_store::line;
use opennote_core::note_file::*;
use opennote_core::{note_marks, FileError, Note, NoteFont};

const PNG: [u8; 11] = [0x89, 0x50, 0x4E, 0x47, 0x0D, 0x0A, 0x1A, 0x0A, 1, 2, 3];
const JPG: [u8; 6] = [0xFF, 0xD8, 0xFF, 0xE0, 9, 9];
const PNG_PATH: &str = "images/0123456789abcdef0123456789abcdef.png";
const JPG_PATH: &str = "images/fedcba9876543210fedcba9876543210.jpg";

fn note(heading: &str, text: &str) -> Note {
    Note { heading: heading.into(), text: text.into(), ..Default::default() }
}

fn must_not_save(_: &[u8], _: &str) -> Result<String, FileError> {
    panic!("must not save")
}

#[test]
fn to_text_has_title_then_plain_text() {
    let text = format!("**milk** and *eggs*\r\n☐ {{red}}bread{{/}}\r\n{}", line(PNG_PATH));
    assert_eq!(to_text(&note("Shopping", &text)), "Shopping\r\n\r\nmilk and eggs\r\n☐ bread\r\n[image]\r\n");
}

#[test]
fn to_text_keeps_the_title_as_typed() {
    // Titles are plain text: their * and { aren't formatting marks.
    assert!(to_text(&note("*important* {red}budget{/}", "x")).starts_with("*important* {red}budget{/}\r\n"));
}

#[test]
fn write_file_replaces_an_earlier_copy_and_leaves_no_temp_file() {
    let dir = Folder::new();
    let path = dir.0.join("note.onote");
    write_file(&path, &[1, 2, 3]).unwrap();
    write_file(&path, &[4, 5]).unwrap();
    assert_eq!(std::fs::read(&path).unwrap(), [4, 5]);
    let names: Vec<_> = std::fs::read_dir(&dir.0).unwrap().map(|f| f.unwrap().file_name()).collect();
    assert_eq!(names, ["note.onote"]);
}

#[test]
fn to_text_without_title_is_just_the_text() {
    assert_eq!(to_text(&note("", "Ghi chú tiếng Việt")), "Ghi chú tiếng Việt\r\n");
}

#[test]
fn to_text_file_is_utf8_without_bom() {
    assert_eq!(to_text_file(&note("", "Việt")), "Việt\r\n".as_bytes());
}

#[test]
fn onote_round_trips_everything_and_stores_pictures_again() {
    let original = Note {
        color: "#C3E4FF".into(),
        opacity: 0.6,
        font_size: 18.0,
        font: NoteFont::Hand,
        spell_check: Some(false),
        is_important: true,
        mark: "daisy".into(),
        width: 420,
        height: 380,
        x: 5,
        y: 6,
        is_locked: true,
        ..note("Trip", &format!("**day 1**\r\n{}\r\n{{blue}}sea{{/}}\r\n{}", line(PNG_PATH), line(JPG_PATH)))
    };
    let file = to_onote(&original, |path| Some(if path == PNG_PATH { PNG.to_vec() } else { JPG.to_vec() })).unwrap();

    let mut saved: Vec<(Vec<u8>, String)> = vec![];
    let copy = from_onote(&file, |bytes, kind| {
        saved.push((bytes.into(), kind.into()));
        Ok(format!("images/{:032}.{kind}", saved.len()))
    })
    .unwrap();

    assert_eq!(saved, [(PNG.to_vec(), "png".to_string()), (JPG.to_vec(), "jpg".to_string())]);
    let lines = (line(&format!("images/{:032}.png", 1)), line(&format!("images/{:032}.jpg", 2)));
    assert_eq!(copy.text, format!("**day 1**\r\n{}\r\n{{blue}}sea{{/}}\r\n{}", lines.0, lines.1));
    // A new note: its own id, placed where it opens, not locked.
    assert_ne!(copy.id, original.id);
    let expected = Note {
        id: copy.id,
        text: copy.text.clone(),
        x: 0,
        y: 0,
        is_locked: false,
        created_utc: copy.created_utc,
        modified_utc: copy.modified_utc,
        ..original
    };
    assert_eq!(copy, expected);
}

#[test]
fn onote_keeps_videos_and_recordings_but_not_other_files_named_like_them() {
    const VOICE: &str = "voice/0123456789abcdef0123456789abcdef.wav";
    const VIDEO: &str = "videos/0123456789abcdef0123456789abcdef.mp4";
    const FAKE: &str = "videos/fedcba9876543210fedcba9876543210.mp4";
    let file = to_onote(&note("", &[VOICE, VIDEO, FAKE].map(line).join("\r\n")), |p| {
        Some(match p {
            VOICE => b"RIFF\0\0\0\0WAVE".to_vec(),
            VIDEO => b"\0\0\0\x18ftypisom".to_vec(),
            _ => b"MZ program".to_vec(),
        })
    });
    let mut saved: Vec<String> = vec![];
    from_onote(&file.unwrap(), |_, kind| {
        saved.push(kind.into());
        Ok(format!("{}/{:032}.{kind}", if kind == "wav" { "voice" } else { "videos" }, saved.len()))
    })
    .unwrap();
    assert_eq!(saved, ["wav", "mp4"]);
}

#[test]
fn onote_missing_picture_is_left_out() {
    let note = note("", &line(PNG_PATH));
    let file = to_onote(&note, |_| None).unwrap();
    assert_eq!(from_onote(&file, must_not_save).unwrap().text, note.text);
}

#[test]
fn from_onote_refuses_other_files() {
    for (file, message) in [
        ("hello", "This isn't an Open Note file."),
        (r#"{"version":1,"text":"x"}"#, "This isn't an Open Note file."),
        (r#"{"format":"Open Note","version":99}"#, "This note was saved by a newer Open Note. Update Open Note to open it."),
    ] {
        assert_eq!(from_onote(file.as_bytes(), must_not_save).unwrap_err().message, message);
    }
}

#[test]
fn from_onote_ignores_unsafe_or_fake_pictures() {
    // A path outside images/, a picture the text doesn't use, and data that isn't a picture.
    let json = format!(
        r#"{{"format":"Open Note","version":1,"text":"![image](../evil.png)\r\n![image]({PNG_PATH})","pictures":{{"../evil.png":"iVBORw0KGgoBAgM=","{JPG_PATH}":"/9j/4AkJ","{PNG_PATH}":"bm90IGEgcG5n"}}}}"#
    );
    let copy = from_onote(json.as_bytes(), must_not_save).unwrap();
    assert_eq!(copy.text, format!("![image](../evil.png)\r\n![image]({PNG_PATH})"));
}

#[test]
fn from_onote_clamps_odd_values() {
    let json = r#"{"format":"Open Note","version":1,"color":"pink","opacity":5,"fontSize":2,"mark":"nope","width":-3}"#;
    let copy = from_onote(json.as_bytes(), must_not_save).unwrap();
    assert_eq!((copy.color.as_str(), copy.opacity, copy.font_size), ("#FFF1A6", 1.0, 9.0));
    assert_eq!((copy.mark.as_str(), copy.width), (note_marks::STAR, 0));
}

#[test]
fn suggested_name_drops_characters_windows_refuses() {
    assert_eq!(suggested_name(&note("a/b:c", "")), "a b c");
    assert_eq!(suggested_name(&note("", "")), "Note");
}

#[test]
fn export_preserves_an_existing_tmp_sibling() {
    let dir = crate::facade::Folder::new();
    let destination = dir.0.join("meeting.onote");
    let sibling = dir.0.join("meeting.onote.tmp");
    std::fs::write(&sibling, b"existing sibling").unwrap();
    opennote_core::note_file::write_file(&destination, b"export").unwrap();
    assert_eq!(std::fs::read(sibling).unwrap(), b"existing sibling");
    assert_eq!(std::fs::read(destination).unwrap(), b"export");
}
