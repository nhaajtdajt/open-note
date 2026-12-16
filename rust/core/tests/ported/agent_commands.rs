use crate::facade::{FakeHost, Folder};
use opennote_core::*;

const PNG: &str = "images/0123456789abcdef0123456789abcdef.png";

fn host(notes: Vec<Note>) -> FakeHost {
    FakeHost {
        notes,
        settings: AppSettings { native_language: "vi".into(), ..Default::default() },
        pictures: Some(PNG.into()),
        saved: vec![],
    }
}

fn with_notes() -> FakeHost {
    let now = DateTime::utc_now();
    let earlier = DateTime { ticks: now.ticks - 2 * 3600 * 10_000_000, ..now };
    let note = |heading: &str, text: &str| Note { heading: heading.into(), text: text.into(), ..Default::default() };
    host(vec![
        Note { modified_utc: earlier, ..note("Đi chợ", "☐ Mua sữa\r\n☐ Mua trứng") },
        Note { is_important: true, ..note("Task abc", "• Hạn **thứ Sáu**") },
        Note { state: NoteState::Archived, ..note("Cũ", "đã xong") },
    ])
}

fn run(host: &mut FakeHost, args: &[&str]) -> (i32, String) {
    let args: Vec<String> = args.iter().map(|a| a.to_string()).collect();
    AgentCommands::run(&args, &std::env::temp_dir().to_string_lossy(), host)
}

fn id(n: &Note) -> String {
    n.id.to_n()[..8].into()
}

#[test]
fn a_cancelled_agent_append_keeps_the_note_after_reading_its_input_file() {
    let mut host = with_notes();
    let old = host.notes[0].text.clone();
    let dir = Folder::new();
    std::fs::write(dir.0.join("input.txt"), "new line").unwrap();
    let args = ["add".into(), id(&host.notes[0]), "--file".into(), "input.txt".into()];
    let cwd = dir.0.to_string_lossy();
    let file = AgentCommands::input_file(&args).unwrap();
    let input = AgentCommands::read_input(&file, &cwd);
    std::fs::remove_file(dir.0.join("input.txt")).unwrap();
    let (code, _) = AgentCommands::run_with_input(&args, &cwd, &mut host, &|| false, Some(input));
    assert_eq!(code, 1);
    assert_eq!(host.notes[0].text, old);
}

#[test]
fn a_prepared_agent_append_uses_the_input_it_already_read() {
    let mut host = with_notes();
    let dir = Folder::new();
    let path = dir.0.join("input.txt");
    let cwd = dir.0.to_string_lossy();
    std::fs::write(&path, "prepared line").unwrap();
    let args = ["add".into(), id(&host.notes[0]), "--file".into(), "input.txt".into()];
    let input = AgentCommands::read_input(&AgentCommands::input_file(&args).unwrap(), &cwd);
    std::fs::remove_file(path).unwrap();
    let (code, output) = AgentCommands::run_with_input(&args, &cwd, &mut host, &|| true, Some(input));
    assert_eq!(code, 0, "{output}");
    assert!(host.notes[0].text.ends_with("prepared line"));
}

#[test]
fn no_arguments_prints_the_guide_with_the_style_and_language() {
    let mut host = with_notes();
    let (code, output) = run(&mut host, &[]);
    assert_eq!(code, 0);
    for part in ["opennote-ai <command>", AgentCommands::DEFAULT_STYLE, "Vietnamese"] {
        assert!(output.contains(part), "{part}");
    }
    host.settings.note_style = "Mỗi ý có giải thích ngắn.".into();
    assert!(run(&mut host, &["help"]).1.contains("Mỗi ý có giải thích ngắn."));
}

#[test]
fn list_shows_not_archived_notes_newest_first() {
    let mut host = with_notes();
    let output = run(&mut host, &["list"]).1;
    let lines: Vec<&str> = output.split('\n').collect();
    assert_eq!(lines.len(), 2);
    assert!(lines[0].starts_with(&format!("{}  \"Task abc\"", id(&host.notes[1]))));
    assert!(lines[0].contains("important"));
    assert!(run(&mut host, &["list", "--archived"]).1.contains("\"Cũ\""));
    assert_eq!(run(&mut host, &["list", "--all"]).1.split('\n').count(), 3);
}

#[test]
fn search_ignores_accents_and_includes_the_archive() {
    let mut host = with_notes();
    assert!(run(&mut host, &["search", "mua", "sua"]).1.contains("\"Đi chợ\""));
    assert!(run(&mut host, &["search", "da xong"]).1.contains("\"Cũ\""));
    assert!(run(&mut host, &["search", "zzz"]).1.contains("No note contains"));
}

#[test]
fn read_by_id_or_title_gives_the_text_with_markup_and_full_picture_paths() {
    let mut host = with_notes();
    host.notes[1].text += &format!("\r\n![image]({PNG})");
    let key = id(&host.notes[1]);
    let by_id = run(&mut host, &["read", &key]);
    assert_eq!(by_id.0, 0);
    assert!(by_id.1.contains("• Hạn **thứ Sáu**"));
    assert!(by_id.1.contains(r"![image](C:\data\images\0123456789abcdef0123456789abcdef.png)"));
    assert_eq!(by_id.1, run(&mut host, &["read", "task ABC"]).1);
    assert_eq!(run(&mut host, &["read", "--all"]).1.matches("=== ").count(), 3);
}

#[test]
fn read_unknown_or_ambiguous_says_what_to_do() {
    let mut host = with_notes();
    host.notes.push(Note { heading: "Task abc".into(), ..Default::default() });
    let (code, output) = run(&mut host, &["read", "Task abc"]);
    assert_eq!(code, 2);
    assert!(output.contains("matches several notes"));
    assert!(run(&mut host, &["read", "nothing"]).1.contains("No note"));
}

#[test]
fn new_turns_markdown_lists_into_note_lines_and_adds_pictures_at_the_end() {
    let mut host = host(vec![]);
    let dir = Folder::new();
    let picture = dir.0.join("agent-test.png");
    std::fs::write(&picture, [1, 2, 3]).unwrap();
    let picture = picture.to_string_lossy().into_owned();
    let args =
        ["new", "--title", "Kế hoạch", "--text", "- [ ] Gửi CV\n- [x] Ôn bài\n- Họp 9h", "--image", &picture, "--color", "index card"];
    let (code, output) = run(&mut host, &args);
    assert_eq!(code, 0);
    assert!(output.contains("Created note"));
    let [note] = &host.notes[..] else { panic!() };
    assert_eq!(note.heading, "Kế hoạch");
    assert_eq!(note.color, palette::COLORS.iter().find(|c| c.name == "Index card").unwrap().hex);
    let lines: Vec<&str> = note.text.split("\r\n").collect();
    assert_eq!(lines[..3], ["☐ Gửi CV", "☑ Ôn bài", "• Họp 9h"]);
    assert!(image_store::image_line(lines[3]).is_some());
    assert_eq!(host.saved, [picture]);
}

#[test]
fn new_rejects_bad_input_without_creating_a_note() {
    let mut host = host(vec![]);
    for args in [
        &["new"][..],
        &["new", "--title", "x", "--image", "missing.png"],
        &["new", "--title", "x", "--color", "neon"],
        &["new", "--title"],
        &["new", "--title", "x", "--bogus"],
    ] {
        assert_eq!(run(&mut host, args).0, 2, "{args:?}");
    }
    assert!(host.notes.is_empty() && host.saved.is_empty());
}

#[test]
fn add_appends_to_a_note_but_never_to_a_locked_one() {
    let mut host = with_notes();
    let key = id(&host.notes[0]);
    assert_eq!(run(&mut host, &["add", &key, "--text", "- [ ] Mua bánh"]).0, 0);
    assert!(host.notes[0].text.ends_with("\r\n☐ Mua bánh"));

    host.notes[0].is_locked = true;
    let (code, output) = run(&mut host, &["add", &key, "--text", "x"]);
    assert_eq!(code, 2);
    assert!(output.contains("locked"));
    assert!(!host.notes[0].text.contains('x'));
}

#[test]
fn style_shows_sets_and_clears() {
    let mut host = host(vec![]);
    assert_eq!(run(&mut host, &["style"]).1, AgentCommands::DEFAULT_STYLE);
    assert_eq!(run(&mut host, &["style", "--set", "Ngắn gọn.\r\nCó giải thích sau dấu —."]).0, 0);
    assert_eq!(host.settings.note_style, "Ngắn gọn.\nCó giải thích sau dấu —.");
    assert_eq!(run(&mut host, &["style"]).1, host.settings.note_style);
    run(&mut host, &["style", "--clear"]);
    assert_eq!(host.settings.note_style, "");
    assert_eq!(run(&mut host, &["style", "--set", &"x".repeat(5000)]).0, 2);
}

#[test]
fn turned_off_only_the_guide_works_and_it_says_how_to_turn_it_on() {
    let mut host = with_notes();
    host.settings.allow_agents = false;
    let (code, output) = run(&mut host, &["list"]);
    assert_eq!(code, 3);
    assert!(output.contains("turned off"));
    assert_eq!(run(&mut host, &["new", "--title", "x"]).0, 3);
    assert!(run(&mut host, &[]).1.contains("turned off"));
    assert_eq!(host.notes.len(), 3);
}

#[test]
fn titles_are_shown_as_typed_even_with_asterisks() {
    let mut host = host(vec![Note { heading: "5*3*2 math".into(), ..Default::default() }]);
    assert!(run(&mut host, &["list"]).1.contains("\"5*3*2 math\""));
    assert_eq!(run(&mut host, &["read", "5*3*2 math"]).0, 0);
}

#[test]
fn new_refuses_a_huge_file_before_reading_it() {
    let mut host = host(vec![]);
    let dir = Folder::new();
    let big = dir.0.join("agent-big.txt");
    std::fs::write(&big, "a".repeat(400_000)).unwrap();
    let (code, output) = run(&mut host, &["new", "--title", "x", "--file", &big.to_string_lossy()]);
    assert_eq!(code, 2);
    assert!(output.contains("too big"));
    assert!(host.notes.is_empty());
}

#[test]
fn unknown_command_points_to_the_guide() {
    let (code, output) = run(&mut with_notes(), &["delete", "abc"]);
    assert_eq!(code, 2);
    assert!(output.contains("Run opennote-ai"));
}

#[test]
fn normalize_text() {
    for (input, expected) in [
        ("a\nb", "a\r\nb"),
        ("  - [ ] indented", "  ☐ indented"),
        ("* bullet\r\n2*3 stays", "• bullet\r\n2*3 stays"),
        ("**bold** line\n\n", "**bold** line"),
    ] {
        assert_eq!(AgentCommands::normalize_text(input), expected);
    }
}

/// Not in the C# tests: a text file in another encoding, as File.ReadAllText reads it.
#[test]
fn text_files_are_read_in_the_encoding_they_say() {
    let dir = Folder::new();
    let mut host = host(vec![]);
    let text = "Đi chợ 😀";
    let utf16: Vec<u16> = text.encode_utf16().collect();
    let with_mark = |mark: &[u8], bytes: Vec<u8>| [mark, &bytes].concat();
    for (name, bytes) in [
        ("utf8", with_mark(&[0xEF, 0xBB, 0xBF], text.into())),
        ("utf16le", with_mark(&[0xFF, 0xFE], utf16.iter().flat_map(|u| u.to_le_bytes()).collect())),
        ("utf16be", with_mark(&[0xFE, 0xFF], utf16.iter().flat_map(|u| u.to_be_bytes()).collect())),
        ("utf32le", with_mark(&[0xFF, 0xFE, 0, 0], text.chars().flat_map(|c| (c as u32).to_le_bytes()).collect())),
        ("utf32be", with_mark(&[0, 0, 0xFE, 0xFF], text.chars().flat_map(|c| (c as u32).to_be_bytes()).collect())),
    ] {
        let file = dir.0.join(name);
        std::fs::write(&file, bytes).unwrap();
        run(&mut host, &["new", "--title", name, "--file", &file.to_string_lossy()]);
        assert_eq!(host.notes.last().unwrap().text, text, "{name}");
    }
}
