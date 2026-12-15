use super::*;
use crate::note_manager::NewNote;
use crate::views::{attachment_view, note_window as note};
use opennote_core::{image_store, NoteState};
use opennote_ui::gfx::{Pixels, Point};
use opennote_ui::{run, Event};
use std::{fs, thread, time::Duration};

#[path = "handles_probe.rs"]
mod probe;

fn pump_for(ms: u64) {
    let end = Instant::now() + Duration::from_millis(ms);
    while Instant::now() < end {
        run::pump();
        thread::sleep(Duration::from_millis(5));
    }
    run::pump();
}

fn wait_for(mut done: impl FnMut(&mut App) -> bool) {
    let end = Instant::now() + Duration::from_secs(10);
    while !run::with(&mut done) {
        assert!(Instant::now() < end, "timed out waiting for the action");
        pump_for(10);
    }
}

fn create(app: &mut App, text: &str) -> Guid {
    app.notes.create_note(NewNote { text: text.into(), activate: false, ..Default::default() })
}

fn close(win: WinId) {
    assert!(win.exists());
    run::with(|app: &mut App| { app.event(win, &Event::CloseRequested); });
    wait_for(|_| !win.exists());
}

#[test]
#[ignore = "run tools/handles.py to supply isolated data and scripted input"]
fn measure_handles() {
    #[link(name = "kernel32")]
    unsafe extern "system" { fn SetErrorMode(flags: u32) -> u32; }
    #[link(name = "winmm")]
    unsafe extern "system" { fn waveInGetNumDevs() -> u32; }
    unsafe { SetErrorMode(0x8003); }
    assert!(opennote_ui::input::testing());
    let dir = PathBuf::from(std::env::var_os("OPENNOTE_HANDLE_DIR").unwrap());
    assert_eq!(dir.parent().unwrap(), Path::new(r"D:\onl-test\handles"));
    assert!(dir.is_dir() && !dir.join("notes.json").exists());
    let case = std::env::var("OPENNOTE_HANDLE_CASE").unwrap();
    let count: usize = std::env::var("OPENNOTE_HANDLE_COUNT").unwrap().parse().unwrap();
    if case == "recording" && unsafe { waveInGetNumDevs() } != 0 {
        println!("recording skipped: Windows reports a microphone");
        return;
    }
    fs::write(dir.join("settings.json"), r#"{"uiLanguage":"en","noteEffects":false,"keepNotesOnTop":false,
        "aiServices":[{"name":"Offline test","baseUrl":"invalid","apiKey":"fixture","models":["dummy"]}]}"#).unwrap();
    let app = App::scripted(dir.clone());
    let picture = dir.join("insert.png");
    let media = match case.as_str() {
        "video" | "voice" => {
            let (name, ext) = if case == "video" { ("v.mp4", "mp4") } else { ("a.wav", "wav") };
            let relative = app.notes.images.new_path(ext).unwrap();
            let full = app.notes.images.full_path(&relative).unwrap();
            fs::copy(Path::new(env!("CARGO_MANIFEST_DIR")).join("../tools/media").join(name), full).unwrap();
            Some(image_store::line(&relative))
        }
        "picture" => {
            fs::write(&picture, Pixels { w: 8, h: 8, data: vec![255; 256] }.to_png().unwrap()).unwrap();
            None
        }
        _ => None,
    };
    run::install(app);
    let (id, other) = run::with(|app: &mut App| {
        let id = create(app, media.as_deref().unwrap_or("Some words to check."));
        let other = (case == "tabs").then(|| create(app, "Other tab"));
        if case == "note" { app.notes.close_note(id); }
        app.notes.try_save().unwrap();
        (id, other)
    });
    let sample = |i, ms| {
        pump_for(ms);
        println!("{case} {i}: {}", probe::sample(std::process::id()));
    };

    sample(0, 3000);
    for i in 1..=count {
        match case.as_str() {
            "note" => {
                let win = run::with(|app: &mut App| {
                    app.notes.show_note(id);
                    app.notes.window(id).unwrap().win
                });
                run::pump();
                close(win);
                assert_eq!(run::with(|app: &mut App| app.notes.note(id).unwrap().state), NoteState::Hidden);
            }
            "create" => {
                let (id, win) = run::with(|app: &mut App| {
                    let id = create(app, "Temporary note");
                    (id, app.notes.window(id).unwrap().win)
                });
                run::pump();
                run::with(|app: &mut App| {
                    app.notes.archive_note(id);
                    app.notes.delete_forever(id);
                    assert!(app.notes.note(id).is_none());
                });
                assert!(!win.exists());
            }
            "tabs" => {
                let other = other.unwrap();
                run::with(|app: &mut App| {
                    app.notes.merge_notes(id, other);
                    assert_eq!(app.notes.tabs(id), [other, id]);
                });
                run::pump();
                run::with(|app: &mut App| {
                    app.notes.detach_tab(id, None);
                    assert_eq!(app.notes.tabs(id), [id]);
                    assert!(app.notes.window(other).is_some());
                });
            }
            "typing" => {
                let text = format!("Saved edit {i}");
                run::with(|app: &mut App| {
                    note::edit(&mut app.notes, id, |w| {
                        w.editor.select_all();
                        w.editor.type_text(&text);
                    });
                });
                wait_for(|app| app.notes.try_save().is_ok());
                let data = fs::read(dir.join("notes.json")).unwrap();
                let saved: opennote_core::StoreData = opennote_core::json::deserialize(&data, false).unwrap().unwrap();
                assert_eq!(saved.note(id).unwrap().text, text);
            }
            "list" | "help" => {
                let win = run::with(|app: &mut App| {
                    if case == "help" { app.toggle_help(); app.help } else { app.show_notes_list(); app.notes_list }
                });
                run::pump();
                close(win);
            }
            "picture" => {
                run::with(|app: &mut App| note::media::insert_files(&mut app.notes, id, vec![picture.clone()], None));
                wait_for(|app| app.notes.note(id).unwrap().text.contains("![image]"));
                pump_for(40);
                run::with(|app: &mut App| {
                    note::edit(&mut app.notes, id, |w| {
                        w.editor.select_all();
                        w.editor.type_text("Some words to check.");
                    });
                    assert!(!app.notes.note(id).unwrap().text.contains("![image]"));
                });
                wait_for(|app| app.notes.try_save().is_ok());
            }
            "video" | "voice" => {
                let win = run::with(|app: &mut App| {
                    let w = app.notes.window(id).unwrap();
                    let embed = w.editor.attachments().next().unwrap().clone();
                    let size = embed.borrow().size(230.0, 1.0);
                    let x = if case == "video" { size.w / 2.0 } else { 20.0 };
                    assert!(embed.borrow_mut().press(Point::new(x, size.h / 2.0), size));
                    w.win
                });
                wait_for(|_| attachment_view::playing_in(win));
                pump_for(60);
                run::with(|app: &mut App| note::media::stop_media(app.notes.window(id).unwrap()));
                assert!(!attachment_view::playing_in(win));
            }
            "recording" => {
                run::with(|app: &mut App| {
                    note::media::toggle_recording(app, id);
                    assert!(!app.notes.window(id).unwrap().media.recording());
                });
            }
            "ai" => {
                let panel = run::with(|app: &mut App| {
                    assert!(app.ai.is_configured());
                    note::ai::start(app, id);
                    let owner = app.notes.window(id).unwrap().win;
                    let panel = *app.views.keys().find(|&&win| win != owner).expect("AI panel");
                    assert_eq!(app.api_keys, WinId::NONE);
                    panel
                });
                pump_for(25);
                close(panel);
            }
            _ => panic!("unknown case: {case}"),
        }
        run::pump();
        if [count / 4, count / 2, count].contains(&i) { sample(i, if case == "recording" { 4300 } else { 3000 }); }
    }
    if matches!(case.as_str(), "video" | "voice") { sample(count, 20_000); }
    run::with(|app: &mut App| app.notes.shutdown());
}
