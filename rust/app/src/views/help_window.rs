//! Views/HelpWindow.xaml + .xaml.cs: the how-to card.
use crate::app::App;
use crate::views::View;
use opennote_core::ui::{self, t, t_with};
use opennote_core::{AgentCommands, AppSettings, Language};
use opennote_ui::data::DataOut;
use opennote_ui::editor::{Kind, Look};
use opennote_ui::gfx::*;
use opennote_ui::menu::{self, At, Item, Menu};
use opennote_ui::widgets::{Button, CheckBox, Skin, TextBox};
use opennote_ui::{outside, time, Anim, Cursor, Ease, Event, Key, PixelRect, Place, WinId, WindowSpec};
use std::cell::Cell;
use std::rc::Rc;

const BODY: TextStyle = TextStyle::new(UI_TEXT, 13.5).display();
const PILL_TEXT: TextStyle = TextStyle::new(UI_TEXT, 13.0).weight(SEMIBOLD).display();
const HEADING: TextStyle = TextStyle::new("Segoe UI Variable Display, Segoe UI", 17.0).weight(SEMIBOLD).display();
const INK: Color = Color::hex(0x3A3128);
const OLIVE: Color = Color::hex(0x4A5E32);
const ADDRESS: &str = "nhatdat2905@gmail.com";
const SONG: &str = "https://www.youtube.com/watch?v=Fdcw4Mby2RI&list=RDFdcw4Mby2RI&start_radio=1";
const PROMPT_KEYS: [&str; 2] = ["copy ask", "copy learn"];
const INTRO: &str = "AI agents that can run commands on this PC (Claude Code, Codex, Cursor…) can read your notes and add new ones. Start your request with one of these:";
const ASK: &str = "My PC runs Open Note, a sticky notes app. Run the command opennote-ai to see how to use it, then:";
const LEARN: &str = "My PC runs Open Note, a sticky notes app. Run the command opennote-ai, read all my notes, then save a short description of how I write notes with opennote-ai style --set.";
const STYLE: &str = "My note style (AI agents follow it; empty: the default below)";
const TIPS: &str = "Drag a note by its top bar · hold it over another note to make it a tab there · throw it on the bin to archive · ☆ marks it important · with {0} on, notes turn see-through while you use other apps; click one to bring them back.";
const FEEDBACK: &str = "If you have any thoughts or feedback, I'd love to hear from you at {0}, call me Gem or NhatDat <3";

fn rounded(v: f32, scale: f32) -> f32 { (v * scale).round_ties_even() / scale }

fn pill() -> Skin {
    let rest = (Color(0x14FFFFFF), Color(0x994A5E32));
    let hot = (Color(0x26FFFFFF), OLIVE);
    Skin { text: PILL_TEXT, ink: OLIVE, rest, hot, held: hot, corner: 10.0, width: 1.0,
        padding: [10.0, 2.0, 10.0, 3.0], focus_line: None, cursor: Cursor::Hand, left: false }
}

struct Art {
    scenery: Option<Image>,
    bag: Option<Image>,
    envelope: Option<Image>,
    shadow: Option<Image>,
    letter: Option<Image>,
}

impl Art {
    fn new(scale: f32) -> Self {
        let get = |bytes: &[u8], width: f32| Image::from_bytes(bytes, (width * scale).ceil().max(1.0) as u32).ok();
        let paper = get(include_bytes!("../../../../src/OpenNote/Assets/help/paper.png"), 772.0);
        let daisies = get(include_bytes!("../../../../src/OpenNote/Assets/help/daisies.png"), 196.0);
        let bouquet = get(include_bytes!("../../../../src/OpenNote/Assets/help/bouquet.png"), 166.0);
        let heart = get(include_bytes!("../../../../src/OpenNote/Assets/help/heart.png"), 72.0);
        let title = get(include_bytes!("../../../../src/OpenNote/Assets/help/title.png"), 270.0);
        let q = |v| rounded(v, scale);
        let pixels = draw_pixels(Size::new(840.0, 670.4), scale, |c| {
            let r = Rect::new(q(34.0), q(34.0), q(772.0), q(614.0));
            if let Some(paper) = &paper {
                c.mask(paper, r, |c| {
                    c.image(paper, r);
                    let (dw, dh) = (q(196.0), q(196.0 * 610.0 / 440.0));
                    paint_image(c, &daisies, Rect::new(r.right() - dw, r.bottom() - dh, dw, dh));
                    let bw = q(166.0);
                    let bh = q(bw * 522.0 / 440.0);
                    paint_image(c, &bouquet, Rect::new(r.x, r.bottom() - bh, bw, bh));
                });
            }
            let r = Rect::new(q(756.0), q(6.0), q(72.0), q(72.0 * 163.0 / 180.0));
            c.rotated(12.0, r.center(), |c| paint_image(c, &heart, r));
            paint_image(c, &title, Rect::new(q(196.0), q(56.0), q(270.0), q(270.0 * 80.0 / 520.0)));
        });
        Self { scenery: Image::new(&pixels).ok(),
            bag: get(include_bytes!("../../../../src/OpenNote/Assets/help/bag.png"), 140.0),
            envelope: get(include_bytes!("../../../../src/OpenNote/Assets/help/envelope.png"), 66.0),
            shadow: get(include_bytes!("../../../../src/OpenNote/Assets/help/letter-shadow.png"), 408.0),
            letter: get(include_bytes!("../../../../src/OpenNote/Assets/help/letter-card.jpg"), 360.0) }
    }
}

fn paint_image(c: &Canvas, image: &Option<Image>, rect: Rect) { if let Some(image) = image { c.image(image, rect); } }

struct HelpWindow {
    win: WinId,
    settings: AppSettings,
    fit: f32,
    art: Art,
    language: &'static Language,
    ai: bool,
    letter: bool,
    discovered: bool,
    closing: bool,
    edited: bool,
    style: TextBox,
    allow: CheckBox,
    ai_button: Button,
    language_button: Button,
    copies: [Button; 2],
    copied: [Rc<Cell<bool>>; 2],
    listen: Button,
    song_copied: Rc<Cell<bool>>,
    prompts: [Rect; 2],
    labels: Vec<(Text, Point, Color)>,
    since: f64,
    appear: Anim,
    pop: Anim,
    letter_pop: Anim,
    letter_alpha: Anim,
    hover: Anim,
    letter_hot: bool,
}

/// Makes the window (hidden; the app shows it) and gives it to the app. `Event::CloseRequested` closes it, once.
pub fn open(app: &mut App) -> WinId {
    let view = HelpWindow::new(&app.notes.settings);
    let win = view.win;
    app.add_view(win, Box::new(view));
    win
}

fn fit_to_area(size: Size, area: Size) -> f32 {
    ((area.w - 16.0) / size.w).min((area.h - 16.0) / size.h).clamp(0.01, 1.0)
}

fn style_to_save(edited: bool, typed: &str, current: &str) -> Option<String> {
    (edited && typed.trim() != current.trim()).then(|| typed.trim().to_owned())
}

fn finish_listen(win: WinId, copied: &Cell<bool>, opened: bool) {
    if !opened && win.exists() && DataOut::text(SONG).copy() {
        copied.set(true);
        win.invalidate();
    }
}

fn sway(ms: f64) -> f32 {
    let t = (ms.max(0.0) / 2200.0) % 2.0;
    (-2.5 + 5.0 * Ease::SineInOut.at(if t <= 1.0 { t } else { 2.0 - t })) as f32
}

fn nudge(ms: f64) -> f32 {
    let ms = ms.max(0.0) % 4000.0;
    let (mut last, mut angle) = (0.0, -12.0);
    for (end, to) in [(2800.0, -12.0), (3000.0, -21.0), (3250.0, -3.0), (3450.0, -16.0), (3650.0, -12.0)] {
        if ms <= end { return (angle + (to - angle) * Ease::SineOut.at((ms - last) / (end - last))) as f32; }
        (last, angle) = (end, to);
    }
    -12.0
}

fn swing_tick(win: WinId) {
    time::timer((win, "help sway"), 1000.0 / 15.0, move |_: &mut App| {
        if win.visible() && time::animations_on() { win.invalidate(); swing_tick(win); }
    });
}

fn unrotate(at: Point, degrees: f32, pivot: Point) -> Point {
    let (s, c) = (-degrees).to_radians().sin_cos();
    let (x, y) = (at.x - pivot.x, at.y - pivot.y);
    Point::new(pivot.x + x * c - y * s, pivot.y + x * s + y * c)
}

fn map_event(e: &Event, map: impl Fn(Point) -> Point) -> Event {
    let mut e = e.clone();
    match &mut e {
        Event::MouseMove { at, .. } | Event::MouseDown { at, .. } | Event::MouseUp { at, .. } | Event::Wheel { at, .. }
        | Event::DragOver { at, .. } | Event::Drop { at, .. } => *at = map(*at),
        _ => {}
    }
    e
}

impl HelpWindow {
    fn new(settings: &AppSettings) -> Self {
        let win = WindowSpec { title: t("Open Note: how to use"), place: Place::Center(Size::new(840.0, 670.0)),
            topmost: true, ..Default::default() }.create();
        let areas: Vec<_> = opennote_platform::displays::work_areas().iter().map(|r| PixelRect::new(r.x, r.y, r.width, r.height)).collect();
        let mut fit = 1.0;
        if !areas.is_empty() {
            let area = opennote_core::screen_math::area_for(opennote_ui::input::cursor(), &areas);
            let b = win.bounds();
            fit = fit_to_area(Size::new(b.width as f32, b.height as f32), Size::new(area.width as f32, area.height as f32));
            let (w, h) = ((b.width as f32 * fit) as i32, (b.height as f32 * fit) as i32);
            win.set_bounds(PixelRect::new(area.x + (area.width - w) / 2, area.y + (area.height - h) / 2, w, h));
        }
        let mut style = TextBox::new(win, Kind::Plain, Look { ink: INK, padding: [4.0, 3.0, 4.0, 3.0], wrap: true, ..Look::plain(BODY) });
        style.line = Color(0x664A5E32); style.back = Color(0x33FFFFFF); style.editor.max_len = 4000;
        style.editor.set_text(&settings.note_style); style.editor.take_changed();
        let mut allow = CheckBox::new(t("Let AI agents read and add notes"), BODY, settings.allow_agents);
        allow.ink = INK; allow.cursor = Cursor::Hand;
        let skin = Skin { text: TextStyle::new("Sitka Text, Georgia", 13.5).display(), ink: Color::hex(0x1D3E86),
            rest: (Color(0x0F1D3E86), Color(0x801D3E86)), hot: (Color(0x261D3E86), Color::hex(0x1D3E86)),
            held: (Color(0x261D3E86), Color::hex(0x1D3E86)), corner: 11.0, padding: [10.0, 2.0, 11.0, 3.0], ..pill() };
        let mut view = Self { win, settings: settings.clone(), fit, art: Art::new(win.scale()), language: ui::current(), ai: false,
            letter: false, discovered: false, closing: false, edited: false, style, allow,
            ai_button: Button::new("", pill()), language_button: Button::new("", pill()),
            copies: [Button::new(t("Copy"), pill()), Button::new(t("Copy"), pill())], copied: [Rc::default(), Rc::default()],
            listen: Button::new("", skin), song_copied: Rc::default(), prompts: [Rect::default(); 2], labels: vec![], since: 0.0,
            appear: Anim::fixed(if time::animations_on() { 0.0 } else { 1.0 }), pop: Anim::fixed(1.0),
            letter_pop: Anim::fixed(1.0), letter_alpha: Anim::fixed(1.0),
            hover: Anim::fixed(1.0), letter_hot: false };
        draw_pixels(Size::new(1.0, 1.0), win.scale(), |_| view.fill());
        view
    }

    fn q(&self, v: f32) -> f32 { rounded(v, self.win.scale()) }
    fn height(&self) -> f32 { self.win.size().h / self.fit }

    fn label(&mut self, text: &str, style: TextStyle, x: f32, y: f32, fit: Fit, ink: Color) -> f32 {
        let text = Text::new(text, &style, fit);
        let h = self.q(text.size.h);
        self.labels.push((text, Point::new(self.q(x), self.q(y)), ink));
        h
    }

    fn fill(&mut self) {
        self.labels.clear();
        self.language = ui::current();
        self.ai_button.text = t(if self.ai { "← Shortcuts" } else { "AI agents" }).into();
        self.language_button.text = format!("{}  ▾", self.language.native_name);
        self.listen.text = if self.song_copied.get() { t("Copied ✓").into() } else { t_with("♪ Listen to {0}", &["Locked Away"]) };
        self.listen.tip = t("Opens the song on YouTube").into();
        for i in 0..2 { self.copies[i].text = t(if self.copied[i].get() { "Copied ✓" } else { "Copy" }).into(); }
        let (ai, language) = (self.ai_button.size(), self.language_button.size());
        let h = self.q(ai.h.max(language.h));
        self.language_button.set_rect(Rect::new(self.q(744.0 - language.w), self.q(68.0), self.q(language.w), h));
        self.ai_button.set_rect(Rect::new(self.q(744.0 - language.w - 6.0 - ai.w), self.q(68.0), self.q(ai.w), h));
        self.label(t("your sticky notes, and the keys that move them"), BODY.italic(), 202.0, 104.0, Fit::Single, Color(0xB33A3128));
        if self.ai { self.fill_ai(); } else { self.fill_keys(); }
        let feedback = t_with(FEEDBACK, &[ADDRESS]);
        let mut text = Text::new(&feedback, &BODY.line_height(19.0), Fit::Wrap(428.0));
        if let Some(at) = feedback.find(ADDRESS) {
            let start = feedback[..at].encode_utf16().count();
            text = text.weight(start..start + ADDRESS.len(), SEMIBOLD).color(start..start + ADDRESS.len(), OLIVE);
        }
        let y = self.q(self.height() - 92.0 - self.q(text.size.h));
        self.labels.push((text, Point::new(self.q(196.0), y), Color(0xE63A3128)));
        let hint = t(if self.ai { "Esc or a click outside closes it; your note style is saved" } else { "Click anywhere or press Esc to close" });
        let style = TextStyle::new(UI_TEXT, 12.0).italic().display();
        self.label(hint, style, 212.0, self.height() - 44.0 - self.q(Text::single(hint, &style).size.h), Fit::Single, Color(0x993A3128));
        let size = self.listen.size();
        self.listen.set_rect(Rect::new(self.q(44.0), self.q(452.0), self.q(size.w), self.q(size.h)));
    }

    fn fill_keys(&mut self) {
        let s = &self.settings;
        let anywhere = [(&s.new_note_hotkey, "New note"), (&s.toggle_all_hotkey, "Hide / show all notes"),
            (&s.notes_list_hotkey, "All notes and archive"), (&s.pick_notes_hotkey, "Choose notes to keep"),
            (&s.saved_notes_hotkey, "Show the kept notes"), (&s.api_keys_hotkey, "AI languages & keys"),
            (&s.fade_hotkey, "Fade notes in other apps"), (&s.help_hotkey, "This guide"), (&s.quit_hotkey, "Quit Open Note")]
            .map(|(k, v)| (k.clone(), v));
        self.rows(196.0, "Anywhere", &anywhere);
        let in_note = [("Ctrl+B / I", "Bold / italic"), ("Ctrl+H", "Text color"), ("Ctrl+Shift+X", "Strikethrough"),
            ("/-   />", "Bullet / checkbox"), ("Ctrl+ = / -", "Text size"), ("Ctrl+G", "Check or translate (AI)"),
            ("Ctrl+R", "Read aloud"), ("Ctrl+Shift+R", "Record voice"), ("Ctrl+Tab", "Next tab"),
            ("Ctrl+Shift+S", "Star: important"), ("Ctrl+W", "Close the note"), ("Ctrl+D", "Archive the note")].map(|(k, v)| (k.to_owned(), v));
        self.rows(498.0, "In a note", &in_note);
        self.label(&t_with(TIPS, &[&self.settings.fade_hotkey.replace('+', "\u{2060}+\u{2060}")]), BODY.line_height(19.0), 196.0, 448.0, Fit::Wrap(572.0), INK);
    }

    fn rows(&mut self, x: f32, title: &str, rows: &[(String, &str)]) {
        let key_style = TextStyle::new("Consolas", 14.0).weight(BOLD).display();
        let desc_style = TextStyle::new(UI_TEXT, 15.0).display();
        let column = rows.iter().filter(|(key, _)| !key.trim().is_empty())
            .map(|(key, _)| Text::single(key, &key_style).size.w + 10.0).fold(112.0, f32::max);
        let column = self.q(column);
        let mut y = self.q(150.0) + self.label(t(title), HEADING, x, 150.0, Fit::Single, OLIVE) + self.q(4.0);
        for (key, what) in rows.iter().filter(|(key, _)| !key.trim().is_empty()) {
            let row = Text::single(key, &key_style).size.h.max(Text::single(t(what), &desc_style).size.h);
            self.label(key, key_style, x, y + self.q(0.5), Fit::Single, Color::hex(0x6B4E3D));
            self.label(t(what), desc_style, x + column, y + self.q(0.5), Fit::Trim((284.0 - column).max(0.0)), INK);
            y += self.q(row + 1.0);
        }
    }

    fn fill_ai(&mut self) {
        let width = self.q(586.0);
        let mut y = self.q(172.0);
        y += self.label(t(INTRO), BODY.line_height(19.0), 196.0, y, Fit::Wrap(width), INK) + self.q(6.0);
        let label_style = BODY.weight(SEMIBOLD);
        let label_width = self.q(["Ask", "Learn my style"].iter().map(|key| Text::single(t(key), &label_style).size.w + 8.0).fold(0.0, f32::max));
        for (i, (label, prompt)) in [("Ask", ASK), ("Learn my style", LEARN)].iter().enumerate() {
            let b = self.copies[i].size();
            let row_height = self.q(b.h.max(BODY.height() + 6.0));
            let bx = self.q(782.0 - b.w);
            self.copies[i].set_rect(Rect::new(bx, y, self.q(b.w), row_height));
            let r = Rect::new(self.q(196.0) + label_width, y, bx - self.q(6.0) - self.q(196.0) - label_width, row_height);
            self.prompts[i] = r;
            self.label(t(label), label_style, 196.0, y + (row_height - self.q(label_style.height())) / 2.0, Fit::Single, INK);
            self.label(t(prompt), BODY.italic(), r.x + self.q(8.0), y + self.q(3.0), Fit::Trim(r.w - self.q(16.0)), INK);
            y += row_height + self.q(if i == 0 { 4.0 } else { 8.0 });
        }
        y += self.label(t(STYLE), BODY.weight(SEMIBOLD), 196.0, y, Fit::Wrap(width), INK) + self.q(3.0);
        self.style.set_rect(Rect::new(self.q(196.0), y, width, self.q(128.0)));
        self.allow.text = t("Let AI agents read and add notes").into();
        self.allow.press.rect = Rect::new(self.q(196.0), y + self.q(134.0), width, self.allow.size().h);
    }

    fn show_letter(&mut self, show: bool) {
        self.letter = show;
        if show {
            self.discovered = true;
            self.letter_pop = Anim::new(0.85, 1.0, 170.0, Ease::QuarticOut);
            self.letter_alpha = Anim::new(0.0, 1.0, 170.0, Ease::QuarticOut);
        }
        self.win.invalidate();
    }

    fn start_entrance(&mut self) {
        self.since = time::now();
        self.appear = Anim::new(0.0, 1.0, 180.0, Ease::QuarticOut);
        self.pop = Anim::new(0.96, 1.0, 180.0, Ease::QuarticOut);
        if time::animations_on() { swing_tick(self.win); }
    }

    fn grow_letter(&mut self, hot: bool) {
        if self.letter_hot != hot {
            self.letter_hot = hot;
            self.hover.go(if hot { 1.15 } else { 1.0 }, 120.0, Ease::QuadOut);
            self.win.invalidate();
        }
    }

    fn copy_prompt(&mut self, i: usize, prompt: &str) {
        if DataOut::text(t(prompt)).copy() {
            self.copied[i].set(true);
            self.fill();
            self.win.invalidate();
            let (win, copied) = (self.win, self.copied[i].clone());
            time::timer((win, PROMPT_KEYS[i]), 1500.0, move |_: &mut App| { copied.set(false); win.invalidate(); });
        }
    }

    fn close(&mut self, app: &mut App) {
        if self.closing { return; }
        self.closing = true;
        if let Some(style) = style_to_save(self.edited, &self.style.editor.text(), &app.notes.settings.note_style) {
            app.change_settings(|s| s.note_style = style.clone());
        }
        self.edited = false;
        self.style.editor.set_focus(false);
        time::cancel((self.win, "help sway"));
        self.win.destroy();
    }

    fn tilt(&self) -> (f32, f32) {
        if !time::animations_on() { return (0.0, -12.0); }
        let elapsed = time::now() - self.since;
        (sway(elapsed), if self.discovered { -12.0 } else { nudge(elapsed) })
    }

    fn envelope_rect(&self) -> Rect { Rect::new(self.q(-32.0), self.q(96.0), self.q(66.0), self.q(66.0 * 389.0 / 340.0)) }

    fn hanger_hit(&self, at: Point) -> (bool, bool) {
        let (swing, tilt) = self.tilt();
        let at = unrotate(at.offset(-self.q(44.0), -self.q(2.0)), swing, Point::new(140.0 * 0.376, 0.0));
        if Rect::new(0.0, 0.0, self.q(140.0), self.q(140.0 * 432.0 / 340.0)).contains(at) { return (true, false); }
        let r = self.envelope_rect();
        let pivot = Point::new(r.x + r.w * 0.5, r.y + r.h * 0.3);
        let p = unrotate(at, tilt, pivot);
        let grow = self.hover.value() as f32;
        let letter = r.contains(Point::new(pivot.x + (p.x - pivot.x) / grow, pivot.y + (p.y - pivot.y) / grow));
        (letter, letter)
    }

    fn menu_point(&self, at: Point) -> Point {
        let p = unrotate(at.offset(-self.q(204.0), -self.q(64.0)), -2.5, Point::new(204.0, 258.0));
        let scale = self.letter_pop.value() as f32;
        Point::new(p.x / scale, p.y / scale)
    }
}

impl View for HelpWindow {
    fn event(&mut self, app: &mut App, e: &Event) -> bool {
        match e {
            Event::CloseRequested | Event::Destroyed => { self.close(app); return true; }
            Event::Deactivated if !menu::is_open() => { self.close(app); return true; }
            Event::Shown => self.start_entrance(),
            Event::Hidden => time::cancel((self.win, "help sway")),
            Event::KeyDown { key: Key::ESC, .. } => {
                if self.letter { self.show_letter(false); } else { self.close(app); } return true;
            }
            Event::ScaleChanged => { self.art = Art::new(self.win.scale()); self.fill(); }
            Event::SettingsChanged => {
                time::cancel((self.win, "help sway"));
                if time::animations_on() { swing_tick(self.win); }
            }
            _ => {}
        }
        if self.closing { return true; }
        let e = map_event(e, |p| Point::new(p.x / self.fit, p.y / self.fit));
        if self.language != ui::current() { self.settings = app.notes.settings.clone(); self.fill(); }
        if self.letter {
            let menu_event = map_event(&e, |p| self.menu_point(p));
            if self.listen.event(self.win, &menu_event) {
                let (win, copied) = (self.win, self.song_copied.clone());
                outside(|| opennote_platform::system::open(SONG).is_ok(), move |_: &mut App, opened| finish_listen(win, &copied, opened));
                return true;
            }
            if e.at().is_some_and(|p| Rect::new(0.0, 0.0, 408.0, 515.0).contains(self.menu_point(p))) { return true; }
        }
        if let Event::MouseMove { at, .. } = e {
            let (hanger, letter) = self.hanger_hit(at);
            self.grow_letter(letter);
            if hanger { self.win.set_cursor(Cursor::Hand); }
            if letter { self.win.tip(Rect::around(at, 10.0, 10.0), t("Open the letter")); }
        }
        if matches!(e, Event::MouseLeave) { self.grow_letter(false); }
        if self.ai_button.event(self.win, &e) {
            self.ai = !self.ai; self.style.editor.set_focus(false); self.allow.focused = false;
            self.fill(); self.win.invalidate(); return true;
        }
        if self.language_button.event(self.win, &e) {
            let win = self.win;
            let mut choices = Menu::new();
            for language in Language::all() {
                choices.push(Item::new(language.native_name, move |app: &mut App| {
                    if win.exists() { app.set_ui_language(language); win.activate(); win.invalidate(); }
                }).checked(language == ui::current()));
            }
            let r = self.language_button.press.rect;
            choices.open(win, At::Below(Rect::new(r.x * self.fit, r.y * self.fit, r.w * self.fit, r.h * self.fit)));
            return true;
        }
        if self.ai {
            for (i, prompt) in [ASK, LEARN].iter().enumerate() {
                if self.copies[i].event(self.win, &e) {
                    self.copy_prompt(i, prompt);
                    return true;
                }
                if let Event::MouseMove { at, .. } = e {
                    if self.prompts[i].contains(at) { self.win.tip(self.prompts[i], t(prompt)); }
                }
            }
            if let Event::KeyDown { key: Key::TAB, .. } = e {
                let on_style = !self.style.editor.focused();
                self.style.editor.set_focus(on_style); self.allow.focused = !on_style; self.win.invalidate(); return true;
            }
            if let Event::MouseDown { at, button: opennote_ui::Button::Left, .. } = e {
                self.style.editor.set_focus(self.style.rect().contains(at));
                self.allow.focused = self.allow.press.rect.contains(at);
            }
            if self.allow.event(self.win, &e) { app.change_settings(|s| s.allow_agents = self.allow.checked); return true; }
            let handled = self.style.event(&e).handled();
            if self.style.editor.take_changed() { self.edited = true; self.win.invalidate(); }
            if handled { return true; }
        }
        if let Event::MouseUp { at, button: opennote_ui::Button::Left, .. } = e {
            if self.hanger_hit(at).0 { self.show_letter(!self.letter); }
            else if self.letter { self.show_letter(false); }
            else if !self.ai { self.close(app); }
            return true;
        }
        false
    }

    fn paint(&mut self, c: &Canvas) {
        // Copy feedback expires without retaining the window in a timer closure.
        let copy_changed = self.copies.iter().enumerate().any(|(i, b)| b.text != t(if self.copied[i].get() { "Copied ✓" } else { "Copy" }));
        if self.language != ui::current() || copy_changed || (self.song_copied.get() && self.listen.text != t("Copied ✓")) { self.fill(); }
        let alpha = self.appear.get(); let scale = self.pop.get();
        c.scaled(self.fit, self.fit, Point::default(), |c| c.scaled(scale, scale, Point::new(420.0, self.height() / 2.0), |c| c.opacity(alpha, |c| {
            paint_image(c, &self.art.scenery, Rect::new(0.0, 0.0, 840.0, 670.4));
            if self.ai { for r in self.prompts { c.fill_round(r, 6.0, Color(0x1A4A5E32)); } }
            for (text, at, ink) in &self.labels { c.text(text, *at, *ink); }
            self.ai_button.paint(c); self.language_button.paint(c);
            if self.ai {
                for button in &self.copies { button.paint(c); }
                self.style.paint(c);
                if self.style.editor.is_empty() {
                    let r = self.style.rect().pad(8.0, 4.0, 8.0, 0.0);
                    let placeholder = Text::new(t(AgentCommands::DEFAULT_STYLE), &TextStyle::new(UI_TEXT, 12.5).line_height(16.0).display(), Fit::Wrap(r.w));
                    c.clip(Rect { h: 122.0, ..r }, |c| c.text(&placeholder, r.origin(), Color(0x803A3128)));
                }
                self.allow.paint(c);
            }
            let (swing, tilt) = self.tilt();
            c.translate(self.q(44.0), self.q(2.0), |c| c.rotated(swing, Point::new(140.0 * 0.376, 0.0), |c| {
                let r = self.envelope_rect(); let pivot = Point::new(r.x + r.w * 0.5, r.y + r.h * 0.3);
                let hover = self.hover.get();
                c.rotated(tilt, pivot, |c| c.scaled(hover, hover, pivot, |c| paint_image(c, &self.art.envelope, r)));
                paint_image(c, &self.art.bag, Rect::new(0.0, 0.0, self.q(140.0), self.q(140.0 * 432.0 / 340.0)));
            }));
            if self.letter {
                let pop = self.letter_pop.get(); let alpha = self.letter_alpha.get();
                c.translate(self.q(204.0), self.q(64.0), |c| c.rotated(-2.5, Point::new(204.0, 258.0), |c| c.scaled(pop, pop, Point::default(), |c| c.opacity(alpha, |c| {
                    paint_image(c, &self.art.shadow, Rect::new(0.0, self.q(6.0), self.q(408.0), self.q(515.0)));
                    paint_image(c, &self.art.letter, Rect::new(self.q(24.0), self.q(24.0), self.q(360.0), self.q(467.0)));
                    self.listen.paint(c);
                }))));
            }
        })));
    }
}

#[cfg(test)]
pub(super) fn picture_test() -> std::sync::MutexGuard<'static, ()> {
    #[link(name = "kernel32")]
    extern "system" { fn SetErrorMode(mode: u32) -> u32; }
    static PICTURES: std::sync::Mutex<()> = std::sync::Mutex::new(());
    let guard = PICTURES.lock().unwrap_or_else(|e| e.into_inner());
    unsafe { SetErrorMode(0x8003); }
    std::env::set_var("OPENNOTE_TEST_INPUT", "1");
    guard
}

#[cfg(test)]
pub(crate) fn save_picture(pixels: &Pixels, name: &str) {
    if let Some(folder) = std::env::var_os("OPENNOTE_PICTURES") {
        let path = std::path::Path::new(&folder).join(format!("{name}.png"));
        std::fs::write(path, pixels.to_png().unwrap()).unwrap();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn all_languages_and_every_picture_are_rendered() {
        let _pictures = picture_test();
        for language in Language::all() {
            ui::use_language(language);
            let mut view = HelpWindow::new(&AppSettings::default());
            assert!(view.art.scenery.is_some() && view.art.bag.is_some() && view.art.envelope.is_some() && view.art.shadow.is_some() && view.art.letter.is_some());
            view.since = time::now();
            view.appear.set(1.0);
            let pixels = draw_pixels(view.win.size(), view.win.scale(), |c| view.paint(c));
            save_picture(&pixels, &format!("rust-help-{}", language.code));
            view.ai = true;
            draw_pixels(Size::new(1.0, 1.0), view.win.scale(), |_| view.fill());
            assert!(view.style.rect().bottom() < view.height() - 92.0);
            let pixels = draw_pixels(view.win.size(), view.win.scale(), |c| view.paint(c));
            save_picture(&pixels, &format!("rust-ai-{}", language.code));
            view.ai = false; view.letter = true; view.discovered = true;
            draw_pixels(Size::new(1.0, 1.0), view.win.scale(), |_| view.fill());
            let pixels = draw_pixels(view.win.size(), view.win.scale(), |c| view.paint(c));
            save_picture(&pixels, &format!("rust-letter-{}", language.code));
            view.win.destroy();
        }
        ui::use_language(Language::english());
    }

    #[test]
    fn style_save_does_not_overwrite_a_style_changed_by_an_agent() {
        assert_eq!(style_to_save(false, "old", "agent's new style"), None);
        assert_eq!(style_to_save(true, " same \r\n", "same"), None);
        assert_eq!(style_to_save(true, " new \r\n", "old"), Some("new".into()));
        assert_eq!(style_to_save(true, "  ", "old"), Some(String::new()));
    }

    #[test]
    fn card_fits_small_screens_and_motion_returns_to_rest() {
        assert_eq!(fit_to_area(Size::new(1050.0, 838.0), Size::new(1920.0, 1040.0)), 1.0);
        let fit = fit_to_area(Size::new(1050.0, 838.0), Size::new(1366.0, 728.0));
        assert!((fit - 712.0 / 838.0).abs() < 0.0001);
        assert_eq!([sway(0.0), sway(2200.0), sway(4400.0)], [-2.5, 2.5, -2.5]);
        assert_eq!([nudge(2800.0), nudge(3000.0), nudge(3250.0), nudge(3650.0), nudge(4000.0)], [-12.0, -21.0, -3.0, -12.0, -12.0]);
    }

    #[test]
    fn help_motion_copy_and_listen_fallback() {
        use opennote_ui::data::Data;
        let _pictures = picture_test();
        let mut view = HelpWindow::new(&AppSettings::default());
        if time::animations_on() { assert_eq!(view.appear.value(), 0.0); }
        view.start_entrance();
        assert_eq!(view.appear.target(), 1.0);
        assert_eq!(view.pop.target(), 1.0);
        let at = Point::new(26.0, 136.0);
        assert_eq!(view.hanger_hit(at), (true, true));
        assert_eq!(view.hanger_hit(Point::new(90.0, 130.0)), (true, false));
        view.grow_letter(true);
        assert_eq!(view.hover.target(), 1.15);
        view.show_letter(true);
        assert!(view.letter && view.discovered);
        assert_eq!(view.tilt().1, -12.0);
        view.grow_letter(false);
        view.show_letter(false);
        assert!(!view.letter);
        assert_eq!(view.hover.target(), 1.0);
        view.ai = true;
        draw_pixels(Size::new(1.0, 1.0), view.win.scale(), |_| {
            view.fill();
            view.style.editor.set_text(&"one line\n".repeat(40));
            let before = view.style.editor.caret_rect().y;
            assert!(view.style.event(&Event::Wheel { at: view.style.rect().center(), notches: -1.0,
                horizontal: false, mods: opennote_ui::Mods::NONE }).handled());
            assert!(view.style.editor.caret_rect().y < before);
        });
        for (i, prompt) in [ASK, LEARN].into_iter().enumerate() {
            draw_pixels(Size::new(1.0, 1.0), view.win.scale(), |_| view.copy_prompt(i, prompt));
            assert_eq!(Data::clipboard().and_then(|data| data.text()).as_deref(), Some(t(prompt)));
            assert_eq!(view.copies[i].text, t("Copied ✓"));
        }
        finish_listen(view.win, &view.song_copied, true);
        assert!(!view.song_copied.get());
        finish_listen(view.win, &view.song_copied, false);
        assert!(view.song_copied.get());
        assert_eq!(Data::clipboard().and_then(|data| data.text()).as_deref(), Some(SONG));
        view.win.destroy();
    }
}
