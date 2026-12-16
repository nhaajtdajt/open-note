//! Asks the port everything the C# app's Core was asked (`oracle record`) and compares the answers.
//! Another recording can be given in OPENNOTE_CASES.

#[path = "../../oracle/gate/src/facade.rs"]
mod facade;

use facade::*;
use opennote_core::json::Node;
use opennote_core::DateTime;
use std::collections::BTreeMap;

fn text(node: &Node) -> String {
    let Node::Str(Some(text)) = node else { panic!("not a text: {node:?}") };
    text.clone()
}

fn number(node: &Node) -> f64 {
    let Node::Number(n) = node else { panic!("not a number: {node:?}") };
    *n
}

fn list<T>(node: &Node, item: impl Fn(&Node) -> T) -> Vec<T> {
    let Node::Array(items) = node else { panic!("not a list: {node:?}") };
    items.iter().map(item).collect()
}

fn ask(name: &str, args: &[Node]) -> Node {
    let int = |node: &Node| number(node) as i32;
    let t = |i: usize| text(&args[i]);
    let n = |i: usize| int(&args[i]);
    let d = |i: usize| number(&args[i]);
    let is = |i: usize| args[i] == Node::Bool(true);
    let (ts, ns, ds) = (|i: usize| list(&args[i], text), |i: usize| list(&args[i], int), |i: usize| list(&args[i], number));
    let answer = match name {
        "MarkupParse" => markup_parse(&t(0)),
        "MarkupWrite" => markup_write(&ts(0), &ns(1)),
        "MarkupRewrite" => markup_rewrite(&t(0)),
        "MarkupStrip" => markup_strip(&t(0)),
        "MarkupFromVersion1" => markup_from_version1(&t(0)),
        "ChecklistToggle" => checklist_toggle(&t(0), n(1)),
        "ChecklistEnter" => checklist_enter(&t(0), n(1)),
        "ChecklistIsBoxAt" => return Node::Bool(checklist_is_box_at(&t(0), n(1))),
        "ChecklistItems" => checklist_items(&t(0)),
        "QuickInsertExpand" => quick_insert_expand(&t(0), n(1), &t(2)),
        "LooksVietnamese" => return Node::Bool(looks_vietnamese(&t(0))),
        "LanguageOf" => language_of(&t(0), &t(1), &t(2)),
        "LanguageGuess" => language_guess(&t(0), &t(1)),
        "UiText" => ui_text(&t(0), &t(1), &ts(2)),
        "Hotkey" => hotkey(&t(0)),
        "SearchMatches" => return Node::Bool(search_matches(&t(0), &t(1))),
        "PaletteOf" => palette_of(&t(0)),
        "PaletteMix" => palette_mix(n(0), n(1), d(2)),
        "ImageLine" => image_line(&t(0)),
        "ImageFullPath" => image_full_path(&t(0)),
        "IsFlower" => return Node::Bool(is_flower(&t(0))),
        "SizeNext" => size_next(n(0), n(1), n(2), n(3)),
        "OnScreen" => on_screen(&ns(0), &ns(1), n(2), n(3)),
        "ThrowSpeed" => throw_speed(&ds(0), d(1)),
        "ShakeTurns" => shake_turns(&ds(0), d(1)),
        "FlightPath" => flight_path(&ds(0), &ds(1)),
        "WaveHeaders" => wave_headers(&ns(0)),
        "Waveform" => waveform(&ns(0), n(1)),
        "NotesFile" => notes_file(&t(0)),
        "NoteTexts" => note_texts(&t(0)),
        "SettingsFile" => settings_file(&t(0)),
        "OnoteWrite" => onote_write(&t(0), &ns(1)),
        "OnoteRead" => onote_read(&t(0)),
        "DateText" => date_text(&t(0)),
        "TabsAfter" => tabs_after(&ns(0)),
        "AiContextOf" => ai_context_of(&t(0), &t(1)),
        "AiMessage" => ai_message(&t(0), &t(1)),
        "AiInstructions" => ai_instructions(&t(0), &t(1)),
        "AiExtract" => ai_extract(&t(0)),
        "AiVerdict" => ai_verdict(&t(0)),
        "AiParse" => ai_parse(is(0), &t(1)),
        "AiCorrect" => ai_correct(&ts(0), &ts(1), &t(2), &ns(3), &t(4)),
        "GeminiKeys" => return Node::Array(gemini_keys(&t(0)).into_iter().map(|k| Node::Str(Some(k))).collect()),
        "GeminiMask" => gemini_mask(&t(0)),
        "AgentText" => agent_text(&t(0)),
        "AgentRun" => agent_run(&t(0), &ts(1), &t(2), is(3)),
        _ => panic!("no function {name}"),
    };
    Node::Str(Some(answer))
}

fn expected_answer(name: &str, args: &[Node], recorded: &Node) -> Node {
    if matches!(name, "NotesFile" | "NoteTexts" | "OnoteWrite" | "AgentRun") {
        let json = text(&args[0]);
        if let Ok(Node::Object(fields)) = Node::parse(json.trim_start_matches('\u{feff}')) {
            if fields.iter().rev().find(|(key, _)| key == "version")
                .is_some_and(|(_, value)| matches!(value, Node::Number(v) if *v > f64::from(opennote_core::StoreData::CURRENT_VERSION))) {
                return Node::Str(Some("damaged".into())); // Rust protects stores written by a newer version.
            }
        }
    }
    if name == "SettingsFile" {
        if let Node::Str(Some(recorded)) = recorded {
            if let Some((_, details)) = recorded.strip_prefix("settings.json could not be read ('")
                .and_then(|error| error.rsplit_once("' is an invalid JSON literal. Expected the literal ")) {
                return Node::Str(Some(format!("settings.json could not be read (Invalid JSON literal. Expected the literal {details}")));
            }
        }
    }
    // The answers were recorded from the C# Lab build (Ctrl+Alt+Shift+...); the shipped app uses Ctrl+Alt+...
    if let Node::Str(Some(text)) = recorded {
        return Node::Str(Some(text.replace("Ctrl+Alt+Shift+", opennote_core::AppIdentity::HOTKEY_PREFIX)));
    }
    recorded.clone()
}

#[test]
fn the_port_answers_what_the_csharp_app_answered() {
    let file = std::env::var("OPENNOTE_CASES").unwrap_or(concat!(env!("CARGO_MANIFEST_DIR"), "/../oracle/cases.jsonl").into());
    let recorded = std::fs::read_to_string(file).unwrap();
    let (header, cases) = recorded.split_once('\n').unwrap();
    let Ok(Node::Object(header)) = Node::parse(header) else { panic!("{header}") };
    let utc = DateTime::parse_iso("2026-11-07T00:00:00Z").unwrap();
    let here = (utc.to_local_time().ticks - utc.ticks) / 600_000_000;
    let same_zone = number(&header[0].1) == here as f64;

    let mut count: BTreeMap<String, usize> = BTreeMap::new();
    let mut wrong = vec![];
    for line in cases.lines() {
        let Ok(Node::Object(case)) = Node::parse(line) else { panic!("{line}") };
        let [(_, name), (_, Node::Array(args)), (_, expected)] = &case[..] else { panic!("{line}") };
        let name = text(name);
        if !same_zone && matches!(name.as_str(), "DateText" | "NotesFile" | "AgentRun") {
            continue; // recorded on a PC in another time zone
        }
        let answer = ask(&name, args);
        if answer != expected_answer(&name, args, expected) {
            wrong.push(format!("{line}\n  port: {answer:?}"));
        }
        *count.entry(name).or_default() += 1;
    }
    println!("{} cases: {count:?}", count.values().sum::<usize>());
    assert!(wrong.is_empty(), "{} answers differ:\n{}", wrong.len(), wrong[..wrong.len().min(30)].join("\n"));
}
