//! Scripted gallery: cargo run --offline -p opennote-app --example lists -- D:\onl-test\lists\gallery en
//! Writes sample data only into the supplied folder, pictures beside it; no real keyboard, mouse or clipboard input.
use opennote_app::{app, views::{ai_panel, archive_bin_window::ArchiveBinWindow, notes_list_window, pick_notes_window}, App};
use opennote_core::{ui, AppSettings, Correction, DateTime, Guid, Note, NoteState, NoteStore, StoreData, Verdict};
use opennote_ui::{outside, post, run, Application, Event, Key, Mods, PixelRect, Place, WinId, WindowSpec};
use opennote_ui::gfx::{Color, Size};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};
use windows::Win32::Foundation::{LPARAM, WPARAM};
use windows::Win32::UI::WindowsAndMessaging::{PostMessageW, WM_CHAR, WM_KEYDOWN, WM_KEYUP, WM_LBUTTONDOWN, WM_LBUTTONUP, WM_MOUSEMOVE};

#[link(name = "kernel32")]
extern "system" {
    fn SetErrorMode(mode: u32) -> u32;
}

fn sample(folder: &Path, language: &str) {
    std::fs::create_dir_all(folder).expect("sample folder");
    if !folder.join("notes.json").exists() {
        let date = DateTime::parse_iso("2026-12-01T03:04:00Z").expect("sample date");
        let rows = [
            ("Shopping", "☐ Milk\r\n☑ Bread {s}and butter{/s}\r\n☐ Eggs", "#FFF1A6", NoteState::Visible),
            ("Ghi chú tiếng Việt", "Học mỗi ngày, nhớ lâu hơn.", "#D2E9FF", NoteState::Hidden),
            ("Dark one", "Light ink", "#3B3F46", NoteState::Visible),
            ("", "", "#FFD5E2", NoteState::Visible),
            ("Archived idea", "Keep this for later", "#D4F2DA", NoteState::Archived),
        ];
        let notes = rows.iter().enumerate().map(|(i, (heading, text, color, state))| Note {
            id: Guid([(i + 1) as u8; 16]), heading: (*heading).into(), text: (*text).into(), color: (*color).into(), state: *state,
            created_utc: date, modified_utc: date, is_important: i == 0, is_locked: i == 1, ..Default::default()
        }).collect();
        NoteStore::new(folder).save(&StoreData { notes, ..Default::default() }).expect("sample notes");
    }
    let mut settings = AppSettings::default();
    settings.update(folder, |s| {
        s.ui_language = language.into(); s.whats_new_seen = "tabs".into(); s.allow_agents = false;
        for key in [&mut s.new_note_hotkey, &mut s.toggle_all_hotkey, &mut s.notes_list_hotkey, &mut s.pick_notes_hotkey,
            &mut s.saved_notes_hotkey, &mut s.api_keys_hotkey, &mut s.help_hotkey, &mut s.quit_hotkey, &mut s.fade_hotkey] { key.clear(); }
    });
}

fn send(win: WinId, message: u32, key: usize, at: isize) {
    unsafe { PostMessageW(Some(win.hwnd()), message, WPARAM(key), LPARAM(at)) }.expect("own window message");
    run::pump();
}

fn key(win: WinId, key: Key) {
    send(win, WM_KEYDOWN, key.0 as usize, 0);
    send(win, WM_KEYUP, key.0 as usize, 0);
}

fn click(win: WinId, x: f32, y: f32) {
    let pos = (((y * win.scale()) as i32) << 16 | ((x * win.scale()) as i32 & 0xffff)) as isize;
    send(win, WM_MOUSEMOVE, 0, pos); send(win, WM_LBUTTONDOWN, 1, pos); send(win, WM_LBUTTONUP, 0, pos);
}

fn wait(ms: u64) {
    let until = Instant::now() + Duration::from_millis(ms);
    while Instant::now() < until { run::pump(); std::thread::sleep(Duration::from_millis(2)); }
}

fn picture(win: WinId, folder: &Path, name: &str) {
    let pixels = run::picture(win);
    std::fs::write(folder.join(format!("{name}.png")), pixels.to_png().expect("PNG")).expect("picture");
    println!("{name}: {}x{} scale {}", pixels.w, pixels.h, win.scale());
}

fn drive(folder: PathBuf) {
    let output = folder.join("pictures"); std::fs::create_dir_all(&output).expect("pictures folder");
    let opened = Instant::now();
    let list = run::with(|app: &mut App| {
        // The harness registers no global shortcuts; the window still displays the reference defaults.
        let defaults = AppSettings::default();
        app.notes.settings.toggle_all_hotkey = defaults.toggle_all_hotkey;
        app.notes.settings.new_note_hotkey = defaults.new_note_hotkey;
        notes_list_window::open(app)
    });
    list.show(); list.activate(); run::pump();
    println!("Opened {} notes in {:.1} ms", run::with(|app: &mut App| app.notes.notes().len()), opened.elapsed().as_secs_f64() * 1000.0);
    picture(list, &output, "list");
    click(list, 130.0, 70.0); picture(list, &output, "archive");
    click(list, 35.0, 70.0);
    run::with(|app: &mut App| { app.event(list, &Event::KeyDown { key: Key::of('F'), mods: Mods::CTRL, repeat: false }); });
    let searched = Instant::now();
    for unit in "ghi chu".encode_utf16() { send(list, WM_CHAR, unit as usize, 0); }
    println!("Search (7 keystrokes and paints): {:.1} ms", searched.elapsed().as_secs_f64() * 1000.0);
    picture(list, &output, "search"); key(list, Key::ESC); key(list, Key::DOWN); picture(list, &output, "list-focused");
    list.destroy(); run::pump();

    let picker = run::with(|app: &mut App| {
        let ids: Vec<_> = app.notes.notes().iter().filter(|n| n.state != NoteState::Archived).map(|n| n.id).collect();
        pick_notes_window::open(app, &ids, &ids[..ids.len().min(1)])
    });
    run::pump(); picture(picker, &output, "picker");
    key(picker, Key::SPACE); key(picker, Key::ENTER); picture(picker, &output, "picker-warning");
    key(picker, Key::SPACE);
    run::with(|app: &mut App| pick_notes_window::confirm(app, picker));
    assert!(!picker.exists(), "repeating the shortcut confirms and closes");

    let owner = WindowSpec { title: "Sample note", place: Place::Center(Size::new(355.0, 330.0)), ..Default::default() }.create();
    owner.set_painter(|c| { c.fill_round(opennote_ui::gfx::Rect::at(Default::default(), c.size()).inset(12.0), 14.0, Color::hex(0xFFF1A6)); });
    owner.show(); owner.activate(); run::pump();
    let chosen = std::sync::Arc::new(std::sync::Mutex::new(Vec::<String>::new()));
    let record = chosen.clone();
    let panel = run::with(move |app: &mut App| {
        let b = owner.bounds();
        ai_panel::open(app, owner, PixelRect::new(b.x + 40, b.y + 100, 1, 20), ai_panel::Actions {
            chosen: Box::new(move |_, text| record.lock().expect("choices").push(text.into())),
            retry: Box::new(|_| {}), closed: Box::new(|_| {}),
        })
    });
    run::pump(); picture(panel, &output, "ai-loading");
    let result = Correction {
        minimal: "I went to school yesterday.".into(), natural: "Yesterday, I went to school.".into(), changes: "Past tense".into(),
        your_meaning: "Tôi đã đến trường hôm qua.".into(), natural_meaning: "Hôm qua tôi đến trường.".into(),
        verdict: Verdict::Errors, comment: "Use the past tense for yesterday.".into(), translated: false,
    };
    run::with(|app: &mut App| ai_panel::show_result(app, panel, &result, true));
    run::pump(); picture(panel, &output, "ai-result");
    assert!(owner.active(), "AI result does not activate a different window");
    key(panel, Key::ENTER); assert_eq!(*chosen.lock().expect("choices"), [result.minimal.clone()]);
    run::with(|app: &mut App| ai_panel::show_error(app, panel, "The service is unavailable. Please try again."));
    run::pump(); picture(panel, &output, "ai-error");
    panel.destroy(); run::pump();

    let bin = run::with(|app: &mut App| {
        let mut bin = ArchiveBinWindow::new(false);
        bin.place_on(PixelRect::new(0, 0, 1200, 800), owner);
        let win = bin.win(); win.show(); bin.slide_in(); app.notes.bin = Some(bin); win
    });
    run::pump(); picture(bin, &output, "bin");
    run::with(|app: &mut App| app.notes.bin.as_mut().expect("bin").set_hot(true)); picture(bin, &output, "bin-hot");
    run::with(|app: &mut App| app.notes.bin.as_mut().expect("bin").swallow()); picture(bin, &output, "bin-swallow");
    run::with(|app: &mut App| { app.notes.bin.take(); });
    let leaving = run::with(|app: &mut App| {
        let mut bin = ArchiveBinWindow::new(true); let win = bin.win(); win.show(); bin.slide_in(); app.notes.bin = Some(bin); win
    });
    wait(400);
    run::with(|app: &mut App| { let mut bin = app.notes.bin.take().expect("bin"); bin.slide_out_and_close(); });
    assert!(leaving.exists(), "departing bin outlives NoteManager ownership");
    picture(leaving, &output, "bin-leaving"); wait(230);
    assert!(!leaving.exists(), "departing bin destroys itself");
    owner.destroy(); run::pump();
    println!("Scripted session passed ({})", ui::current().code);
}

fn main() {
    unsafe { SetErrorMode(0x8003); }
    let mut args = std::env::args().skip(1);
    let folder = args.next().map(PathBuf::from).unwrap_or_else(|| std::env::temp_dir().join("opennote-lists-gallery"));
    let language = args.next().unwrap_or_else(|| "en".into());
    std::env::set_var("OPENNOTE_TEST_INPUT", "1");
    sample(&folder, &language);
    let sample_folder = folder.clone();
    post(move |_: &mut App| outside(move || drive(sample_folder), |app: &mut App, ()| app.exit()));
    std::process::exit(app::start(vec!["--data".into(), folder.to_string_lossy().into_owned()]));
}
