//! Real windows, driven by the messages Windows would send. They stand outside the visible desktop, never
//! take the front, and the clipboard used is the test's own (OPENNOTE_TEST_INPUT=1).
//! With OPENNOTE_PICTURES=<folder> the pictures checked here are also saved there.

use opennote_ui::data::DataOut;
use opennote_ui::editor::{Editor, Kind, Look, Reply};
use opennote_ui::gfx::*;
use opennote_ui::menu::{self, At, Icon, Item, Menu, MenuButton};
use opennote_ui::widgets::{BarLook, Button, CheckBox, ComboBox, List, Skin, TextBox};
use opennote_ui::{later, outside, post, run, time, Anim, Application, Ease, Event, Key, Mods, PixelPoint, PixelRect, Place, WinId, WindowSpec};
use std::time::{Duration, Instant};
use windows::Win32::Foundation::{LPARAM, WPARAM};
use windows::Win32::UI::WindowsAndMessaging::*;

const TEXT: TextStyle = TextStyle::new(UI_TEXT, 13.0);

struct App {
    note: WinId,
    form: WinId,
    editor: Editor,
    log: Vec<String>,
    anim: Anim,
    paints: u32,
    /// What panics next.
    bad: &'static str,
    save: Button,
    tick: CheckBox,
    combo: ComboBox,
    name: TextBox,
    list: List,
}

impl Application for App {
    fn event(&mut self, win: WinId, e: &Event) -> bool {
        self.fail("event");
        match e {
            Event::Moved => self.log.push("moved".into()),
            Event::Resized => self.log.push("resized".into()),
            Event::CloseRequested => self.log.push("close".into()),
            _ => {}
        }
        if win == self.note {
            if let Event::Activated | Event::Deactivated = e {
                self.editor.set_focus(matches!(e, Event::Activated));
            }
            if let Event::MouseUp { button: opennote_ui::Button::Right, .. } = e {
                note_menu().open(win, At::Mouse);
                return true;
            }
            if let Event::KeyDown { key: Key::F2, .. } = e {
                // A handler that moves its own window hears of it afterwards, not in the middle.
                let b = win.bounds();
                win.set_bounds(PixelRect { x: b.x + 10, ..b });
                self.log.push("F2 done".into());
                return true;
            }
            let reply = self.editor.event(e);
            if let Reply::DragOut(data) = &reply {
                self.log.push(format!("drag {:?}", data.text));
            }
            return reply.handled();
        }
        if self.save.event(win, e) {
            self.log.push("save".into());
        }
        if self.tick.event(win, e) {
            self.log.push(format!("ticked {}", self.tick.checked));
        }
        self.combo.event(win, e, |app: &mut App, i| app.combo.selected = i);
        if self.list.event(win, e) {
            self.log.push(format!("row {:?}", self.list.selection()));
        }
        self.name.event(e).handled()
    }

    fn panicked(&mut self) {
        self.log.push("panicked".into());
        self.fail("panicked");
    }

    fn paint(&mut self, win: WinId, c: &Canvas) {
        self.paints += 1;
        if win == self.note {
            let r = Rect::at(Point::default(), c.size()).inset(12.0);
            c.shadow(r.offset(0.0, 5.0), 14.0, 20.0, Color(0x47000000));
            c.fill_round(r, 14.0, Color(0xE6FFF1A6));
            c.fill_rect(Rect::new(20.0, 20.0, self.anim.get(), 2.0), Color::BLACK);
            self.editor.set_rect(r);
            c.clip_round(r, 14.0, |c| {
                self.editor.paint(c);
                self.fail("paint");
            });
            return;
        }
        self.save.set_rect(Rect::new(10.0, 10.0, self.save.size().w, self.save.size().h));
        self.tick.press.rect = Rect::new(10.0, 60.0, self.tick.size().w, self.tick.size().h);
        self.combo.press.rect = Rect::new(10.0, 90.0, 200.0, self.combo.height());
        self.name.set_rect(Rect::new(10.0, 130.0, 200.0, 22.0));
        self.list.rect = Rect::new(10.0, 170.0, 200.0, 100.0);
        self.list.arrange();
        self.save.paint(c);
        self.tick.paint(c);
        self.combo.paint(c);
        self.name.paint(c);
        self.list.paint(c, |c, i, r, s| {
            if s.selected || s.hot {
                c.fill_round(r.pad(0.0, 1.0, 0.0, 1.0), 6.0, Color::hex(if s.selected { 0xFFE680 } else { 0xE9E9E9 }));
            }
            c.label(&format!("Row {i}"), &TEXT, r.pad(8.0, 0.0, 8.0, 0.0), Align::Start, Color::BLACK);
        });
    }
}

impl App {
    fn fail(&self, at: &str) {
        assert!(self.bad != at, "on purpose: {at}");
    }
}

fn note_menu() -> Menu {
    let log = |what: &'static str| move |app: &mut App| app.log.push(what.into());
    Menu::new()
        .item(Item::new("Check with AI", log("ai")).keys("Ctrl+G").icon(Icon::Glyph('\u{E8D4}', 12.0)))
        .item(Item::new("Read aloud", log("read")).keys("Ctrl+R"))
        .separator()
        .item(Item::new("Bold", log("bold")).keys("Ctrl+B"))
        .item(Item::new("Strikethrough", log("strike")).keys("Ctrl+Shift+X").enabled(false))
        .item(Item::submenu(
            "Text color",
            Menu::new()
                .item(Item::new("Red", log("red")).keys("Ctrl+H"))
                .item(Item::new("Green", log("green")).icon(Icon::Swatch(Color::hex(0x008000)))),
        ))
        .item(Item::new("Spell check", log("spell")).checked(true))
        .item(Item::slider(0.2..=1.0, 0.9, "Ctrl+[ and Ctrl+]", |v| format!("Glass tint {:.0}%", v * 100.0), |app: &mut App, v| app.log.push(format!("tint {v:.2}"))))
        .item(Item::buttons(
            Size::new(22.0, 18.0),
            176.0,
            vec![MenuButton::new("Canary", |c, r| c.fill_rect(Rect { w: 18.0, ..r }, Color::hex(0xFF0000)), log("canary"))],
        ))
}

fn send(win: WinId, msg: u32, wp: usize, lp: isize) {
    unsafe { PostMessageW(Some(win.hwnd()), msg, WPARAM(wp), LPARAM(lp)) }.expect("posted");
    run::pump();
}

fn at(win: WinId, p: Point) -> isize {
    let s = win.scale();
    (((p.y * s) as i32) << 16 | ((p.x * s) as i32 & 0xFFFF)) as isize
}

fn mouse(win: WinId, msg: u32, x: f32, y: f32) {
    let held = if msg == WM_LBUTTONDOWN { 1 } else { 0 };
    send(win, msg, held, at(win, Point::new(x, y)));
}

fn click(win: WinId, x: f32, y: f32) {
    mouse(win, WM_MOUSEMOVE, x, y);
    mouse(win, WM_LBUTTONDOWN, x, y);
    mouse(win, WM_LBUTTONUP, x, y);
}

fn key(win: WinId, k: Key) {
    send(win, WM_KEYDOWN, k.0 as usize, 0);
    send(win, WM_KEYUP, k.0 as usize, 0);
}

fn ctrl(win: WinId, k: Key) {
    send(win, WM_KEYDOWN, Key::CTRL.0 as usize, 0);
    key(win, k);
    send(win, WM_KEYUP, Key::CTRL.0 as usize, 0);
}

fn typed(win: WinId, text: &str) {
    text.encode_utf16().for_each(|u| send(win, WM_CHAR, u as usize, 0));
}

fn wait(ms: u64) {
    let end = Instant::now() + Duration::from_millis(ms);
    while Instant::now() < end {
        run::pump();
        std::thread::sleep(Duration::from_millis(2));
    }
}

fn app<R>(f: impl FnOnce(&mut App) -> R) -> R {
    run::with(f)
}

fn log() -> Vec<String> {
    app(|a| std::mem::take(&mut a.log))
}

fn picture(win: WinId, name: &str) -> Pixels {
    let p = run::picture(win);
    if let Some(folder) = std::env::var_os("OPENNOTE_PICTURES") {
        std::fs::write(std::path::Path::new(&folder).join(format!("{name}.png")), p.to_png().expect("png")).expect("saved");
    }
    p
}

fn popup() -> WinId {
    *run::popups().last().expect("a popup is open")
}

/// One test: there is one user interface thread.
#[test]
fn a_session() {
    std::env::set_var("OPENNOTE_TEST_INPUT", "1");
    let place = PixelRect::new(-9000, -9000, 355, 330);
    let note = WindowSpec { title: "test note", place: Place::At(place), resizable: true, min: Size::new(184.0, 128.0), drops: true, ..Default::default() }.create();
    let form = WindowSpec { title: "test form", place: Place::At(PixelRect::new(-8000, -9000, 400, 420)), framed: true, back: Color::hex(0xF3F3F3), ..Default::default() }.create();
    let look = Look { ink: Color::hex(0x292715), selection: Color::hex(0xB59F52).fade(0.35), ..Look::note("Consolas, Cascadia Mono, Segoe UI Symbol", 13.72) };
    let mut editor = Editor::new(note, Kind::Rich, look);
    editor.load("☐ Milk\r\nsecond line\r\nthird", |_| None);
    let mut list = List::new(BarLook::Thin(Color::BLACK));
    list.set_rows(vec![24.0; 30]);
    note.show();
    form.show();
    assert!(!WinId::NONE.exists(), "no window is no window");
    run::install(App {
        note,
        form,
        editor,
        log: vec![],
        anim: Anim::fixed(0.0),
        paints: 0,
        bad: "",
        save: Button { tip: "Saves it".into(), ..Button::new("Save", Skin::yellow(TEXT)) },
        tick: CheckBox::new("Keep", TEXT, false),
        combo: ComboBox::new(vec!["English".into(), "Tiếng Việt".into(), "日本語".into()], 0, TEXT),
        name: TextBox::new(form, Kind::Line, Look::plain(TEXT)),
        list,
    });
    run::pump();
    assert!(note.visible() && form.visible());
    assert_eq!(note.to_screen(Point::default()), PixelPoint { x: place.x, y: place.y });
    assert_eq!(unsafe { GetForegroundWindow() } == note.hwnd(), false, "a test doesn't take the front");
    note.activate();
    run::pump();
    assert!(note.active());

    typing_and_mouse(note);
    character_backspace(note);
    windows_and_queue(note);
    menus(note);
    widgets(form);
    animation_and_timers();
    caret_costs_little(note);
    panics_are_contained(note);
    app(|a| a.note.destroy());
    assert!(!note.exists() && form.exists());
}

fn character_backspace(note: WinId) {
    let before = app(|a| a.editor.markup());
    ctrl(note, Key::of('A'));
    typed(note, "tien");
    typed(note, "\u{8}\u{8}ến");
    assert_eq!(app(|a| a.editor.text()), "tiến");
    key(note, Key::BACK);
    assert_eq!(app(|a| a.editor.text()), "tiế");
    app(|a| a.editor.load(&before, |_| None));
}

fn typing_and_mouse(note: WinId) {
    // Into the second line: text begins at 12 + 11.2 + 5, rows are 19.9 tall.
    click(note, 29.0, 50.0);
    typed(note, "Xin chào 😀 ");
    assert_eq!(app(|a| a.editor.markup()), "☐ Milk\r\nXin chào 😀 second line\r\nthird");
    ctrl(note, Key::of('Z'));
    assert_eq!(app(|a| a.editor.markup()), "☐ Milk\r\nsecond line\r\nthird");

    // A click on the box ticks it and leaves the caret alone.
    click(note, 33.0, 30.0);
    assert_eq!(app(|a| (a.editor.markup(), a.editor.selection().caret.line)), ("☑ Milk\r\nsecond line\r\nthird".into(), 1));

    // Double-click: the word and its space. Dragging from it: whole words.
    mouse(note, WM_LBUTTONDOWN, 45.0, 50.0);
    mouse(note, WM_LBUTTONUP, 45.0, 50.0);
    mouse(note, WM_LBUTTONDOWN, 45.0, 50.0);
    assert_eq!(app(|a| a.editor.selected_text()), "second ");
    mouse(note, WM_MOUSEMOVE, 100.0, 50.0);
    mouse(note, WM_LBUTTONUP, 100.0, 50.0);
    assert_eq!(app(|a| a.editor.selected_text()), "second line");
    ctrl(note, Key::of('X'));
    ctrl(note, Key::of('V'));
    ctrl(note, Key::of('V'));
    assert_eq!(app(|a| a.editor.markup()), "☑ Milk\r\nsecond linesecond line\r\nthird");

    // The selection is drawn over the text, see-through.
    app(|a| a.editor.select_all());
    let p = picture(note, "selection");
    let s = note.scale();
    let dot = |x: f32, y: f32| p.at((x * s) as u32, (y * s) as u32);
    assert_ne!(dot(150.0, 55.0), dot(250.0, 55.0));
    assert_eq!(dot(250.0, 55.0), [150, 217, 230, 237], "the paper over its shadow");
    assert_eq!(dot(2.0, 2.0)[3], 0, "nothing outside the glass");
    assert!(dot(150.0, 255.0)[3] > 5, "its shadow");

    // Pressed inside the selection and moved: the text is dragged out.
    mouse(note, WM_LBUTTONDOWN, 60.0, 50.0);
    mouse(note, WM_MOUSEMOVE, 90.0, 70.0);
    mouse(note, WM_LBUTTONUP, 90.0, 70.0);
    assert_eq!(log(), ["drag Some(\"☑ Milk\\r\\nsecond linesecond line\\r\\nthird\")"]);
    app(|a| a.editor.drag_finished(opennote_ui::data::Effect::None));
}

fn windows_and_queue(note: WinId) {
    key(note, Key::F2);
    assert_eq!(log(), ["F2 done", "moved"]);
    later(|a: &mut App| a.log.push("later".into()));
    outside(|| 7, |a: &mut App, n| a.log.push(format!("outside {n}")));
    std::thread::spawn(|| post(|a: &mut App| a.log.push("posted".into()))).join().expect("ran");
    run::pump();
    assert_eq!(log(), ["later", "posted", "outside 7"]);

    let b = note.bounds();
    let hit = |x: i32, y: i32| unsafe { SendMessageW(note.hwnd(), WM_NCHITTEST, None, Some(LPARAM(((b.y + y) << 16 | (b.x + x) & 0xFFFF) as isize))) }.0 as u32;
    assert_eq!([hit(3, 3), hit(100, 5), hit(100, 100), hit(350, 325), hit(350, 100)], [HTTOPLEFT, HTTOP, HTCLIENT, HTBOTTOMRIGHT, HTRIGHT]);
    let mut info = MINMAXINFO::default();
    unsafe { SendMessageW(note.hwnd(), WM_GETMINMAXINFO, None, Some(LPARAM(&raw mut info as isize))) };
    assert_eq!(info.ptMinTrackSize.x, (184.0 * note.scale()).round() as i32);

    note.set_bounds(PixelRect { width: 420, ..b });
    run::pump();
    assert_eq!((log(), note.size().w), (vec!["resized".to_string()], 420.0 / note.scale()));
    note.set_bounds(b);
    send(note, WM_CLOSE, 0, 0);
    assert_eq!(log(), ["resized", "close"]);
    assert!(note.exists(), "closing is the app's decision");

    note.set_opacity(0.5);
    let mut alpha = 0;
    unsafe { GetLayeredWindowAttributes(note.hwnd(), None, Some(&mut alpha), None) }.unwrap_err(); // it is drawn, not a plain layer
    note.set_opacity(1.0);

    let data = DataOut::text("dropped ");
    app(|a| {
        let at = a.editor.rect_of(opennote_ui::editor::Pos::new(2, 0));
        let (data, at) = (std::rc::Rc::new(data.offered()), Point::new(at.x, at.y + 4.0));
        a.editor.event(&Event::DragOver { data: data.clone(), at, mods: Mods::NONE });
        assert_eq!(data.effect(), opennote_ui::data::Effect::Move);
        a.editor.event(&Event::Drop { data, at, mods: Mods::NONE });
    });
    assert!(app(|a| a.editor.text()).ends_with("\r\ndropped third"));
}

fn menus(note: WinId) {
    mouse(note, WM_RBUTTONDOWN, 100.0, 100.0);
    mouse(note, WM_RBUTTONUP, 100.0, 100.0);
    assert!(menu::is_open());
    let m = popup();
    wait(200); // it fades in
    assert_eq!(m.opacity(), 1.0);
    if m.scale() == 1.25 {
        let b = m.bounds();
        assert_eq!(b.height, 271, "WPF's rounded menu rows at 125%");
        assert!(b.width.abs_diff(424) <= 1, "WPF's menu was 424 pixels wide, got {}", b.width);
    }
    mouse(m, WM_MOUSEMOVE, 60.0, 35.0);
    picture(m, "menu");

    // Keys go to the menu whatever window has them: past the separator and what is off.
    for k in [Key::DOWN, Key::DOWN, Key::RIGHT] {
        key(note, k);
    }
    assert_eq!(run::popups().len(), 2, "the submenu");
    wait(200);
    picture(popup(), "submenu");
    key(note, Key::DOWN);
    key(note, Key::ENTER);
    assert!(!menu::is_open() && run::popups().is_empty());
    assert_eq!(log(), ["green"]);

    // The slider stays open; a click on a disabled item does nothing; one elsewhere only closes the menu.
    let before = app(|a| a.editor.selection());
    app(|a| note_menu().open(a.note, At::Below(Rect::new(20.0, 20.0, 30.0, 10.0))));
    run::pump();
    let m = popup();
    mouse(m, WM_LBUTTONDOWN, 39.0 + 85.0, 169.0);
    mouse(m, WM_MOUSEMOVE, 500.0, 169.0);
    mouse(m, WM_LBUTTONUP, 500.0, 169.0);
    assert_eq!(log(), ["tint 0.60", "tint 1.00"]);
    click(m, 60.0, 85.0);
    assert!(menu::is_open());
    click(note, 60.0, 40.0);
    assert!(!menu::is_open());
    assert_eq!((log(), app(|a| a.editor.selection())), (vec![], before));

    // Hovering opens a submenu after a moment.
    app(|a| note_menu().open(a.note, At::Mouse));
    run::pump();
    mouse(popup(), WM_MOUSEMOVE, 60.0, 107.0);
    assert_eq!(run::popups().len(), 1);
    wait(600);
    assert_eq!(run::popups().len(), 2);
    key(note, Key::ESC);
    assert_eq!(run::popups().len(), 1);
    let m = popup();
    click(m, 50.0, 195.0);
    assert_eq!(log(), ["canary"]);
}

fn widgets(form: WinId) {
    run::picture(form); // lays it out
    mouse(form, WM_MOUSEMOVE, 20.0, 20.0);
    wait(1200);
    picture(popup(), "tip");
    mouse(form, WM_MOUSEMOVE, 300.0, 20.0);
    assert!(run::popups().is_empty(), "the tip goes with the mouse");
    click(form, 20.0, 20.0);
    mouse(form, WM_LBUTTONDOWN, 20.0, 20.0);
    mouse(form, WM_LBUTTONUP, 300.0, 20.0);
    click(form, 20.0, 66.0);
    click(form, 30.0, 180.0 + 24.0);
    assert_eq!(log(), ["save", "ticked true", "row Some(1)"]);
    key(form, Key::PAGE_DOWN);
    assert_eq!(log(), ["row Some(5)"]);

    click(form, 30.0, 140.0);
    app(|a| a.list.focused = false);
    typed(form, "Việt");
    assert_eq!(app(|a| a.name.editor.text()), "Việt");

    mouse(form, WM_LBUTTONDOWN, 60.0, 100.0);
    mouse(form, WM_LBUTTONUP, 60.0, 100.0);
    wait(200);
    picture(popup(), "combo");
    picture(form, "form");
    mouse(popup(), WM_MOUSEMOVE, 30.0, 30.0);
    mouse(popup(), WM_LBUTTONUP, 30.0, 30.0);
    assert_eq!((app(|a| a.combo.selected), run::popups().len()), (1, 0));
    key(form, Key::DOWN);
    assert_eq!(app(|a| a.combo.selected), 2);
}

fn animation_and_timers() {
    app(|a| {
        a.paints = 0;
        a.anim = Anim::new(0.0, 100.0, 300.0, Ease::QuarticOut);
        time::timer((a.note, "once"), 50.0, |a: &mut App| a.log.push("never".into()));
        time::timer((a.note, "once"), 80.0, |a: &mut App| a.log.push("timer".into()));
        a.note.invalidate();
    });
    wait(500);
    let frames = app(|a| a.paints);
    assert_eq!(log(), ["timer"]);
    assert!((10..40).contains(&frames), "{frames} frames in 300 ms");
    app(|a| assert_eq!((a.anim.running(), a.anim.value()), (false, 100.0)));
}

/// Nothing is drawn while nothing happens, except the caret twice a second.
fn caret_costs_little(note: WinId) {
    note.activate();
    app(|a| a.editor.select_all());
    wait(700);
    app(|a| a.paints = 0);
    wait(800);
    assert_eq!(app(|a| a.paints), 0, "the caret does not blink through a selection");
    app(|a| {
        let at = a.editor.selection().caret;
        a.editor.select(at, at);
    });
    run::pump();
    app(|a| a.paints = 0);
    wait(1200);
    let blinks = app(|a| a.paints);
    assert!((1..=4).contains(&blinks), "{blinks} paints");
    app(|a| {
        a.name.editor.set_focus(false); // its caret would blink instead
        a.form.activate();
    });
    run::pump();
    wait(700); // the last blink that was asked for
    app(|a| a.paints = 0);
    wait(800);
    assert_eq!(app(|a| a.paints), 0);
}

/// A panic ends only the call it was in: the app is told, stays free and goes on.
fn panics_are_contained(note: WinId) {
    let good = picture(note, "before");
    log();
    let all = |bad| {
        app(|a| a.bad = bad);
        key(note, Key::F2);
        run::pump();
        app(|a| a.bad = "");
        log()
    };
    assert_eq!(all("event")[0], "panicked");
    assert_eq!(all(""), ["F2 done", "moved"]);

    // The paint isn't tried again, although an animation runs; the next one is whole.
    app(|a| {
        a.bad = "paint";
        a.paints = 0;
        a.anim = Anim::new(0.0, 100.0, 5000.0, Ease::Linear);
        a.note.invalidate();
    });
    wait(300);
    assert_eq!((app(|a| a.paints), log()), (1, vec!["panicked".to_string()]));
    app(|a| {
        a.bad = "";
        a.anim = Anim::fixed(100.0);
    });
    assert!(picture(note, "after").data == good.data);

    later(|_: &mut App| panic!("on purpose: later"));
    outside(|| panic!("on purpose: outside"), |a: &mut App, _: ()| a.log.push("never".into()));
    std::thread::spawn(|| post(|_: &mut App| panic!("on purpose: posted"))).join().expect("ran");
    time::timer((note, "bad"), 1.0, |_: &mut App| panic!("on purpose: timer"));
    time::frames((note, "bad"), |_: &mut App| panic!("on purpose: frame"));
    wait(200);
    assert_eq!(log(), ["panicked"; 5]);

    // Neither is a panic while being told of one.
    app(|a| a.bad = "panicked");
    later(|_: &mut App| panic!("on purpose: later"));
    wait(50);
    app(|a| a.bad = "");
    assert_eq!(log(), ["panicked"]);
}
