//! `TranslationTests`: apart from the other tests, because one changes the language of the whole process.

use opennote_core::*;
use std::collections::{BTreeSet, HashSet};
use std::path::Path;

/// The phrases written as `before"…"` in a source file, up to the closing quote.
fn phrases(text: &str, before: &str, quote: char) -> Vec<String> {
    let mut found = vec![];
    for (at, _) in text.match_indices(before) {
        let mut phrase = String::new();
        let mut chars = text[at + before.len()..].chars();
        while let Some(c) = chars.next().filter(|&c| c != quote) {
            match (c, if c == '\\' { chars.next() } else { None }) {
                (_, Some('n')) => phrase.push('\n'),
                (_, Some(escaped)) => phrase.push(escaped),
                _ => phrase.push(c),
            }
        }
        found.push(phrase);
    }
    found
}

/// Every phrase the app shows through Ui.T, {v:T '…'} or a menu Item("…").
fn phrases_in(dir: &Path, found: &mut Vec<(String, String)>) {
    for entry in std::fs::read_dir(dir).unwrap().flatten() {
        let (path, name) = (entry.path(), entry.file_name().into_string().unwrap());
        if path.is_dir() {
            if name != "obj" && name != "bin" {
                phrases_in(&path, found);
            }
            continue;
        }
        let quotes: &[(&str, char)] = match path.extension().and_then(|e| e.to_str()) {
            Some("cs") => &[("Ui.T(\"", '"'), (" Item(\"", '"'), ("CommandItem(\"", '"'), ("(Item(\"", '"')],
            Some("xaml") => &[("{v:T '", '\'')],
            _ => continue,
        };
        let text = std::fs::read_to_string(&path).unwrap();
        for (before, quote) in quotes {
            found.extend(phrases(&text, before, *quote).into_iter().map(|p| (name.clone(), p.replace("&quot;", "\""))));
        }
    }
}

#[test]
fn every_phrase_shown_has_a_row() {
    let known: HashSet<&str> = translations::english().collect();
    let mut found = vec![];
    phrases_in(Path::new(concat!(env!("CARGO_MANIFEST_DIR"), "/../../src/OpenNote")), &mut found);
    assert!(found.len() > 100, "only {} phrases found: is the source scan broken?", found.len());
    let missing: BTreeSet<_> = found.iter().filter(|(_, p)| !p.is_empty() && !known.contains(p.as_str())).collect();
    assert!(missing.is_empty(), "No translation for: {missing:#?}");
}

#[test]
fn names_shown_from_data_have_rows() {
    let known: HashSet<&str> = translations::english().collect();
    let names = Language::all().iter().map(|l| l.english_name);
    let names = names.chain(palette::COLORS.iter().map(|c| c.name)).chain(palette::TEXT_COLORS.iter().map(|c| c.name));
    for name in names.chain(note_marks::FLOWERS.iter().map(|f| f.1)).chain([AgentCommands::DEFAULT_STYLE]) {
        assert!(known.contains(name), "{name}");
    }
}

#[test]
fn every_language_has_every_row_with_the_same_blanks() {
    fn blanks(s: &str) -> BTreeSet<&str> {
        s.split('{').skip(1).filter_map(|p| p.split_once('}')).map(|p| p.0).filter(|n| n.parse::<u32>().is_ok()).collect()
    }
    let rows: Vec<&str> = translations::english().collect();
    assert_eq!(rows.iter().collect::<HashSet<_>>().len(), rows.len()); // a phrase listed twice would silently keep one translation
    for english in rows {
        for language in 1..7 {
            let text = translations::find(english, language).unwrap();
            assert!(!text.trim().is_empty(), "{language}: empty for {english}");
            assert_eq!(blanks(english), blanks(text), "{english} -> {text}");
        }
    }
}

#[test]
fn lookup_falls_back_to_english() {
    ui::use_language(Language::find("vi").unwrap());
    assert_eq!(ui::t("New note"), "Tạo note mới");
    assert_eq!(
        ui::t_with("Saved {0} working keys. Check with AI (Ctrl+G) is ready.", &["3"]),
        "Đã lưu 3 key dùng được. Kiểm tra bằng AI (Ctrl+G) đã sẵn sàng."
    );
    assert_eq!(ui::t("a phrase nobody translated"), "a phrase nobody translated");
    ui::use_language(Language::english());
}
