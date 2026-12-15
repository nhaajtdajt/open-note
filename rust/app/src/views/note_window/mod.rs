//! Views/NoteWindow.xaml + .xaml.cs: a note. The other files here are the C# class's other parts.
//!
//! A window only paints and answers what it knows itself (`&mut self`). Everything that changes the note is a
//! function of the manager (or of the app, when it needs more than notes) and the note's id, see `note_manager`.
//! After one of them the window may be gone: look it up again.

pub mod ai;
pub mod mark;
pub mod media;
pub mod menus;
pub mod motion;
pub mod pictures;
pub mod size;
pub mod speech;
pub mod spelling;
pub mod tabs;

use crate::app::App;
use crate::note_manager::{NewNote, NoteManager};
use crate::views::attachment_view;
use opennote_core::palette::{self, Rgb};
use opennote_core::ui::t;
use opennote_core::{screen_math, AppSettings, Guid, ImageStore, Note, NoteFont, StoreData};
use opennote_platform::system;
use opennote_ui::editor::{Editor, Embed, Kind, Look, Reply};
use opennote_ui::gfx::*;
use opennote_ui::widgets::{self, ButtonLook, Press};
use opennote_ui::{input, outside, Anim, Button, Ease, Event, Key, Mods, PixelPoint, PixelRect, Place, WinId, WindowSpec};

pub use media::finish_recording;
pub use motion::stop_motion;
pub use tabs::{carry_on, land, leave_front, move_to_saved_place, pop_out, update_tabs};

pub const MIN_OPACITY: f64 = 0.2;
pub const MIN_FONT: f64 = 9.0;
pub const MAX_FONT: f64 = 40.0;
/// The size a new note starts with (the XAML Width/Height).
pub const NORMAL: Size = Size::new(284.0, 264.0);
const MIN_SIZE: Size = Size::new(184.0, 128.0);
/// The transparent margin around the glass, room for the shadow.
pub const MARGIN: f32 = 12.0;
const HEADER: f32 = 34.0;
const FADE: f64 = 140.0;
const PIN: char = '\u{E718}';
const PINNED: char = '\u{E840}';
const LOCK: &str = "\u{E72E}";

// Segoe UI Symbol is listed last so ☐/☑ use its outline glyphs instead of the heavy color-emoji fallback.
const MONO: &str = "Consolas, Cascadia Mono, Segoe UI Symbol";
const SANS: &str = "Segoe UI Variable Text, Segoe UI, Segoe UI Symbol";
const HAND: &str = "Ink Free, Segoe Print, Segoe UI Symbol";

pub const WHITE: Rgb = (255, 255, 255);
pub const BLACK: Rgb = (0, 0, 0);

pub fn color(c: Rgb, alpha: u8) -> Color {
    Color::argb(alpha, c.0, c.1, c.2)
}

/// A note's colors.
#[derive(Clone, Copy)]
pub struct Paper {
    pub dark: bool,
    pub paper: Rgb,
    pub strip: Rgb,
    pub ink: Rgb,
    /// How solid the glass is, 0.2 to 1.
    pub opacity: f64,
}

impl Paper {
    pub fn of(note: &Note) -> Paper {
        Paper {
            dark: palette::is_dark(&note.color),
            paper: palette::parse_rgb(&note.color),
            strip: palette::strip(&note.color),
            ink: palette::ink(&note.color),
            opacity: if note.opacity.is_nan() { 1.0 } else { note.opacity.clamp(MIN_OPACITY, 1.0) },
        }
    }

    pub fn ink(&self) -> Color {
        color(self.ink, 255)
    }
}

/// The note's font and the size its text has in it.
fn font_of(note: &Note) -> (&'static str, f32) {
    // Ink Free runs small and Consolas wide; nudge sizes so all three read alike.
    let (fonts, scale) = match note.font {
        NoteFont::Sans => (SANS, 1.0),
        NoteFont::Hand => (HAND, 1.15),
        _ => (MONO, 0.98),
    };
    let size = if note.font_size.is_nan() { 14.0 } else { note.font_size.clamp(MIN_FONT, MAX_FONT) };
    (fonts, (size * scale) as f32)
}

pub fn title_style(note: &Note) -> TextStyle {
    let (fonts, size) = font_of(note);
    TextStyle::new(fonts, (size * 0.95).max(12.0)).weight(BOLD)
}

fn editor_look(note: &Note) -> Look {
    let (fonts, size) = font_of(note);
    let p = Paper::of(note);
    let selection = color(palette::mix(p.strip, if p.dark { WHITE } else { BLACK }, 0.35), 255).fade(0.35);
    Look { ink: p.ink(), dark: p.dark, selection, ..Look::note(fonts, size) }
}

/// Center two rounded lengths in the same double-precision DIPs WPF uses for layout.
fn centered_offset(outer: f32, inner: f32, scale: f32) -> f32 {
    let scale = f64::from(scale);
    let round = |v: f32| (f64::from(v) * scale).round_ties_even() / scale;
    (((round(outer) - round(inner)) * scale / 2.0).round_ties_even() / scale) as f32
}

#[test]
fn header_centers_on_wpf_pixels() {
    for (scale, row, title, offset) in [(1.0, 33.0, 18.0, 8.0), (1.25, 41.0, 22.0, 9.0), (1.5, 49.0, 28.0, 10.0)] {
        assert_eq!(centered_offset(row / scale, title / scale, scale), offset / scale);
    }
}

/// Where things are, as last painted.
#[derive(Clone, Copy, Default)]
pub struct Boxes {
    pub glass: Rect,
    pub header: Rect,
    /// Between the badge and the buttons: the title or the tabs.
    pub column: Rect,
    /// The title's own width, where a click renames.
    title: Rect,
    title_box: Rect,
    lock: Rect,
    pub text: Rect,
    pub record_bar: Rect,
}

/// The parts of a note that take the mouse, topmost first.
#[derive(Clone, Copy, PartialEq, Debug)]
enum Part {
    Star,
    Title,
    Pin,
    Mic,
    Menu,
    Close,
    Tabs,
    Header,
    Text,
    RecordBar,
    Nothing,
}

/// The header is held: the note follows the mouse.
#[derive(Clone, Copy)]
struct Held {
    from: PixelPoint,
    origin: PixelRect,
    on_title: bool,
}

pub struct NoteWindow {
    pub id: Guid,
    pub win: WinId,
    pub editor: Editor,
    /// The title being typed, else None.
    title: Option<Editor>,
    pub boxes: Boxes,
    star: Press,
    pin: widgets::Button,
    mic: widgets::Button,
    menu: widgets::Button,
    close: widgets::Button,
    buttons_shown: Anim,
    pin_shown: Anim,
    /// 1, or 0.1 while another app is in use ("fade when inactive"). The window's own opacity is left to
    /// the shake effect, so the two never undo each other.
    faded: Anim,
    /// Scales everything the window shows, around its middle (across, down).
    pub squeeze: [Anim; 2],
    mark: mark::Mark,
    hovered: bool,
    held: Option<Held>,
    /// What Ctrl+H puts on.
    last_text_color: &'static str,
    spelling: spelling::State,
    picker: Option<mark::Picker>,
    notice: Option<pictures::Notice>,
    ai: Option<ai::Check>,
    pub tabs: tabs::Strip,
    pub motion: motion::Motion,
    pub media: media::Media,
}

impl NoteWindow {
    /// Makes the window in its place, hidden, so the note appears directly where it belongs. `spawn`: where a new
    /// note was asked for; `centered`: for one that opens in the middle of the main screen at this size (in DIPs).
    pub fn new(note: &Note, settings: &AppSettings, images: &ImageStore, spawn: Option<PixelPoint>, centered: Option<Size>) -> NoteWindow {
        let saved = PixelRect::new(note.x, note.y, note.width, note.height);
        let is_saved = note.width > 0 && note.height > 0;
        let areas = work_areas();
        let main = areas[0]; // the main screen comes first
        let place = match (spawn, centered) {
            _ if is_saved => Place::At(saved),
            (_, Some(size)) => Place::From(PixelPoint { x: main.x, y: main.y }, size),
            (Some(at), None) => Place::From(at, NORMAL),
            (None, None) => Place::Center(NORMAL),
        };
        let topmost = settings.keep_notes_on_top;
        let win = WindowSpec { title: "OpenNote note", place, resizable: true, min: MIN_SIZE, topmost, drops: true, ..Default::default() }.create();
        let b = win.bounds();
        if is_saved {
            win.set_bounds(screen_math::ensure_visible(saved, &areas, screen_math::MIN_VISIBLE, shadow_inset(win)));
        } else if centered.is_some() {
            let middle = PixelRect { x: main.x + (main.width - b.width) / 2, y: main.y + (main.height - b.height) / 2, ..b };
            win.set_bounds(screen_math::clamp_into(middle, main));
        } else if let Some(at) = spawn {
            win.set_bounds(screen_math::clamp_into(b, screen_math::area_for(at, &areas))); // fully on one monitor
        }

        let mut editor = Editor::new(win, Kind::Rich, editor_look(note));
        editor.ask_paste = true;
        editor.load(&note.text, |path| attachment_view::make(images, path, win));
        let ink = Paper::of(note).ink();
        let button = |glyph, tip| widgets::Button::icon(glyph, 10.0, ink, t(tip));
        NoteWindow {
            id: note.id,
            win,
            editor,
            title: None,
            boxes: Boxes::default(),
            star: Press::default(),
            pin: button(PIN, ""),
            mic: button('\u{E720}', "Record voice (Ctrl+Shift+R)"),
            menu: button('\u{E712}', "Note options"),
            close: button('\u{E8BB}', "Close note (Ctrl+W)"),
            buttons_shown: Anim::fixed(0.0),
            pin_shown: Anim::fixed(0.0),
            faded: Anim::fixed(1.0),
            squeeze: [Anim::fixed(1.0); 2],
            mark: mark::Mark::default(),
            hovered: false,
            held: None,
            last_text_color: palette::TEXT_COLORS[0].tag,
            spelling: spelling::State::default(),
            picker: None,
            notice: None,
            ai: None,
            tabs: Default::default(),
            motion: Default::default(),
            media: Default::default(),
        }
    }

    /// Its own window, or one of its popups.
    pub fn owns(&self, win: WinId) -> bool {
        win == self.win || self.picker.as_ref().is_some_and(|p| p.win == win) || self.notice.as_ref().is_some_and(|n| n.win == win)
    }

    pub fn set_faded(&mut self, faded: bool) {
        self.faded.go(if faded { 0.1 } else { 1.0 }, FADE, Ease::Linear);
        self.win.invalidate();
    }

    /// Several notes share this window: their tabs stand where the title would.
    pub fn grouped(&self) -> bool {
        self.tabs.grouped()
    }

    // ---------- Painting (NoteWindow.xaml, layer by layer) ----------

    pub fn paint(&mut self, win: WinId, note: &Note, data: &StoreData, c: &Canvas) {
        if let Some(p) = self.picker.as_ref().filter(|p| p.win == win) {
            return p.paint(c);
        }
        if let Some(n) = self.notice.as_ref().filter(|n| n.win == win) {
            return n.paint(c);
        }
        let (x, y) = (self.squeeze[0].get(), self.squeeze[1].get());
        if self.motion.paint_pull(c, x, y) {
            return;
        }
        self.motion.drawn_scale = [x, y];
        c.opacity(self.faded.get(), |c| {
            if (x, y) == (1.0, 1.0) {
                self.paint_note(note, data, c);
            } else {
                let middle = Rect::at(Point::default(), c.size()).center();
                c.scaled(x, y, middle, |c| self.paint_note(note, data, c));
            }
        });
    }

    /// The glass and everything in the header.
    fn arrange(&mut self, note: &Note, c: &Canvas) {
        let grouped = self.grouped();
        let glass = Rect::at(Point::default(), c.size()).inset(c.snap(MARGIN));
        let header = Rect { h: c.snap(HEADER), ..glass };
        let row = header.pad(0.0, 0.0, 0.0, if grouped { 0.0 } else { c.line_width(1.0) });
        let middle = |h: f32| row.y + centered_offset(row.h, h, c.scale());

        // Every margin and every width is rounded on its own, as WPF does.
        let mut left = glass.x + c.snap(5.0) + if grouped { 0.0 } else { c.snap(19.0) };
        self.boxes.lock = Rect::default();
        if note.is_locked {
            let s = Text::single(LOCK, &TextStyle::new(ICONS, 10.0)).size;
            let width = (s.w * c.scale()).round() / c.scale();
            self.boxes.lock = Rect::new(left + c.snap(2.0), middle(c.snap(s.h)), width, c.snap(s.h));
            left += width + c.snap(4.0);
        }
        let (right, w, h) = (glass.right() - c.snap(4.0), c.snap(26.0), c.snap(22.0));
        let button = |nth: f32| Rect::new(right - w * nth, middle(h), w, h);
        let buttons = if grouped {
            for gone in [&mut self.pin, &mut self.close] {
                gone.set_rect(Rect::default());
            }
            self.menu.set_rect(button(1.0));
            self.mic.set_rect(button(2.0));
            self.star.rect = Rect::default();
            w * 2.0
        } else {
            self.close.set_rect(button(1.0));
            self.menu.set_rect(button(2.0));
            self.pin.set_rect(button(3.0));
            self.mic.set_rect(button(4.0));
            let (out, size) = (c.snap(12.0), c.snap(mark::BUTTON));
            self.star.rect = Rect::new(glass.x - out, glass.y - out, size, size);
            w * 4.0
        };
        self.boxes.column = Rect::new(left, row.y, (right - buttons - left).max(0.0), row.h);
        (self.boxes.glass, self.boxes.header) = (glass, header);
    }

    fn paint_note(&mut self, note: &Note, data: &StoreData, c: &Canvas) {
        self.arrange(note, c);
        let p = Paper::of(note);
        let (Boxes { glass, header, column, .. }, active, ink) = (self.boxes, self.win.active(), p.ink());
        let alpha = (p.opacity * 255.0).round_ties_even() as u8;

        // 1. Tinted glass. See-through glass shouldn't cast a solid shadow: it fades out as the tint does.
        let strength = ((p.opacity - 0.3) / 0.6).clamp(0.25, 1.0) as f32 * if active { 0.28 } else { 0.17 };
        let (depth, blur) = if active { (5.0, 20.0) } else { (3.0, 12.0) };
        let shade = if p.dark { Color::BLACK } else { Color::hex(0x2A2410) };
        c.shadow(glass.offset(0.0, depth), 14.0, blur, shade.fade(strength * alpha as f32 / 255.0));
        c.fill_round(glass, 14.0, color(p.paper, alpha));

        // 2. Light catching the upper part; dark glass reflects less.
        let shine = if p.dark { 0.45 } else { 1.0 };
        let light = |a: f64| Color::argb((a * shine) as u8, 255, 255, 255);
        let sheen = [(0.0, light(0x70 as f64)), (0.28, Color(0x1AFFFFFF)), (0.6, Color(0x00FFFFFF)), (1.0, Color(0x12FFFFFF))];
        c.fill_round(glass, 14.0, Brush::Linear(Point::new(0.0, 0.0), Point::new(0.35, 1.0), &sheen));

        // 3. The header. Behind tabs it is a shade deeper, so the front tab stands out as part of the page.
        if self.grouped() {
            let deeper = palette::mix(p.strip, if p.dark { BLACK } else { p.ink }, if p.dark { 0.3 } else { 0.1 });
            c.fill_round(header, Corners::top(14.0), color(deeper, (p.opacity * 255.0 * 0.9) as u8));
        } else {
            let line = c.line_width(1.0);
            c.fill_round(header.pad(0.0, 0.0, 0.0, line), Corners::top(14.0), color(p.strip, (p.opacity * 255.0 * 0.55) as u8));
            let under = Rect::new(glass.x, header.bottom() - line, glass.w, line);
            c.fill_rect(under, color(if p.dark { WHITE } else { p.ink }, if p.dark { 0x22 } else { 0x14 }));
        }
        if note.is_locked {
            c.text(&Text::single(LOCK, &TextStyle::new(ICONS, 10.0)), self.boxes.lock.origin(), ink.fade(0.55));
        }
        if self.grouped() {
            self.paint_tabs(note, data, c);
        } else if self.title.is_none() {
            self.paint_title(note, column, c);
        }
        self.paint_title_editor(&p, c);
        let shown = self.buttons_shown.get();
        c.opacity(shown, |c| self.menu.paint(c));
        if !self.grouped() {
            c.opacity(self.pin_shown.get(), |c| self.pin.paint(c));
            c.opacity(shown, |c| self.close.paint(c));
        }

        let recording = self.media.recording();
        self.mic.look = ButtonLook::Icon { size: 10.0, ink: if recording { Color::hex(0xE5484D) } else { ink } };
        t(if recording { "Stop recording" } else { "Record voice (Ctrl+Shift+R)" }).clone_into(&mut self.mic.tip);
        let mic_shown = if recording { 1.0 } else { shown * (0.5 / 0.75) };
        c.opacity(mic_shown, |c| self.mic.paint(c));

        // The text, and below it when the note was created (small and quiet) or the recording bar.
        let (fonts, size) = font_of(note);
        let leading = c.snap(15.0);
        let wide = (glass.w - c.snap(29.0)).max(1.0);
        let made = system::format_short((note.created_utc.ticks - 621_355_968_000_000_000) / 10_000);
        let made = Text::new(&made, &TextStyle::new(fonts, (size * 0.86).clamp(10.5, 14.0)), Fit::Trim(wide));
        let below = if recording { 56.0 } else { c.snap(made.size.h) + c.snap(7.0) };
        let bottom = c.snap(glass.bottom() - below).max(header.bottom());
        self.boxes.text = Rect::new(glass.x, header.bottom(), glass.w, bottom - header.bottom());
        if note.text.is_empty() {
            let hint = Text::new("love basics again", &TextStyle::new(fonts, size), Fit::Trim(wide));
            c.clip(self.boxes.text, |c| c.text(&hint, Point::new(glass.x + leading, header.bottom() + c.snap(10.0)), ink.fade(0.45)));
        }
        self.editor.set_rect(self.boxes.text);
        self.editor.paint(c);
        if recording {
            self.boxes.record_bar = Rect::new(glass.x + 8.0, bottom + 2.0, glass.w - 16.0, 46.0);
            self.media.paint(self.boxes.record_bar, &p, c);
        } else {
            c.text(&made, Point::new(glass.x + leading, bottom), ink.fade(0.5));
        }
        self.tabs.paint_cover(glass, c);

        // 4. A dark hairline defines the glass on light backgrounds, an inner rim of light gives it thickness.
        let edge = if p.dark { color(BLACK, 0x66) } else { color(palette::mix(p.paper, BLACK, 0.55), 0x2E) };
        let edge_width = c.line_width(1.0).min(1.0);
        c.stroke_round(glass.inset(edge_width / 2.0), 14.0, edge, edge_width);
        let rim = [(0.0, light(0xD9 as f64)), (0.45, Color(0x33FFFFFF)), (1.0, Color(0x4DFFFFFF))];
        let (leading, trailing) = (c.snap(1.0), c.snap(2.0) - c.snap(1.0));
        let rim_box = glass.pad(leading, leading, trailing, trailing);
        c.border(rim_box, 13.0, 1.0, Brush::Linear(Point::new(0.0, 0.0), Point::new(0.0, 1.0), &rim), Color::CLEAR);

        // 5. The star or a flower on the corner.
        if !self.grouped() {
            self.mark.paint(self.star.rect, self.star.hot, ink, c);
        }
    }

    fn paint_title(&mut self, note: &Note, column: Rect, c: &Canvas) {
        let untitled = note.heading.trim().is_empty();
        let engaged = self.win.active() || self.hovered;
        let opacity = if !untitled { 0.9 } else if engaged && !note.is_locked { 0.4 } else { 0.0 };
        let side = c.snap(4.0);
        let text = Text::new(if untitled { t("Untitled") } else { &note.heading }, &title_style(note), Fit::Trim((column.w - side * 2.0).max(0.0)));
        let at = Point::new(column.x + side, column.y + centered_offset(column.h, text.size.h, c.scale()));
        c.text(&text, at, Paper::of(note).ink().fade(opacity));
        self.boxes.title = Rect::at(at, text.size);
    }

    fn paint_title_editor(&mut self, p: &Paper, c: &Canvas) {
        let column = self.boxes.column;
        let place = match self.tabs.title_place() {
            Some(over_its_tab) => over_its_tab,
            // Half the bar: the rest stays free to grab the note.
            None => Rect { w: (column.w / 2.0).max(90.0).min(column.w), ..column.pad(0.0, 5.0, 0.0, 5.0) },
        };
        let Some(title) = &mut self.title else { return };
        let place = place.snap(c.scale());
        self.boxes.title_box = place;
        c.fill_round(place, 6.0, color(if p.dark { BLACK } else { WHITE }, if p.dark { 0x30 } else { 0x70 }));
        let h = title.content_height();
        title.set_rect(Rect { y: c.snap(place.y + (place.h - h) / 2.0), h, ..place });
        title.paint(c);
    }

    // ---------- What is where ----------

    fn part_at(&self, at: Point) -> Part {
        let b = &self.boxes;
        let on = |button: &widgets::Button| button.press.rect.contains(at);
        if self.star.rect.contains(at) {
            Part::Star
        } else if self.title.is_some() && b.title_box.contains(at) {
            Part::Title
        } else if b.header.contains(at) {
            match () {
                _ if on(&self.pin) => Part::Pin,
                _ if on(&self.mic) => Part::Mic,
                _ if on(&self.menu) => Part::Menu,
                _ if on(&self.close) => Part::Close,
                _ if self.grouped() && self.tabs.contains(at) => Part::Tabs,
                _ => Part::Header,
            }
        } else if self.media.recording() && self.media.contains(b.record_bar, at) {
            Part::RecordBar
        } else if b.text.contains(at) {
            Part::Text
        } else {
            Part::Nothing
        }
    }

    /// True when a click is on the title itself, and never further than half the bar: the rest of the bar
    /// is for grabbing the note, so a click there doesn't start renaming.
    fn on_title(&self, at: Point) -> bool {
        let x = at.x - self.boxes.title.x;
        !self.grouped() && x >= -4.0 && x <= (self.boxes.title.w + 8.0).min(self.boxes.column.w / 2.0)
    }
}

pub fn work_areas() -> Vec<PixelRect> {
    let areas: Vec<_> = opennote_platform::displays::work_areas().into_iter().map(|r| PixelRect::new(r.x, r.y, r.width, r.height)).collect();
    if areas.is_empty() { vec![PixelRect::new(0, 0, 1280, 720)] } else { areas } // none while a monitor is being changed
}

/// The transparent margin around the glass, in pixels.
pub fn shadow_inset(win: WinId) -> i32 {
    (MARGIN * win.scale()) as i32
}

/// The manager has taken the window in: what needs both.
pub fn opened(m: &mut NoteManager, id: Guid) {
    update_chrome(m, id, false);
    save_bounds(m, id, false);
}

/// The window is about to go: nothing may keep running for it.
pub fn closing(m: &mut NoteManager, id: Guid) {
    motion::end_motion(m, id);
    let Some(w) = m.window(id) else { return };
    media::stop_media(w);
    ai::close(w);
    for popup in [w.picker.take().map(|p| p.win), w.notice.take().map(|n| n.win)].into_iter().flatten() {
        popup.destroy();
    }
}

pub fn hide(m: &mut NoteManager, id: Guid) {
    if let Some(w) = m.window(id) {
        w.win.hide();
    }
}

/// Keeps where the note is now. `by_toggle`: the double-click changed its size, not the user's hand.
pub fn save_bounds(m: &mut NoteManager, id: Guid, by_toggle: bool) {
    let Some((w, note)) = m.both(id) else { return };
    let r = w.win.bounds();
    if r.width <= 0 || r == PixelRect::new(note.x, note.y, note.width, note.height) {
        return;
    }
    // Resizing by hand while shrunk starts a new "last size": forget the one to restore.
    if !by_toggle && note.restore_width > 0 && (r.width, r.height) != (note.width, note.height) {
        (note.restore_width, note.restore_height) = (0, 0);
    }
    (note.x, note.y, note.width, note.height) = (r.x, r.y, r.width, r.height);
    m.note_moved();
}

/// Raises the note above other apps without stealing focus; brings back a lost note.
pub fn bring_to_front(m: &mut NoteManager, id: Guid) {
    let topmost = m.settings.keep_notes_on_top;
    let Some(win) = m.window(id).map(|w| w.win) else { return };
    win.show();
    let r = win.bounds();
    let fixed = screen_math::ensure_visible(r, &work_areas(), screen_math::MIN_VISIBLE, shadow_inset(win));
    if fixed != r {
        win.set_bounds(fixed);
        save_bounds(m, id, false);
    }
    if !topmost {
        win.raise();
    }
}

pub fn activate_and_focus(m: &mut NoteManager, id: Guid) {
    if let Some(w) = m.window(id) {
        w.win.activate();
        focus_text(w);
    }
}

fn focus_text(w: &mut NoteWindow) {
    if w.title.is_none() {
        w.editor.set_focus(true);
    }
}

/// Keeps what is still being entered: a title, a running recording.
pub fn finish_input(m: &mut NoteManager, id: Guid) {
    end_title_edit(m, id, true);
    finish_recording(m, id, true);
}

/// Runs `f` on a note's window, then saves what it did to the text (for the menus, and whatever else isn't an event).
pub fn edit(m: &mut NoteManager, id: Guid, f: impl FnOnce(&mut NoteWindow)) {
    if let Some(w) = m.window(id) {
        w.editor.cancel_composition();
        f(w);
        w.win.invalidate();
        text_changed(m, id);
    }
}

/// After anything that may have changed the text. A change of look (Ctrl+B) is one when the stored text differs.
pub fn text_changed(m: &mut NoteManager, id: Guid) {
    let Some((w, note)) = m.both(id) else { return };
    if !w.editor.take_changed() {
        return;
    }
    let text = w.editor.markup();
    if text != note.text {
        note.text = text;
        if w.grouped() {
            update_tabs(m, id); // an untitled tab shows its first line
        }
        m.note_edited(id);
    }
    spelling::update(m, id);
}

/// Shows the note's text again after it changed outside the editor (an AI agent added lines).
pub fn reload_text(m: &mut NoteManager, id: Guid) {
    let Some((w, note, images)) = m.all_three(id) else { return };
    let win = w.win;
    media::stop_media(w);
    w.editor.reload_markup(&note.text, |path| attachment_view::make(images, path, win));
    let end = w.editor.document().end(); // where the new lines are
    w.editor.select(end, end);
    w.editor.scroll_to_end();
    spelling::update(m, id);
}

// ---------- Appearance ----------

/// After the note's color, tint, font or size changed.
pub fn apply_appearance(m: &mut NoteManager, id: Guid) {
    let Some((w, note)) = m.both(id) else { return };
    let ink = Paper::of(note).ink();
    w.editor.set_look(editor_look(note));
    for b in [&mut w.pin, &mut w.menu, &mut w.close] {
        b.look = ButtonLook::Icon { size: 10.0, ink };
    }
    if let Some(title) = &mut w.title {
        title.set_look(title_look(note));
    }
    w.win.invalidate();
    update_tabs(m, id);
}

/// Header buttons fade in only while the note is hovered or in use, and the glass "lifts" (deeper
/// shadow) while you're working in it; at rest a note is just glass, title and text.
pub fn update_chrome(m: &mut NoteManager, id: Guid, animate: bool) {
    let saved = m.is_in_selection(id);
    let Some((w, note)) = m.both(id) else { return };
    let engaged = w.win.active() || w.hovered;
    w.mark.show(note, w.win.scale(), animate);
    fade_to(&mut w.buttons_shown, if engaged { 0.75 } else { 0.0 }, animate);
    fade_to(&mut w.pin_shown, if saved { 0.75 } else if engaged { 0.5 } else { 0.0 }, animate);
    w.pin.text = if saved { PINNED } else { PIN }.into();
    w.pin.tip = t(if saved { "Remove from your saved notes (Ctrl+T)" } else { "Add to your saved notes (Ctrl+T)" }).into();
    if note.is_locked {
        w.editor.cancel_composition();
    }
    w.editor.read_only = note.is_locked;
    w.win.invalidate();
    update_tabs(m, id);
}

pub fn fade_to(anim: &mut Anim, opacity: f64, animate: bool) {
    if !animate {
        anim.set(opacity);
    } else if anim.target() != opacity {
        anim.go(opacity, FADE, Ease::Linear);
    }
}

/// Marks the note as important with the star (`note_marks::STAR`) or a flower, or takes the mark off (None).
pub fn set_mark(m: &mut NoteManager, id: Guid, mark: Option<&str>) {
    change(m, id, |n| {
        n.is_important = mark.is_some();
        if let Some(mark) = mark {
            n.mark = mark.into();
        }
    });
}

fn change(m: &mut NoteManager, id: Guid, f: impl FnOnce(&mut Note)) {
    let Some(note) = m.note_mut(id) else { return };
    f(note);
    update_chrome(m, id, true);
    m.note_edited(id);
}

pub fn set_color(m: &mut NoteManager, id: Guid, hex: &str) {
    let Some(note) = m.note_mut(id) else { return };
    note.color = hex.into();
    apply_appearance(m, id);
    update_chrome(m, id, false);
    m.note_edited(id);
}

pub fn set_opacity(m: &mut NoteManager, id: Guid, value: f64) {
    let Some(note) = m.note_mut(id) else { return };
    let opacity = rounded_opacity(value);
    if opacity == note.opacity {
        return; // Ctrl+] at 100%, or a slider step that rounds to the same value
    }
    note.opacity = opacity;
    apply_appearance(m, id);
    update_chrome(m, id, false);
    m.note_moved();
}

pub fn rounded_opacity(value: f64) -> f64 {
    (value.clamp(MIN_OPACITY, 1.0) * 100.0).round_ties_even() / 100.0
}

/// 0 goes back to the size new notes have.
fn change_font_size(m: &mut NoteManager, id: Guid, delta: f64) {
    let Some(size) = m.note(id).map(|n| n.font_size) else { return };
    set_font_size(m, id, if delta == 0.0 { m.settings.default_font_size } else { size + delta });
}

pub fn set_font_size(m: &mut NoteManager, id: Guid, size: f64) {
    let Some(note) = m.note_mut(id) else { return };
    let size = size.round_ties_even().clamp(MIN_FONT, MAX_FONT);
    if size == note.font_size {
        return;
    }
    note.font_size = size;
    apply_appearance(m, id);
    m.note_moved();
}

pub fn set_font(m: &mut NoteManager, id: Guid, font: NoteFont) {
    let Some(note) = m.note_mut(id).filter(|n| n.font != font) else { return };
    note.font = font;
    apply_appearance(m, id);
    m.note_moved();
}

pub fn toggle_lock(m: &mut NoteManager, id: Guid) {
    change(m, id, |n| n.is_locked = !n.is_locked);
    spelling::update(m, id);
}

// ---------- Text color ----------

/// Colors the selection (or what is typed next) with a text color, or takes the color off (None).
pub fn set_text_color(m: &mut NoteManager, id: Guid, tag: Option<&'static str>) {
    edit(m, id, |w| {
        if !w.editor.read_only {
            w.last_text_color = tag.unwrap_or(w.last_text_color);
            w.editor.set_color(tag);
        }
    });
}

/// Ctrl+H: the last text color on, or off again when the selection already has it.
fn toggle_text_color(m: &mut NoteManager, id: Guid) {
    let Some(w) = m.window(id) else { return };
    let last = Some(w.last_text_color);
    let tag = last.filter(|_| w.editor.color() != last);
    set_text_color(m, id, tag);
}

// ---------- Title ----------

fn title_look(note: &Note) -> Look {
    Look { ink: Paper::of(note).ink(), padding: [3.0, 1.0, 3.0, 1.0], ..Look::plain(title_style(note)) }
}

pub fn begin_title_edit(m: &mut NoteManager, id: Guid) {
    let Some((w, note)) = m.both(id) else { return };
    if note.is_locked {
        return;
    }
    w.win.activate();
    w.editor.set_focus(false);
    let mut title = Editor::new(w.win, Kind::Line, title_look(note));
    title.max_len = 120;
    title.set_text(&note.heading);
    title.select_all();
    title.set_focus(true);
    w.title = Some(title);
    w.win.invalidate();
}

pub fn end_title_edit(m: &mut NoteManager, id: Guid, commit: bool) {
    let Some(mut title) = m.window(id).and_then(|w| w.title.take()) else { return };
    title.cancel_composition();
    let text = title.text();
    let heading = text.trim();
    if let Some(note) = m.note_mut(id).filter(|n| commit && n.heading != heading) {
        note.heading = heading.into();
        m.note_edited(id);
    }
    update_chrome(m, id, false);
}

/// True when the title took the key.
fn title_key(m: &mut NoteManager, id: Guid, e: &Event, key: Key) -> bool {
    if !matches!(key, Key::ENTER | Key::TAB | Key::DOWN | Key::ESC) {
        return m.window(id).and_then(|w| w.title.as_mut()).is_some_and(|title| title.event(e).handled());
    }
    end_title_edit(m, id, key != Key::ESC);
    if let Some(w) = m.window(id) {
        focus_text(w);
    }
    true
}

// ---------- Events ----------

/// An event of the note's window or one of its popups. The note may have closed itself when this returns.
pub fn event(app: &mut App, id: Guid, win: WinId, e: &Event) -> bool {
    let Some(w) = app.notes.window(id) else { return false };
    if w.picker.as_ref().is_some_and(|p| p.win == win) {
        return mark::picker_event(&mut app.notes, id, e);
    }
    if w.win != win {
        return pictures::notice_event(w, e);
    }
    let handled = match e {
        Event::KeyDown { key, mods, .. } => key_down(app, id, e, *key, *mods),
        Event::MouseMove { at, .. } => mouse_move(app, id, e, *at),
        Event::MouseDown { at, button, clicks, .. } => mouse_down(app, id, e, *at, *button, *clicks),
        Event::MouseUp { at, button, .. } => mouse_up(app, id, e, *at, *button),
        Event::Wheel { at, notches, horizontal: false, mods } if *mods == Mods::CTRL && w.part_at(*at) == Part::Text => {
            change_font_size(&mut app.notes, id, if *notches > 0.0 { 1.0 } else { -1.0 });
            true
        }
        Event::Wheel { at, .. } if w.part_at(*at) == Part::Tabs => tabs::event(app, id, e),
        Event::DragOver { data, at, .. } if w.part_at(*at) == Part::Text && pictures::takes(w, data) => {
            data.accept(opennote_ui::data::Effect::Copy);
            true
        }
        Event::ContextMenu if w.title.is_none() => {
            menus::open_text_menu(app, id, None);
            true
        }
        Event::Drop { data, at, .. } if w.part_at(*at) == Part::Text => {
            w.editor.cancel_composition();
            pictures::drop(&mut app.notes, id, data, *at) || to_editors(app, id, e)
        }
        _ => {
            window_event(app, id, e);
            to_editors(app, id, e)
        }
    };
    text_changed(&mut app.notes, id);
    handled
}

/// What happens to the window itself.
fn window_event(app: &mut App, id: Guid, e: &Event) {
    let m = &mut app.notes;
    let Some(w) = m.window(id) else { return };
    match e {
        Event::Activated => {
            m.note_activated(id);
            update_chrome(m, id, true);
            spelling::update(m, id);
        }
        Event::Deactivated => {
            end_title_edit(m, id, true); // it lost the keyboard
            update_chrome(m, id, true);
        }
        Event::Moved => {
            save_bounds(m, id, false);
            motion::on_drag_moved(m, id);
        }
        Event::Resized => {
            save_bounds(m, id, false);
            update_tabs(m, id);
        }
        Event::ScaleChanged => update_chrome(m, id, false),
        Event::Hidden => {
            finish_recording(m, id, true);
            motion::end_motion(m, id);
        }
        Event::CloseRequested => m.close_note(id),      // Alt+F4 and similar: it stays in the list, never lost
        Event::MouseLeave => {
            w.hovered = false;
            all_buttons(w, e);
            update_chrome(m, id, true);
            tabs::event(app, id, e);
            media::event(app, id, e);
        }
        Event::CaptureLost => {
            all_buttons(w, e);
            end_drag(m, id);
            tabs::event(app, id, e);
            media::event(app, id, e);
        }
        _ => {}
    }
}

fn all_buttons(w: &mut NoteWindow, e: &Event) {
    w.star.event(w.win, e);
    for b in [&mut w.pin, &mut w.mic, &mut w.menu, &mut w.close] {
        b.event(w.win, e);
    }
}

/// Gives an event to the title being typed and to the text.
fn to_editors(app: &mut App, id: Guid, e: &Event) -> bool {
    let Some(w) = app.notes.window(id) else { return false };
    let in_title = w.title.as_mut().is_some_and(|title| title.event(e).handled());
    if in_title {
        return true;
    }
    let reply = w.editor.event(e);
    match &reply {
        Reply::Open(embed) => open_attachment(embed),
        Reply::Paste => pictures::paste(&mut app.notes, id),
        Reply::DragOut(data) => {
            let data = data.clone();
            outside(move || data.drag(), move |a: &mut App, effect| edit(&mut a.notes, id, |w| w.editor.drag_finished(effect)));
        }
        _ => {}
    }
    reply.handled()
}

/// With the program Windows opens such files with; nothing happens when there is none.
fn open_attachment(embed: &Embed) {
    if let Some(file) = embed.borrow().file() {
        outside(move || drop(system::open(&file)), |_: &mut App, _| {});
    }
}

fn mouse_move(app: &mut App, id: Guid, e: &Event, at: Point) -> bool {
    let m = &mut app.notes;
    let Some(w) = m.window(id) else { return false };
    if !std::mem::replace(&mut w.hovered, true) {
        update_chrome(m, id, true);
    }
    let Some((w, note)) = m.both(id) else { return false };
    if let Some(held) = w.held {
        let (now, b) = (input::cursor(), w.win.bounds());
        let to = PixelPoint { x: held.origin.x + now.x - held.from.x, y: held.origin.y + now.y - held.from.y };
        if (to.x, to.y) != (b.x, b.y) {
            w.win.move_to(to);
        }
        return true;
    }
    if !w.win.has_mouse() {
        match w.part_at(at) {
            Part::Star => w.win.tip(w.star.rect, star_tip(note)),
            Part::Header if w.boxes.lock.contains(at) => w.win.tip(w.boxes.lock, t("Locked. Ctrl+L to unlock.")),
            Part::Header if !note.is_locked => w.win.tip(w.boxes.header, t("Click the title to rename, drag to move")),
            _ => {}
        }
    }
    all_buttons(w, e);
    let tab = tabs::event(app, id, e);
    let record = media::event(app, id, e);
    tab || record || to_editors(app, id, e)
}

pub fn star_tip(note: &Note) -> &'static str {
    t(if note.is_important { "Important. Click to change or remove the mark (Ctrl+Shift+S)" } else { "Mark as important with a star or a flower (Ctrl+Shift+S)" })
}

fn mouse_down(app: &mut App, id: Guid, e: &Event, at: Point, button: Button, clicks: u32) -> bool {
    if app.notes.window(id).is_some_and(|w| w.motion.swallowing()) {
        return true;
    }
    stop_motion(&mut app.notes, id); // grabbing a note that is still sliding stops it
    let m = &mut app.notes;
    let Some(w) = m.window(id) else { return false };
    match (w.part_at(at), button) {
        (Part::Tabs, _) => return tabs::event(app, id, e),
        (Part::Text, _) => {
            end_title_edit(m, id, true); // the keyboard goes to the text
            if let Some(w) = m.window(id) {
                w.editor.set_focus(true);
            }
            return to_editors(app, id, e);
        }
        (Part::Title, _) => return to_editors(app, id, e),
        (_, Button::Right | Button::Middle) => return false,
        (Part::RecordBar, _) => return media::event(app, id, e),
        (Part::Star | Part::Pin | Part::Mic | Part::Menu | Part::Close, _) => all_buttons(w, e),
        // A drag moves the note; a click on the title that doesn't move it renames the note (after a short
        // wait, see `size::schedule_rename`); a double-click toggles between the normal size and the last size.
        (Part::Header, _) if clicks >= 2 => {
            size::cancel_rename(w.win);
            size::toggle_size(m, id);
        }
        (Part::Header, _) if w.title.is_none() => {
            let on_title = w.on_title(at);
            drag_header(m, id, on_title);
        }
        _ => return false,
    }
    true
}

/// Moves the note with the mouse until the button is up. `on_title`: when it doesn't move, it is a click to rename.
pub fn drag_header(m: &mut NoteManager, id: Guid, on_title: bool) {
    let Some(w) = m.window(id) else { return };
    w.win.capture_mouse();
    w.held = Some(Held { from: input::cursor(), origin: w.win.bounds(), on_title });
    motion::begin_drag(m, id);
}

fn end_drag(m: &mut NoteManager, id: Guid) {
    let Some(w) = m.window(id) else { return };
    let Some(held) = w.held.take() else { return };
    let win = w.win;
    win.release_mouse();
    let moved = win.bounds() != held.origin;
    save_bounds(m, id, false); // now: the Moved events may still be waiting
    motion::end_drag(m, id, moved);
    if held.on_title && !moved {
        size::schedule_rename(win, id);
    }
}

fn mouse_up(app: &mut App, id: Guid, e: &Event, at: Point, button: Button) -> bool {
    let Some(w) = app.notes.window(id) else { return false };
    let part = w.part_at(at);
    if button == Button::Right {
        match part {
            Part::Tabs => return tabs::event(app, id, e),
            Part::Header | Part::Pin | Part::Mic | Part::Menu | Part::Close => menus::open_menu(app, id, None),
            Part::Text => menus::open_text_menu(app, id, Some(at)),
            _ => return false,
        }
        return true;
    }
    if w.held.is_some() && button == Button::Left {
        end_drag(&mut app.notes, id);
        return true;
    }
    let win = w.win;
    if w.star.event(win, e) {
        let below = w.star.rect;
        mark::open_picker(&mut app.notes, id, below);
    } else if w.pin.event(win, e) {
        app.notes.toggle_in_selection(id);
    } else if w.mic.press.held && button == Button::Left {
        if w.mic.event(win, e) {
            media::toggle_recording(app, id);
        }
    } else if w.menu.event(win, e) {
        let below = w.menu.press.rect;
        menus::open_menu(app, id, Some(below));
    } else if w.close.event(win, e) {
        app.notes.close_note(id);
    } else {
        return tabs::event(app, id, e) || media::event(app, id, e) || to_editors(app, id, e);
    }
    true
}

// ---------- Keyboard ----------

fn key_down(app: &mut App, id: Guid, e: &Event, key: Key, mods: Mods) -> bool {
    let m = &mut app.notes;
    let Some(w) = m.window(id) else { return false };
    if let Some(held) = w.held.filter(|_| key == Key::ESC) {
        w.win.move_to(PixelPoint { x: held.origin.x, y: held.origin.y }); // as Windows' own moving does
        end_drag(m, id);
        return true;
    }
    if w.title.is_some() {
        return title_key(m, id, e, key); // the title box handles its own keys
    }
    let handled = match mods {
        _ if key == Key::ESC && w.ai.is_some() => {
            ai::close(w);
            true
        }
        Mods::CTRL => ctrl_shortcut(app, id, key),
        Mods::CTRL_SHIFT => match key {
            // Marks the note as important with its last mark (the star at first), or takes the mark off.
            _ if key == Key::of('S') => {
                change(m, id, |n| n.is_important = !n.is_important);
                true
            }
            _ if key == Key::of('X') => {
                edit(m, id, |w| w.editor.toggle_strike());
                true
            }
            _ if key == Key::of('R') => {
                media::toggle_recording(app, id);
                true
            }
            Key::TAB => {
                tabs::next_tab(m, id, -1);
                true
            }
            _ => blocks_rich_shortcut(key),
        },
        Mods::NONE if key == Key::F2 => {
            begin_title_edit(m, id);
            true
        }
        // With the keyboard on nothing in the window, Tab goes to the text.
        Mods::NONE if key == Key::TAB && !w.editor.focused() => {
            w.editor.set_focus(true);
            true
        }
        _ => false,
    };
    handled || to_editors(app, id, e)
}

fn ctrl_shortcut(app: &mut App, id: Guid, key: Key) -> bool {
    let m = &mut app.notes;
    let opacity = m.note(id).map_or(1.0, |n| n.opacity);
    let digit = key.0.wrapping_sub('1' as u16) as usize;
    match key {
        Key::ENTER => edit(m, id, |w| w.editor.toggle_checklist()),
        Key::TAB => return tabs::next_tab(m, id, 1),
        Key::OPEN_BRACKET => set_opacity(m, id, opacity - 0.1),
        Key::CLOSE_BRACKET => set_opacity(m, id, opacity + 0.1),
        Key::PLUS | Key::ADD => change_font_size(m, id, 1.0),
        Key::MINUS | Key::SUBTRACT => change_font_size(m, id, -1.0),
        Key::NUMPAD0 => change_font_size(m, id, 0.0),
        _ if digit < palette::COLORS.len() => set_color(m, id, palette::COLORS[digit].hex),
        _ => match char::from_u32(key.0 as u32) {
            Some('0') => change_font_size(m, id, 0.0),
            Some('N') => drop(m.create_note(NewNote { near: Some(id), ..Default::default() })),
            Some('W') => m.close_note(id),
            Some('D') => m.archive_note(id),
            Some('T') => m.toggle_in_selection(id),
            Some('L') => toggle_lock(m, id),
            Some('G') => ai::start(app, id),
            Some('R') => speech::read_aloud(app, id),
            Some('H') => toggle_text_color(m, id),
            // Underline and paragraph alignment can't be stored; swallow them rather than lose them on save.
            Some('U' | 'E' | 'J') => {}
            _ => return false, // let the editor handle Ctrl+B, Ctrl+I, Ctrl+C, Ctrl+Z…
        },
    }
    true
}

/// A RichTextBox's Ctrl+Shift formatting (lists, superscript, font size) can't be stored either; keep only
/// redo and selection keys.
fn blocks_rich_shortcut(key: Key) -> bool {
    const KEPT: [Key; 10] = [Key::LEFT, Key::RIGHT, Key::UP, Key::DOWN, Key::HOME, Key::END, Key::PAGE_UP, Key::PAGE_DOWN, Key::SHIFT, Key::CTRL];
    key != Key::of('Z') && !KEPT.contains(&key)
}
