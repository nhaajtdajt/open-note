//! Shows what the toolkit can do: notes of glass with the editor in them, and the widgets. Also used
//! to compare with the original: give it the folder of a notes.json and it shows those notes.
//!
//!     cargo run --example gallery -- <data folder> [seconds until it closes]

use opennote_core::palette::{self, Rgb};
use opennote_core::ImageStore;
use opennote_ui::editor::{Attachment, Editor, Embed, Kind, Look, Reply};
use opennote_ui::gfx::*;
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

struct Note {
    win: WinId,
    title: String,
    color: String,
    opacity: f64,
    title_look: TextStyle,
    footer: (String, TextStyle),
    star: bool,
    editor: Editor,
    drag: Option<(Point, PixelRect)>,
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
        let ink = color(palette::ink(&n.color), 255);
        let dark = palette::is_dark(&n.color);
        let end = if dark { (255, 255, 255) } else { (0, 0, 0) };
        let look = Look { ink, dark, selection: color(palette::mix(palette::strip(&n.color), end, 0.35), 255).fade(0.35), ..Look::note(fonts, size) };
        let mut editor = Editor::new(win, Kind::Rich, look);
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
                self.drag = Some((*at, self.win.bounds()));
                return true;
            }
            Event::MouseMove { .. } if self.drag.is_some() => {
                let (from, place) = self.drag.expect("checked");
                let (now, scale) = (opennote_ui::input::cursor(), self.win.scale());
                self.win.move_to(opennote_ui::PixelPoint { x: now.x - (from.x * scale) as i32, y: now.y - (from.y * scale) as i32 });
                let _ = place;
                return true;
            }
            Event::MouseUp { button: Button::Left, .. } if self.drag.take().is_some() => {
                self.win.release_mouse();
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

struct Gallery {
    notes: Vec<Note>,
}

impl Application for Gallery {
    fn event(&mut self, win: WinId, e: &Event) -> bool {
        if let Event::KeyDown { key: Key::ESC, mods: Mods::NONE, .. } = e {
            quit();
        }
        if let Event::Destroyed = e {
            self.notes.retain(|n| n.win != win);
        }
        self.notes.iter_mut().find(|n| n.win == win).is_some_and(|n| n.event(e))
    }

    fn paint(&mut self, win: WinId, c: &Canvas) {
        if let Some(n) = self.notes.iter_mut().find(|n| n.win == win) {
            n.paint(c);
        }
    }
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
    let folder = PathBuf::from(args.next().expect("a data folder (rust/tools/mkdata.py makes one)"));
    let seconds: Option<f64> = args.next().and_then(|s| s.parse().ok());
    run(|| {
        let images = ImageStore::new(&folder);
        let notes = serde_note::read(&folder.join("notes.json"));
        if let Some(s) = seconds {
            time::timer::<Gallery>((WinId::NONE, "close"), s * 1000.0, |_| quit());
        }
        std::thread::spawn(|| post(|g: &mut Gallery| println!("{} notes", g.notes.len())));
        Gallery { notes: notes.iter().map(|n| Note::open(n, &images)).collect() }
    });
}
