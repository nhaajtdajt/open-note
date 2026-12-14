//! Shows what the toolkit can do: notes of glass with the editor in them, menus (right click) and the
//! widgets. Also used to compare with the original: give it a folder with a notes.json and it shows
//! only those notes.
//!
//!     cargo run --example gallery -- [data folder] [seconds until it closes]

use opennote_core::palette::{self, Rgb};
use opennote_core::ImageStore;
use opennote_ui::editor::{Attachment, Editor, Embed, Kind, Look, Reply};
use opennote_ui::gfx::*;
use opennote_ui::menu::{At, Icon, Item, Menu, MenuButton};
use opennote_ui::widgets::{self, BarLook, CheckBox, ComboBox, List, Skin, TextBox};
use opennote_ui::{outside, post, quit, run, time, Application, Button, Event, Key, Mods, PixelRect, Place, WinId, WindowSpec};
use std::cell::RefCell;
use std::path::PathBuf;
use std::rc::Rc;

const MONO: &str = "Consolas, Cascadia Mono, Segoe UI Symbol";
const SANS: &str = "Segoe UI Variable Text, Segoe UI, Segoe UI Symbol";
const HAND: &str = "Ink Free, Segoe Print, Segoe UI Symbol";
const STAR: &str = "M 10,1.7 L 12.65,7.26 L 18.75,8.06 L 14.28,12.29 L 15.41,18.34 L 10,15.4 L 4.59,18.34 L 5.72,12.29 L 1.25,8.06 L 7.35,7.26 Z";

fn color(c: Rgb, alpha: u8) -> Color {
    Color::argb(alpha, c.0, c.1, c.2)
}

/// A picture as the app will have it, without the sharpening when it grows.
struct Picture {
    markup: String,
    file: PathBuf,
    info: Option<PictureInfo>,
    image: Option<Image>,
}

impl Picture {
    fn open(path: &str, file: PathBuf) -> Embed {
        let info = probe(&file).ok();
        let image = decode_file(&file, 640).ok().and_then(|p| Image::new(&p).ok());
        Rc::new(RefCell::new(Picture { markup: opennote_core::image_store::line(path), file, info, image }))
    }
}

impl Attachment for Picture {
    fn markup(&self) -> String {
        self.markup.clone()
    }

    fn file(&self) -> Option<PathBuf> {
        Some(self.file.clone())
    }

    /// As wide as the note, but never wider than its own pixels, plus the frame.
    fn size(&self, width: f32, scale: f32) -> Size {
        let Some(i) = self.info else { return Size::new(130.0, 22.0) };
        let w = width.min(i.w as f32 / scale + 2.0);
        let frame = 2.0 * snap(1.0, scale);
        Size::new(snap(w, scale), snap((w - frame) * i.h as f32 / i.w as f32 + frame, scale))
    }

    fn paint(&self, c: &Canvas, r: Rect, selected: bool, _: Color) {
        let line = c.line_width(if selected { 2.0 } else { 1.0 });
        if let Some(image) = &self.image {
            c.clip_round(r.inset(line), 5.0, |c| c.image(image, r.inset(line)));
        }
        let (width, ink) = if selected { (2.0, Color::hex(0x3388FF)) } else { (1.0, Color(0x26000000)) };
        c.border(r, 6.0, width, ink, Color::CLEAR);
    }

    fn tip(&self) -> Option<String> {
        Some("Click to select, double-click to open".into())
    }

    fn is_picture(&self) -> bool {
        true
    }
}

/// A note's inks for its paper.
fn look(base: Look, paper: &str) -> Look {
    let dark = palette::is_dark(paper);
    let end = if dark { (255, 255, 255) } else { (0, 0, 0) };
    let selection = color(palette::mix(palette::strip(paper), end, 0.35), 255).fade(0.35);
    Look { ink: color(palette::ink(paper), 255), dark, selection, ..base }
}

struct Note {
    win: WinId,
    title: String,
    color: String,
    opacity: f64,
    title_look: TextStyle,
    footer: (String, TextStyle),
    star: bool,
    editor: Editor,
    drag: Option<Point>,
}

impl Note {
    fn open(n: &serde_note::Note, images: &ImageStore) -> Note {
        let place = Place::At(PixelRect::new(n.x, n.y, n.width, n.height));
        let win = WindowSpec { title: "Gallery note", place, resizable: true, min: Size::new(184.0, 128.0), drops: true, ..Default::default() }.create();
        let (fonts, scale) = match n.font.as_str() {
            "Sans" => (SANS, 1.0),
            "Hand" => (HAND, 1.15),
            _ => (MONO, 0.98),
        };
        let size = n.font_size * scale;
        let mut editor = Editor::new(win, Kind::Rich, look(Look::note(fonts, size), &n.color));
        editor.load(&n.text, |path| Some(Picture::open(path, images.full_path(path)?)));
        win.show();
        Note {
            win,
            title: n.heading.clone(),
            color: n.color.clone(),
            opacity: n.opacity,
            title_look: TextStyle::new(fonts, (size * 0.95).max(12.0)).weight(BOLD),
            footer: ("01/12/2026 10:04 SA".into(), TextStyle::new(fonts, (size * 0.86).clamp(10.5, 14.0))),
            star: n.is_important,
            editor,
            drag: None,
        }
    }

    fn body(&self) -> Rect {
        Rect::at(Point::default(), self.win.size()).inset(12.0)
    }

    fn event(&mut self, e: &Event) -> bool {
        match e {
            Event::Activated | Event::Deactivated => {
                self.editor.set_focus(matches!(e, Event::Activated));
                self.win.invalidate();
                return true;
            }
            Event::MouseDown { at, button: Button::Left, .. } if at.y < 46.0 => {
                self.win.capture_mouse();
                self.drag = Some(*at);
                return true;
            }
            Event::MouseMove { .. } if self.drag.is_some() => {
                let from = self.drag.expect("checked");
                let (now, scale) = (opennote_ui::input::cursor(), self.win.scale());
                self.win.move_to(opennote_ui::PixelPoint { x: now.x - (from.x * scale) as i32, y: now.y - (from.y * scale) as i32 });
                return true;
            }
            Event::MouseUp { button: Button::Left, .. } if self.drag.take().is_some() => {
                self.win.release_mouse();
                return true;
            }
            Event::MouseUp { button: Button::Right, .. } => {
                self.menu().open(self.win, At::Mouse);
                return true;
            }
            Event::CloseRequested => self.win.destroy(),
            _ => {}
        }
        let reply = self.editor.event(e);
        if let Reply::DragOut(data) = &reply {
            let (data, win) = (data.clone(), self.win);
            outside(move || data.drag(), move |g: &mut Gallery, effect| {
                if let Some(n) = g.notes.iter_mut().find(|n| n.win == win) {
                    n.editor.drag_finished(effect);
                }
            });
        }
        reply.handled()
    }

    /// Most of what the app's note menus have.
    fn menu(&self) -> Menu {
        let win = self.win;
        let on = move |f: fn(&mut Note)| {
            move |g: &mut Gallery| {
                if let Some(n) = g.notes.iter_mut().find(|n| n.win == win) {
                    f(n);
                    n.win.invalidate();
                }
            }
        };
        let colors = palette::COLORS.iter().map(|c| {
            let hex = c.hex;
            let paint = move |cv: &Canvas, r: Rect| {
                let r = Rect::new(r.x, r.y, 18.0, 18.0);
                cv.fill_round(r, 5.0, color(palette::parse_rgb(hex), 255));
                cv.fill_round(Rect { h: 5.0, ..r }, Corners::top(5.0), color(palette::strip(hex), 255));
                cv.border(r, 5.0, 1.0, Color(0x28000000), Color::CLEAR);
            };
            MenuButton::new(c.name, paint, move |g: &mut Gallery| {
                if let Some(n) = g.notes.iter_mut().find(|n| n.win == win) {
                    n.set_color(hex);
                }
            })
        });
        let tint = move |g: &mut Gallery, v: f64| {
            if let Some(n) = g.notes.iter_mut().find(|n| n.win == win) {
                n.opacity = v;
                n.win.invalidate();
            }
        };
        let text_colors = palette::TEXT_COLORS.iter().fold(Menu::new(), |m, c| {
            let tag = c.tag;
            m.item(Item::new(c.name, on(|_| {})).icon(Icon::Swatch(color(palette::parse_rgb(c.hex), 255))).keys(if tag == "red" { "Ctrl+H" } else { "" }))
        });
        let selected = !self.editor.selection().is_empty();
        Menu::new()
            .item(Item::buttons(Size::new(22.0, 18.0), 176.0, colors.collect()))
            .item(Item::slider(0.2..=1.0, self.opacity, "Ctrl+[ and Ctrl+]", |v| format!("Glass tint {:.0}%", v * 100.0), tint))
            .separator()
            .item(Item::new("Bold", on(|n| n.editor.toggle_bold())).keys("Ctrl+B"))
            .item(Item::new("Italic", on(|n| n.editor.toggle_italic())).keys("Ctrl+I"))
            .item(Item::new("Strikethrough", on(|n| n.editor.toggle_strike())).keys("Ctrl+Shift+X"))
            .item(Item::submenu("Text color", text_colors))
            .separator()
            .item(Item::new("Cut", on(|n| n.editor.cut())).keys("Ctrl+X").enabled(selected))
            .item(Item::new("Copy", on(|n| {
                n.editor.copy();
            })).keys("Ctrl+C").enabled(selected))
            .item(Item::new("Lock editing", on(|n| n.editor.read_only = !n.editor.read_only)).keys("Ctrl+L").checked(self.editor.read_only))
            .item(Item::new("Checklist item", on(|n| n.editor.toggle_checklist())).keys("Ctrl+Enter"))
    }

    fn set_color(&mut self, hex: &str) {
        self.color = hex.into();
        self.editor.set_look(look(*self.editor.look(), hex));
        self.win.invalidate();
    }

    /// NoteWindow.xaml, layer by layer.
    fn paint(&mut self, c: &Canvas) {
        let dark = palette::is_dark(&self.color);
        let paper = palette::parse_rgb(&self.color);
        let (ink, strip) = (palette::ink(&self.color), palette::strip(&self.color));
        let alpha = (self.opacity * 255.0).round() as u8;
        let (white, black) = ((255, 255, 255), (0, 0, 0));
        let r = self.body();
        let active = self.win.active();

        let strength = ((self.opacity - 0.3) / 0.6).clamp(0.25, 1.0) as f32 * if active { 0.28 } else { 0.17 };
        let (depth, blur) = if active { (5.0, 20.0) } else { (3.0, 12.0) };
        let shade = if dark { Color::BLACK } else { Color::hex(0x2A2410) };
        c.shadow(r.offset(0.0, depth), 14.0, blur, shade.fade(strength * alpha as f32 / 255.0));
        c.fill_round(r, 14.0, color(paper, alpha));
        let shine = if dark { 0.45 } else { 1.0 };
        let light = |a: f64| Color::argb((a * shine) as u8, 255, 255, 255);
        let sheen = [(0.0, light(0x70 as f64)), (0.28, Color(0x1AFFFFFF)), (0.6, Color(0x00FFFFFF)), (1.0, Color(0x12FFFFFF))];
        c.fill_round(r, 14.0, Brush::Linear(Point::new(0.0, 0.0), Point::new(0.35, 1.0), &sheen));

        let header = Rect { h: c.snap(34.0), ..r };
        let line = c.line_width(1.0);
        c.fill_round(header.pad(0.0, 0.0, 0.0, line), Corners::top(14.0), color(strip, (alpha as f64 * 0.55) as u8));
        let under = Rect::new(r.x, header.bottom() - line, r.w, line);
        c.fill_rect(under, color(if dark { white } else { ink }, if dark { 0x22 } else { 0x14 }));
        let title = Text::new(&self.title, &self.title_look, Fit::Trim(r.w - 120.0));
        c.text(&title, Point::new(r.x + 28.0, c.snap(r.y + (33.0 - title.size.h) / 2.0)), color(ink, 255).fade(0.9));

        let footer = Text::single(&self.footer.0, &self.footer.1);
        let bottom = c.snap(r.bottom() - 7.0 - footer.size.h);
        self.editor.set_rect(Rect::new(r.x, header.bottom(), r.w, bottom - header.bottom()));
        self.editor.paint(c);
        c.text(&footer, Point::new(r.x + 15.0, bottom), color(ink, 255).fade(0.5));

        let edge = if dark { color(black, 0x66) } else { color(palette::mix(paper, black, 0.55), 0x2E) };
        c.border(r, 14.0, 1.0, edge, Color::CLEAR);
        let rim = [(0.0, light(0xD9 as f64)), (0.45, Color(0x33FFFFFF)), (1.0, Color(0x4DFFFFFF))];
        c.border(r.inset(1.0), 13.0, 1.0, Brush::Linear(Point::new(0.0, 0.0), Point::new(0.0, 1.0), &rim), Color::CLEAR);

        if !self.star {
            // scaled 0.68 around the middle of its 31 DIP box, then moved by 8,10
            let star = Path::parse(STAR).uniform(Size::new(25.0, 25.0), 1.9);
            c.translate(0.0 + 3.5 + 8.0, 0.0 + 3.5 + 10.0, |c| c.scaled(0.68, 0.68, Point::new(15.5, 15.5), |c| {
                c.translate(3.0, 3.0, |c| c.stroke_path(&star, color(ink, 255).fade(0.7), Pen { joins: true, ..Pen::new(1.9) }))
            }));
        }
    }
}

const UI: TextStyle = TextStyle::new(UI_TEXT, 13.0);

/// One of each widget in an ordinary window.
struct Widgets {
    win: WinId,
    save: widgets::Button,
    close: widgets::Button,
    plain: widgets::Button,
    icon: widgets::Button,
    keep: CheckBox,
    language: ComboBox,
    search: TextBox,
    keys: TextBox,
    list: List,
    since: f64,
}

impl Widgets {
    fn open() -> Widgets {
        let place = Place::CenterInside(Size::new(420.0, 520.0));
        let win = WindowSpec { title: "Gallery: widgets", place, framed: true, resizable: true, tool: false, back: Color::hex(0xF3F3F3), min: Size::new(380.0, 480.0), ..Default::default() }.create();
        let mut list = List::new(BarLook::Thin(Color::BLACK));
        list.set_rows(vec![26.0; 10_000]);
        list.select(0);
        let mono = TextStyle::new("Consolas", 12.5);
        let mut keys = TextBox::new(win, Kind::Plain, Look { padding: [6.0, 5.0, 6.0, 5.0], ..Look::plain(mono) });
        keys.editor.set_text(&(1..=9).map(|i| format!("AIza-not-a-key-{}", "0123456789".repeat(i))).collect::<Vec<_>>().join("\n"));
        let tip = |b: widgets::Button, tip: &str| widgets::Button { tip: tip.into(), ..b };
        win.show();
        Widgets {
            win,
            save: tip(widgets::Button::new("Check and save", Skin::yellow(UI)), "A yellow button"),
            close: widgets::Button::new("Close", Skin::white(UI)),
            plain: widgets::Button::new("WPF", Skin { padding: [12.0, 4.0, 12.0, 4.0], ..Skin::classic(UI) }),
            icon: widgets::Button::icon('\u{E74D}', 12.0, Color::hex(0x444444), "Delete permanently"),
            keep: CheckBox::new("Let AI agents on this PC work with my notes", UI, true),
            language: ComboBox::new(["English", "Tiếng Việt", "中文", "Español", "日本語", "한국어", "Français"].map(String::from).to_vec(), 1, UI),
            search: TextBox::new(win, Kind::Line, Look { padding: [2.0, 3.0, 2.0, 3.0], ..Look::plain(UI) }),
            keys,
            list,
            since: time::now(),
        }
    }

    fn event(&mut self, e: &Event) -> bool {
        let win = self.win;
        if self.close.event(win, e) || matches!(e, Event::CloseRequested) {
            win.destroy();
            return true;
        }
        self.save.event(win, e);
        self.plain.event(win, e);
        self.icon.event(win, e);
        self.keep.event(win, e);
        self.language.event(win, e, |g: &mut Gallery, i| {
            if let Some(w) = &mut g.widgets {
                w.language.selected = i;
                w.win.invalidate();
            }
        });
        if let Event::MouseDown { at, .. } = e {
            self.list.focused = self.list.rect.contains(*at);
            self.language.focused = self.language.press.rect.contains(*at);
            for b in [&mut self.search, &mut self.keys] {
                b.editor.set_focus(b.rect().contains(*at));
            }
            win.invalidate();
        }
        self.list.event(win, e);
        self.search.event(e).handled() | self.keys.event(e).handled()
    }

    fn paint(&mut self, c: &Canvas) {
        let w = c.size().w;
        let mut x = 16.0;
        for b in [&mut self.save, &mut self.close, &mut self.plain, &mut self.icon] {
            let s = b.size();
            b.set_rect(Rect::new(x, 16.0, s.w, s.h));
            b.paint(c);
            x += s.w + 8.0;
        }
        self.keep.press.rect = Rect::at(Point::new(16.0, 62.0), self.keep.size());
        self.keep.paint(c);
        self.language.press.rect = Rect::new(16.0, 90.0, 180.0, self.language.height());
        self.language.paint(c);
        self.search.set_rect(Rect::new(210.0, 90.0, w - 226.0, 25.0));
        self.search.paint(c);
        self.keys.set_rect(Rect::new(16.0, 128.0, w - 32.0, 96.0));
        self.keys.paint(c);
        widgets::progress(c, Rect::new(16.0, 236.0, w - 32.0, 3.0), 0.4, Color::hex(0xD9A400), Color(0x14000000));
        if self.keep.checked && time::now() - self.since < 3000.0 {
            widgets::waiting(c, Rect::new(16.0, 246.0, w - 32.0, 3.0), self.since, Color::hex(0xD9A400), Color(0x14000000));
        }
        self.list.rect = Rect::new(16.0, 260.0, w - 32.0, c.size().h - 276.0);
        self.list.arrange();
        self.list.paint(c, |c, i, r, s| {
            let back = if s.selected { Color::WHITE } else if s.hot { Color::hex(0xE9E9E9) } else { Color::CLEAR };
            c.fill_round(r.pad(0.0, 1.0, 0.0, 1.0), 6.0, back);
            c.label(&format!("Row {} of ten thousand, and it ends with three dots when it is too long for the list", i + 1), &UI, r.pad(10.0, 0.0, 10.0, 0.0), Align::Start, Color::hex(0x1F1F1F));
        });
    }
}

struct Gallery {
    notes: Vec<Note>,
    widgets: Option<Widgets>,
}

impl Application for Gallery {
    fn event(&mut self, win: WinId, e: &Event) -> bool {
        match e {
            Event::KeyDown { key: Key::ESC, mods: Mods::NONE, .. } => quit(),
            Event::Destroyed => {
                self.notes.retain(|n| n.win != win);
                self.widgets.take_if(|w| w.win == win);
                if self.notes.is_empty() && self.widgets.is_none() {
                    quit();
                }
                return true;
            }
            _ => {}
        }
        if let Some(w) = self.widgets.as_mut().filter(|w| w.win == win) {
            return w.event(e);
        }
        self.notes.iter_mut().find(|n| n.win == win).is_some_and(|n| n.event(e))
    }

    fn paint(&mut self, win: WinId, c: &Canvas) {
        if let Some(w) = self.widgets.as_mut().filter(|w| w.win == win) {
            return w.paint(c);
        }
        if let Some(n) = self.notes.iter_mut().find(|n| n.win == win) {
            n.paint(c);
        }
    }
}

/// Two notes to play with, one with a picture.
fn sample(folder: &std::path::Path) {
    let name = "0123456789abcdef0123456789abcdef.png";
    let mut p = Pixels::new(640, 360);
    for (i, px) in p.data.chunks_exact_mut(4).enumerate() {
        let (x, y) = (i % 640, i / 640);
        px.copy_from_slice(&[(x * 255 / 640) as u8, (y * 255 / 360) as u8, ((x / 40 + y / 40) % 2 * 140 + 60) as u8, 255]);
    }
    let text = |lines: &[&str]| lines.join("\\r\\n");
    let one = text(&["☐ Milk", "☑ Bread {s}and butter{/s}", "Right click, drag, type **bold** *italic* {red}red{/}", "tiếng Việt, 日本語"]);
    let two = text(&["A picture is one big character:", &format!("![image](images/{name})"), "below it"]);
    let json = format!(
        r##"{{"notes":[{{"heading":"Shopping","text":"{one}","x":100,"y":120,"width":355,"height":330}},
        {{"heading":"With a picture","text":"{two}","color":"#D2E9FF","x":480,"y":120,"width":420,"height":430}}]}}"##
    );
    std::fs::create_dir_all(folder.join("images")).expect("a folder");
    std::fs::write(folder.join("images").join(name), p.to_png().expect("png")).expect("a picture");
    std::fs::write(folder.join("notes.json"), json).expect("notes");
}

/// Just enough of notes.json for the pictures, without depending on the app's own reader.
mod serde_note {
    use serde_json::Value;

    pub struct Note {
        pub heading: String,
        pub text: String,
        pub color: String,
        pub font: String,
        pub font_size: f32,
        pub opacity: f64,
        pub is_important: bool,
        pub x: i32,
        pub y: i32,
        pub width: i32,
        pub height: i32,
    }

    pub fn read(file: &std::path::Path) -> Vec<Note> {
        let text = std::fs::read_to_string(file).expect("notes.json");
        let all: Value = serde_json::from_str(&text).expect("JSON");
        let notes = all["notes"].as_array().cloned().unwrap_or_default();
        notes
            .iter()
            .map(|n| {
                let s = |k: &str, or: &str| n[k].as_str().unwrap_or(or).to_string();
                let i = |k: &str| n[k].as_i64().unwrap_or(0) as i32;
                Note {
                    heading: s("heading", ""),
                    text: s("text", ""),
                    color: s("color", "#FFF1A6"),
                    font: s("font", "Mono"),
                    font_size: n["fontSize"].as_f64().unwrap_or(14.0) as f32,
                    opacity: n["opacity"].as_f64().unwrap_or(0.9),
                    is_important: n["isImportant"].as_bool().unwrap_or(false),
                    x: i("x"),
                    y: i("y"),
                    width: i("width"),
                    height: i("height"),
                }
            })
            .collect()
    }
}

fn main() {
    let mut args = std::env::args().skip(1);
    let given = args.next().map(PathBuf::from);
    let seconds: Option<f64> = args.next().and_then(|s| s.parse().ok());
    run(|| {
        let folder = given.clone().unwrap_or_else(|| std::env::temp_dir().join("opennote-gallery"));
        if given.is_none() {
            sample(&folder);
        }
        let images = ImageStore::new(&folder);
        let notes: Vec<_> = serde_note::read(&folder.join("notes.json")).iter().map(|n| Note::open(n, &images)).collect();
        if let Some(s) = seconds {
            time::timer::<Gallery>((WinId::NONE, "close"), s * 1000.0, |_| quit());
        }
        std::thread::spawn(|| post(|g: &mut Gallery| println!("{} notes", g.notes.len())));
        Gallery { notes, widgets: given.is_none().then(Widgets::open) }
    });
}
