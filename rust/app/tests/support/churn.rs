use super::{tests::{mouse, point, wait}, *};
use crate::note_manager::NewNote;
use opennote_core::{NoteState, NoteStore};
use opennote_ui::run;
use std::{collections::BTreeMap, path::PathBuf, process::Command};
use windows::Win32::{Foundation::{LPARAM, WPARAM}, UI::WindowsAndMessaging::*};

fn notify(win: WinId, message: u32, value: usize) {
    unsafe { PostMessageW(Some(win.hwnd()), message, WPARAM(value), LPARAM(0)).unwrap(); }
    run::pump();
}

fn window(id: Guid) -> WinId {
    run::with(|a: &mut App| a.notes.window(id).unwrap().win)
}

fn resources() -> [i64; 3] {
    let id = std::process::id();
    let output = Command::new("powershell.exe").args(["-NoProfile", "-Command", &format!(
        "$p=Get-Process -Id {id}; Write-Output $p.PrivateMemorySize64 $p.HandleCount $p.Threads.Count"
    )]).output().unwrap();
    assert!(output.status.success());
    String::from_utf8(output.stdout).unwrap().split_whitespace().map(|n| n.parse().unwrap()).collect::<Vec<_>>().try_into().unwrap()
}

fn clean_state(m: &NoteManager) -> BTreeMap<String, (String, String, NoteState)> {
    m.notes().iter().map(|n| (n.id.to_n(), (n.heading.clone(), n.text.clone(), n.state))).collect()
}

#[test]
#[ignore = "requires OPENNOTE_TEST_INPUT=1, OPENNOTE_MOTION_CHECK_DIR and Windows desktop"]
fn note_churn() {
    #[link(name = "kernel32")]
    unsafe extern "system" { fn SetErrorMode(flags: u32) -> u32; }
    unsafe { SetErrorMode(0x8003); }
    assert!(input::testing());
    let root = PathBuf::from(std::env::var_os("OPENNOTE_MOTION_CHECK_DIR").unwrap());
    assert_eq!(root, PathBuf::from(r"D:\onl-test\stress"));
    let dir = root.join(format!("churn-{}", Guid::new().to_n()));
    std::fs::create_dir(&dir).unwrap();
    println!("churn data: {}", dir.display());
    crate::app::log_panics(&dir);
    run::install(App::scripted(dir.clone()));
    run::with(|a: &mut App| {
        a.notes.settings.keep_notes_on_top = false;
        a.notes.settings.note_effects = true;
    });
    let area = super::super::work_areas()[0];
    let mut model = BTreeMap::new();
    let mut ids = vec![];
    let park = |id| {
        let win = window(id);
        run::with(|_: &mut App| win.set_bounds(PixelRect { x: area.x + 40, y: area.y + 295, ..win.bounds() }));
    };
    let create = |i| {
        let title = format!("Stress {i}");
        let id = run::with(|a: &mut App| a.notes.create_note(NewNote { heading: title.clone(), text: "base".into(), ..Default::default() }));
        park(id);
        (id, title)
    };
    let (first, title) = create(0);
    ids.push(first);
    model.insert(first.to_n(), (title, "base".into(), NoteState::Visible));
    wait(2000);
    let baseline = resources();
    let mut gestures = [0, 0, 0];

    for step in 0..240 {
        if (1..30).contains(&step) {
            let (id, title) = create(step);
            ids.push(id);
            model.insert(id.to_n(), (title, "base".into(), NoteState::Visible));
        }
        let id = ids[step % ids.len()];
        let win = window(id);
        run::with(|a: &mut App| a.notes.show_note(id));
        mouse(win, WM_LBUTTONDOWN, point(win, 45, 72));
        mouse(win, WM_LBUTTONUP, point(win, 45, 72));
        notify(win, WM_CHAR, b'Q' as usize);
        assert_ne!(run::with(|a: &mut App| a.notes.note(id).unwrap().text.clone()), "base");
        notify(win, WM_KEYDOWN, 0x11);
        notify(win, WM_KEYDOWN, b'Z' as usize);
        notify(win, WM_KEYUP, b'Z' as usize);
        notify(win, WM_KEYUP, 0x11);
        assert_eq!(run::with(|a: &mut App| a.notes.note(id).unwrap().text.clone()), "base");

        if ids.len() > 1 {
            let neighbor = ids[(step + 1) % ids.len()];
            run::with(|a: &mut App| a.notes.merge_notes(id, neighbor));
            assert_eq!(run::with(|a: &mut App| a.notes.tabs(id)), vec![neighbor, id]);
            if step % 40 == 1 {
                run::with(|a: &mut App| a.notes.try_save()).unwrap();
                let saved = saved(&dir);
                assert_eq!(saved.groups.len(), 1);
                assert_eq!((saved.groups[0].notes.as_slice(), saved.groups[0].active), (&[neighbor, id][..], id));
            }
            run::with(|a: &mut App| a.notes.detach_tab(id, None));
            assert_eq!(run::with(|a: &mut App| a.notes.tabs(id)), vec![id]);
        }

        if time::animations_on() {
            let win = window(id);
            let start = PixelRect { x: area.x + 220, y: area.y + 70, ..win.bounds() };
            run::with(|_: &mut App| win.set_bounds(start));
            win.raise();
            let from = point(win, 140, 28);
            mouse(win, WM_LBUTTONDOWN, from);
            let stride = (win.scale() * 90.0).round() as i32;
            for i in 1..=3 {
                wait(16);
                mouse(win, WM_MOUSEMOVE, PixelPoint { x: from.x + stride * i, ..from });
            }
            assert_eq!(win.bounds().x, start.x + stride * 3);
            gestures[0] += 1;
            mouse(win, WM_LBUTTONUP, input::cursor());
            if run::with(|a: &mut App| matches!(a.notes.window(id).unwrap().motion.travel, Some(Travel::Flight { .. }))) {
                gestures[1] += 1;
            }
            run::with(|a: &mut App| {
                stop_motion(&mut a.notes, id);
                win.set_bounds(start);
            });
            let from = point(win, 105, 28);
            mouse(win, WM_LBUTTONDOWN, from);
            assert!(run::with(|a: &mut App| a.notes.window(id).unwrap().held.is_some()), "shake grab at iteration {step}");
            for i in 0..8 {
                wait(145);
                let stride = (win.scale() * 140.0).round() as i32;
                mouse(win, WM_MOUSEMOVE, PixelPoint { x: from.x + if i % 2 == 0 { stride } else { -stride }, ..from });
                if run::with(|a: &mut App| a.notes.window(id).unwrap().motion.fade.as_ref().is_some_and(|f| f.vanishes)) {
                    gestures[2] += 1;
                    break;
                }
            }
            mouse(win, WM_LBUTTONUP, input::cursor());
        }

        notify(window(id), WM_CLOSE, 0);
        model.get_mut(&id.to_n()).unwrap().2 = NoteState::Hidden;
        assert_eq!(run::with(|a: &mut App| a.notes.note(id).unwrap().state), NoteState::Hidden);
        run::with(|a: &mut App| a.notes.show_note(id));
        run::with(|a: &mut App| a.notes.archive_note(id));
        model.get_mut(&id.to_n()).unwrap().2 = NoteState::Archived;
        assert_eq!(run::with(|a: &mut App| a.notes.note(id).unwrap().state), NoteState::Archived);
        run::with(|a: &mut App| a.notes.show_note(id));
        park(id);
        model.get_mut(&id.to_n()).unwrap().2 = NoteState::Visible;
        assert_eq!(run::with(|a: &mut App| clean_state(&a.notes)), model);
    }

    for &id in &ids[1..] {
        run::with(|a: &mut App| a.notes.close_note(id));
        model.get_mut(&id.to_n()).unwrap().2 = NoteState::Hidden;
    }
    wait(4000);
    let end = resources();
    println!("churn: 240 rounds, drag/throw/shake {gestures:?}; private bytes, handles, threads: {baseline:?} -> {end:?}");
    if time::animations_on() {
        // Posted gestures can miss the recognizer's time windows when Windows is busy.
        assert!(gestures[1] >= 200 && gestures[2] >= 200, "at least 200 throws and shakes should trigger");
    }
    assert!(end[0] - baseline[0] <= 32 * 1024 * 1024);
    assert!(end[1] - baseline[1] <= 25);
    assert!(end[2] - baseline[2] <= 4);
    run::with(|a: &mut App| a.notes.try_save()).unwrap();
    let saved = saved(&dir);
    assert!(saved.groups.is_empty());
    assert_eq!(saved.notes.into_iter().map(|n| (n.id.to_n(), (n.heading, n.text, n.state))).collect::<BTreeMap<_, _>>(), model);
    run::with(|a: &mut App| a.notes.shutdown());
    assert!(!dir.join("error.log").exists());
}

fn saved(dir: &std::path::Path) -> opennote_core::StoreData {
    let bytes = std::fs::read(NoteStore::new(dir).file_path()).unwrap();
    opennote_core::json::deserialize(&bytes, false).unwrap().unwrap()
}
