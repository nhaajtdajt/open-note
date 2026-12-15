//! NoteWindow.Tabs.cs: notes put together in one window.
use super::{color, mark, motion, NoteWindow, Paper, WHITE};
use crate::app::App;
use crate::note_manager::NoteManager;
use opennote_core::ui::t;
use opennote_core::{note_marks, palette, Guid, Note, StoreData};
use opennote_ui::gfx::*;
use opennote_ui::menu::{At, Icon, Item, Menu};
use opennote_ui::{input, time, Anim, Button, Ease, Event, PixelPoint, PixelRect};
use std::hash::{DefaultHasher, Hash, Hasher};

const MIN: f32 = 52.0;
const MAX: f32 = 150.0;
const OUT: Ease = Ease::QuarticOut;
const SPRING: Ease = Ease::ElasticOut(2, 5.0);

struct Grab {
    id: Guid,
    press: Point,
    moved: bool,
    offset: f32,
    original: usize,
}

/// The tabs in the header, what is done to them, and the note held over this one.
pub struct Strip {
    ids: Vec<Guid>,
    front: Guid,
    viewport: Rect,
    width: f32,
    active_width: f32,
    scale: f32,
    scroll: f32,
    reveal: bool,
    signature: u64,
    hot: Option<Point>,
    held: Option<Grab>,
    settle: Option<(Guid, Anim)>,
    cover: Anim,
    candidate: Option<Guid>,
    since: f64,
    drop_hot: bool,
    drop_visual: bool,
}

impl Default for Strip {
    fn default() -> Self {
        Self {
            ids: Vec::new(), front: Guid::default(), viewport: Rect::default(), width: MIN, active_width: MIN, scale: 1.0,
            scroll: 0.0, reveal: true, signature: 0, hot: None, held: None, settle: None, cover: Anim::fixed(0.0),
            candidate: None, since: 0.0, drop_hot: false, drop_visual: false,
        }
    }
}

impl Strip {
    /// `Grouped`: more than one tab, as of the last `update_tabs`.
    pub fn grouped(&self) -> bool {
        self.ids.len() > 1
    }

    /// A tab is here (the rest of the header moves the window).
    pub fn contains(&self, at: Point) -> bool {
        self.viewport.contains(at)
    }

    /// Where the title is typed while there are tabs: over its own.
    pub fn title_place(&self) -> Option<Rect> {
        let tab = self.rect(self.front)?;
        let left = tab.x.max(self.viewport.x);
        let width = tab.right().min(self.viewport.right()) - left;
        (width > 0.0).then(|| Rect::new(left, self.viewport.y + 5.0, width, self.viewport.h - 10.0))
    }

    /// `DropCover`: shown while another note is held over this one.
    pub fn paint_cover(&mut self, glass: Rect, c: &Canvas) {
        let alpha = self.cover.get();
        if alpha <= 0.0 {
            return;
        }
        c.opacity(alpha, |c| {
            c.border(glass, 14.0, 2.0, Color(0xFF4C8DFF), Color(0x264C8DFF));
            let hint = Text::single(t("Drop to make it a tab"), &TextStyle::new(UI_TEXT, 12.0).weight(SEMIBOLD));
            let side = c.snap(11.0);
            let top = c.snap(4.0);
            let box_size = Size::new(c.snap(hint.size.w) + side * 2.0, c.snap(hint.size.h) + top + c.snap(5.0));
            let center = glass.center();
            let x = glass.x + c.snap((glass.w - box_size.w) / 2.0);
            let pill = Rect::new(x, c.snap(center.y - box_size.h / 2.0), box_size.w, box_size.h);
            c.fill_round(pill, 11.0, Color(0xF24C8DFF));
            c.text(&hint, pill.origin().offset(side, top), Color::WHITE);
        });
    }

    #[cfg(test)]
    pub(super) fn sample_cover(&mut self) {
        self.cover.set(1.0);
    }

    pub(super) fn reset(&mut self) {
        self.cover.set(0.0);
        self.hot = None;
        self.held = None;
        self.settle = None;
    }

    fn width(&self, id: Guid) -> f32 {
        if id == self.front { self.active_width } else { self.width }
    }

    fn slot(&self, id: Guid) -> f32 {
        snap(self.width(id) - 2.0, self.scale) + snap(2.0, self.scale)
    }

    fn content_width(&self) -> f32 {
        self.ids.iter().map(|id| self.slot(*id)).sum()
    }

    fn scroll_to(&mut self, x: f32) {
        self.scroll = x.clamp(0.0, (self.content_width() - self.viewport.w).max(0.0));
    }

    fn rect(&self, id: Guid) -> Option<Rect> {
        let i = self.ids.iter().position(|other| *other == id)?;
        let left: f32 = self.ids[..i].iter().map(|other| self.slot(*other)).sum();
        let top = snap(if id == self.front { 4.0 } else { 6.0 }, self.scale);
        let width = snap(self.width(id) - 2.0, self.scale);
        Some(Rect::new(self.viewport.x + left - self.scroll, self.viewport.y + top, width, self.viewport.h - top))
    }

    fn hit(&self, at: Point) -> Option<Guid> {
        if !self.contains(at) {
            return None;
        }
        self.ids.iter().copied().find(|id| self.rect(*id).is_some_and(|r| r.contains(at)))
    }

    fn arrange(&mut self, header: Rect, column: Rect, c: &Canvas) {
        self.scale = c.scale();
        let (width, active) = tab_widths(header.w, self.ids.len());
        let mut viewport = column.pad(c.snap(2.0), 0.0, 0.0, 0.0);
        (self.width, self.active_width) = (width, active);
        viewport.w = viewport.w.min(self.content_width());
        let changed = self.viewport != viewport;
        self.viewport = viewport;
        self.scroll_to(self.scroll);
        if (std::mem::take(&mut self.reveal) || changed) && self.held.is_none() {
            if let Some(r) = self.rect(self.front) {
                let delta = if r.x < viewport.x { r.x - viewport.x } else { (r.right() - viewport.right()).max(0.0) };
                self.scroll_to(self.scroll + delta);
            }
        }
    }
}

fn tab_widths(header: f32, count: usize) -> (f32, f32) {
    let others = count.saturating_sub(1) as f32;
    let room = header - 11.0 - 26.0 - 20.0;
    let width = (room / (others + 1.6)).clamp(MIN, MAX).floor();
    (width, (room - width * others).clamp(width, MAX).floor())
}

fn place_at(widths: impl Iterator<Item = f32>, x: f32) -> usize {
    let mut edge = 0.0;
    let mut last = 0;
    for (i, width) in widths.enumerate() {
        last = i;
        edge += width;
        if x < edge {
            break;
        }
    }
    last
}

fn spots(r: Rect, note: &Note, active: bool, hover: bool, wide: bool, scale: f32) -> (Option<Rect>, Option<Rect>) {
    let px = |dips| snap(dips, scale);
    let close = hover.then(|| Rect::new(r.right() - px(4.0) - px(16.0), px(r.center().y - px(16.0) / 2.0), px(16.0), px(16.0)));
    let marked = if hover { wide && (active || note.is_important) } else { note.is_important };
    let edge = close.map_or(r.right(), |r| r.x);
    (close, marked.then(|| Rect::new(edge - px(3.0) - px(17.0), px(r.center().y - px(20.0) / 2.0), px(17.0), px(20.0))))
}

impl NoteWindow {
    /// The strip, in `self.boxes.column`. `note` is the front one; the others are in `data`.
    pub(super) fn paint_tabs(&mut self, note: &Note, data: &StoreData, c: &Canvas) {
        let s = &mut self.tabs;
        s.arrange(self.boxes.header, self.boxes.column, c);
        let fonts = match note.font {
            opennote_core::NoteFont::Sans => "Segoe UI Variable Text, Segoe UI, Segoe UI Symbol, Segoe Fluent Icons, Segoe MDL2 Assets",
            opennote_core::NoteFont::Hand => "Ink Free, Segoe Print, Segoe UI Symbol, Segoe Fluent Icons, Segoe MDL2 Assets",
            _ => "Consolas, Cascadia Mono, Segoe UI Symbol, Segoe Fluent Icons, Segoe MDL2 Assets",
        };
        let hot = s.hot.and_then(|at| s.hit(at));
        let moving = s.held.as_ref().filter(|g| g.moved).map(|g| (g.id, g.offset)).or_else(|| {
            s.settle.filter(|(_, slide)| slide.running()).map(|(id, slide)| (id, slide.get()))
        });
        let paint = |c: &Canvas, id: Guid, shift: f32| {
            let Some((r, n)) = s.rect(id).zip(data.note(id)) else { return };
            let r = r.offset(shift, 0.0).snap(c.scale());
            if r.x >= s.viewport.right() || r.right() <= s.viewport.x {
                return;
            }
            let (active, hover) = (id == note.id, hot == Some(id));
            let p = Paper::of(n);
            let bg = if active {
                color(palette::mix(p.paper, WHITE, if p.dark { 0.06 } else { 0.35 }), 0xF2)
            } else {
                color(p.strip, if hover { 0xD8 } else { 0x9C })
            };
            c.fill_round(r, Corners::top(9.0), bg);
            let (close, badge) = spots(r, n, active, hover, s.width(id) >= 88.0, c.scale());
            let right = badge.or(close).map_or(r.right(), |item| item.x);
            let left = r.x + c.snap(7.0);
            let title = if n.is_locked { format!("{} {}", super::LOCK, tab_title(n)) } else { tab_title(n) };
            let style = TextStyle::new(fonts, 12.0).weight(if active { BOLD } else { REGULAR });
            let title = Text::new(&title, &style, Fit::Trim((right - c.snap(1.0) - left).max(0.0)));
            let y = c.snap(r.center().y - c.snap(title.size.h) / 2.0);
            c.text(&title, Point::new(left, y), p.ink().fade(if active { 0.95 } else { 0.68 }));
            if let Some(close) = close {
                if s.hot.is_some_and(|at| close.contains(at)) {
                    c.fill_round(close, 4.0, color(p.ink, 0x22));
                }
                c.centered("\u{E8BB}", &TextStyle::new(ICONS, 8.0), close.center(), p.ink().fade(0.75));
            }
            if let Some(badge) = badge {
                paint_mark(n, &p, badge, c);
            }
        };
        c.clip(s.viewport, |c| {
            for &id in &s.ids {
                if moving.is_none_or(|(moving, _)| moving != id) {
                    paint(c, id, 0.0);
                }
            }
            if let Some((id, offset)) = moving {
                paint(c, id, offset);
            }
        });
    }

    /// Width, in pixels, for this many tabs to show their titles (up to four; more get narrower).
    pub fn width_for_tabs(&self, count: usize) -> i32 {
        ((24.0 + 57.0 + 78.0 * count.min(4) as f64) * self.win.scale() as f64) as i32
    }

    /// True when the mouse is over the part of this note that takes other notes: its top.
    pub fn takes_drop_at(&self, cursor: PixelPoint) -> bool {
        if !self.win.visible() || self.motion.flying() {
            return false;
        }
        let b = self.win.bounds();
        let inset = super::shadow_inset(self.win);
        let height = (b.height - 2 * inset).min((84.0 * self.win.scale()) as i32);
        PixelRect::new(b.x + inset, b.y + inset, b.width - 2 * inset, height).contains(cursor)
    }
}

fn paint_mark(note: &Note, p: &Paper, r: Rect, c: &Canvas) {
    if note.is_important && note_marks::is_flower(&note.mark) {
        mark::paint_flower(&note.mark, Rect::new(r.x, c.snap(r.center().y - r.w / 2.0), r.w, r.w), c);
        return;
    }
    let edge = if note.is_important { Color::hex(if p.dark { 0xF4D35E } else { 0x1F2A5C }) } else { p.ink().fade(0.5) };
    let size = c.snap(13.0);
    let at = Point::new(c.snap(r.center().x - size / 2.0), c.snap(r.center().y - size / 2.0));
    let star = mark::star(size, 1.1, c);
    c.translate(at.x, at.y, |c| {
        if note.is_important {
            c.fill_path(&star, edge);
        }
        c.stroke_path(&star, edge, mark::rounded(1.1));
    });
}

/// Mouse events for the strip: every move, leaving, presses, releases and the wheel over a tab, a release of any kind.
/// True when it was the strip's.
pub fn event(app: &mut App, id: Guid, e: &Event) -> bool {
    let m = &mut app.notes;
    let effects = motion::effects_on(m);
    let Some(w) = m.window(id).filter(|w| w.grouped()) else { return false };
    let (win, s) = (w.win, &mut w.tabs);
    let at = e.at();
    let hit = at.and_then(|at| s.hit(at));
    let spots_at = hit.and_then(|tab| s.rect(tab).map(|r| (tab, r, s.width(tab) >= 88.0, s.scale)));
    let buttons = spots_at.and_then(|(tab, r, wide, scale)| {
        let (close, mark) = spots(r, m.note(tab)?, tab == id, true, wide, scale);
        Some((close, mark))
    });
    let Some(w) = m.window(id) else { return false };
    let s = &mut w.tabs;
    let on_close = buttons.and_then(|b| b.0).is_some_and(|r| at.is_some_and(|p| r.contains(p)));
    let on_mark = buttons.and_then(|b| b.1).filter(|r| at.is_some_and(|p| r.contains(p)));
    match *e {
        Event::MouseMove { at, .. } => {
            if s.hot != Some(at) {
                let redraw = s.hit(at).is_some() || s.hot.and_then(|p| s.hit(p)).is_some() || s.held.is_some();
                s.hot = Some(at);
                if redraw {
                    win.invalidate();
                }
            }
            if s.held.is_some() {
                drag_tab(m, id, at);
                return true;
            }
            if let Some(tab) = hit.and_then(|tab| m.note(tab)) {
                if let Some(r) = buttons.and_then(|b| b.0).filter(|_| on_close) {
                    win.tip(r, t("Close note (Ctrl+W)"));
                } else if let Some(r) = on_mark {
                    win.tip(r, super::star_tip(tab));
                } else if tab.id != id {
                    let (id_to_tip, title) = (tab.id, tab_title(tab));
                    if let Some(r) = m.window(id).and_then(|w| w.tabs.rect(id_to_tip)) {
                        win.tip(r, title);
                    }
                }
            }
            hit.is_some()
        }
        Event::MouseLeave | Event::CaptureLost => {
            if s.hot.take().is_some() || (matches!(e, Event::CaptureLost) && s.held.is_some()) {
                win.invalidate();
            }
            if matches!(e, Event::CaptureLost) {
                s.held = None;
            }
            false
        }
        Event::Wheel { notches, .. } => {
            s.scroll_to(s.scroll - notches * 60.0);
            win.invalidate();
            true
        }
        Event::MouseDown { button: Button::Middle, .. } if hit.is_some() => {
            m.close_note(hit.unwrap());
            true
        }
        Event::MouseDown { at, button: Button::Left, .. } => {
            let Some(tab) = hit else { return true };
            if !on_close && !(tab == id && on_mark.is_some()) {
                super::end_title_edit(m, id, true);
                if let Some(w) = m.window(id) {
                    let original = w.tabs.ids.iter().position(|id| *id == tab).unwrap_or(0);
                    w.tabs.held = Some(Grab { id: tab, press: at, moved: false, offset: 0.0, original });
                    w.tabs.settle = None;
                    win.capture_mouse();
                }
            }
            true
        }
        Event::MouseUp { button: Button::Right, .. } if hit.is_some() => {
            tab_menu(win, id, hit.unwrap());
            true
        }
        Event::MouseUp { button: Button::Left, .. } => {
            if let Some(grab) = s.held.take() {
                win.release_mouse();
                win.invalidate();
                if grab.moved {
                    if effects && s.ids.get(grab.original) == Some(&grab.id) {
                        s.settle = Some((grab.id, Anim::new(grab.offset as f64, 0.0, 140.0, OUT)));
                    } else {
                        s.reveal = true;
                    }
                } else if grab.id == id {
                    super::size::schedule_rename(win, id);
                } else {
                    m.show_tab(grab.id);
                }
                true
            } else if let Some(tab) = hit.filter(|_| on_close) {
                m.close_note(tab);
                true
            } else if let Some(mark) = on_mark.filter(|_| hit == Some(id)) {
                mark::open_picker(m, id, mark);
                true
            } else {
                false
            }
        }
        _ => false,
    }
}

/// Takes in what the tabs show when it has changed.
pub fn update_tabs(m: &mut NoteManager, id: Guid) {
    let ids = m.tabs(id);
    let mut signature = DefaultHasher::new();
    ids.hash(&mut signature);
    if ids.len() > 1 {
        if let Some(note) = m.note(id) {
            let title = super::title_style(note);
            (title.fonts, title.size.to_bits()).hash(&mut signature);
        }
        for note in ids.iter().filter_map(|id| m.note(*id)) {
            (tab_title(note), note.is_important, &note.mark, &note.color, note.is_locked).hash(&mut signature);
        }
    }
    let signature = signature.finish();
    let Some(w) = m.window(id) else { return };
    if w.tabs.signature != signature {
        w.tabs.ids = ids;
        w.tabs.signature = signature;
        w.tabs.reveal = true;
    }
    w.tabs.front = id;
    w.win.invalidate();
}

fn drag_tab(m: &mut NoteManager, id: Guid, at: Point) {
    let Some(w) = m.window(id) else { return };
    let s = &mut w.tabs;
    let Some(mut g) = s.held.take() else { return };
    if !g.moved && (at.x - g.press.x).hypot(at.y - g.press.y) < 6.0 {
        s.held = Some(g);
        return;
    }
    g.moved = true;
    if at.y < s.viewport.y - 16.0 || at.y > s.viewport.bottom() + 16.0 {
        w.win.release_mouse();
        m.detach_tab(g.id, Some(input::cursor()));
        return;
    }
    if let Some(i) = s.ids.iter().position(|id| *id == g.id) {
        let want = place_at(s.ids.iter().map(|id| s.slot(*id)), at.x - s.viewport.x + s.scroll);
        if want != i {
            let before = s.rect(g.id).map_or(0.0, |r| r.x);
            s.ids.remove(i);
            s.ids.insert(want, g.id);
            g.press.x += s.rect(g.id).map_or(before, |r| r.x) - before;
        }
        g.offset = at.x - g.press.x;
        let tab = g.id;
        s.held = Some(g);
        w.win.invalidate();
        if want != i {
            m.move_tab(tab, want);
        }
    } else {
        w.win.release_mouse();
    }
}

fn tab_menu(win: opennote_ui::WinId, front: Guid, tab: Guid) {
    Menu::new()
        .item(Item::new(t("Take out of the tabs"), move |a: &mut App| a.notes.detach_tab(tab, None)))
        .separator()
        .item(Item::new(t("Close note"), move |a: &mut App| a.notes.close_note(tab)).keys(if front == tab { "Ctrl+W" } else { "" }))
        .item(Item::new(t("Close all tabs"), move |a: &mut App| a.notes.close_all_tabs(tab)))
        .item(Item::new(t("Archive note"), move |a: &mut App| a.notes.archive_note(tab)).keys(if front == tab { "Ctrl+D" } else { "" }))
        .open(win, At::Mouse);
}

/// Ctrl+Tab and Ctrl+Shift+Tab; false when there is only one.
pub fn next_tab(m: &mut NoteManager, id: Guid, step: i32) -> bool {
    let tabs = m.tabs(id);
    let Some(at) = tabs.iter().position(|n| *n == id).filter(|_| tabs.len() > 1) else { return false };
    m.show_tab(tabs[(at as i32 + step).rem_euclid(tabs.len() as i32) as usize]);
    true
}

/// Takes the place of the window that showed the group until now.
pub fn move_to_saved_place(m: &mut NoteManager, id: Guid) {
    if let Some((w, n)) = m.both(id).filter(|(_, n)| n.width > 0) {
        w.win.set_bounds(PixelRect::new(n.x, n.y, n.width, n.height));
    }
}

/// Another tab comes to the front: finish what only makes sense while this note shows.
pub fn leave_front(m: &mut NoteManager, id: Guid) {
    super::finish_input(m, id);
    motion::end_motion(m, id);
    let Some(w) = m.window(id) else { return };
    super::size::cancel_rename(w.win);
    super::media::stop_media(w);
    w.win.hide();
}

/// A note is held over this one: it swells, ready to take it (and shrinks back when the other goes away).
pub fn swell(m: &mut NoteManager, id: Guid, on: bool) {
    let effects = motion::effects_on(m);
    let Some(w) = m.window(id) else { return };
    let size = if on { swollen(w) } else { [1.0; 2] };
    stretch(w, size, if on { 460.0 } else { 180.0 }, if on { SPRING } else { OUT }, effects);
    super::fade_to(&mut w.tabs.cover, if on && effects { 1.0 } else { 0.0 }, effects);
    w.win.invalidate();
}

fn swollen(w: &NoteWindow) -> [f64; 2] {
    let b = w.win.bounds();
    let scale = w.win.scale() as f64;
    [b.width, b.height].map(|length| 1.0 + (16.0 / (length as f64 / scale).max(1.0)).min(0.055))
}

fn stretch(w: &mut NoteWindow, to: [f64; 2], ms: f64, ease: Ease, effects: bool) {
    for (axis, to) in w.squeeze.iter_mut().zip(to) {
        if effects {
            axis.go(to, ms, ease);
        } else {
            axis.set(1.0);
        }
    }
    w.win.invalidate();
}

/// The front of the group after a drop: takes over at the size the other had swollen to, and settles with a small bounce.
pub fn land(m: &mut NoteManager, id: Guid) {
    motion::stop_motion(m, id);
    let effects = motion::effects_on(m);
    let Some(w) = m.window(id) else { return };
    motion::finish_fade(w);
    let at = w.win.bounds();
    w.win.present_at(PixelPoint { x: at.x, y: at.y }, 1.0);
    w.squeeze = if effects { swollen(w).map(|from| Anim::new(from, 1.0, 520.0, SPRING)) } else { [Anim::fixed(1.0); 2] };
}

/// Pops out as a note of its own.
pub fn pop_out(m: &mut NoteManager, id: Guid) {
    if motion::effects_on(m) {
        if let Some(w) = m.window(id) {
            w.squeeze = [Anim::new(0.9, 1.0, 380.0, SPRING); 2];
            w.win.invalidate();
        }
    }
}

/// Goes on as a drag of this window (its tab was just pulled out and the button is still down): `super::drag_header`.
pub fn carry_on(m: &mut NoteManager, id: Guid) {
    super::drag_header(m, id, false);
}

/// Looks for a note under the mouse while this one is dragged. Held there for a moment, it offers to take it.
pub fn track_drop(m: &mut NoteManager, id: Guid) {
    let Some(w) = m.window(id) else { return };
    let Some(held) = w.held else { return };
    let cursor = input::cursor();
    let far = (cursor.x - held.from.x).abs().max((cursor.y - held.from.y).abs()) as f32 >= 28.0 * w.win.scale();
    let now = time::now();
    let under = if far && !w.motion.bin_hot() { m.note_under(id, cursor) } else { None };
    let Some(w) = m.window(id) else { return };
    if w.tabs.candidate != under {
        clear_drop(m, id);
        let Some(w) = m.window(id) else { return };
        (w.tabs.candidate, w.tabs.since) = (under, now);
    }
    let effects = motion::effects_on(m);
    let Some(w) = m.window(id) else { return };
    if let Some(into) = under.filter(|_| now - w.tabs.since >= 180.0) {
        let changed = !w.tabs.drop_hot || w.tabs.drop_visual != effects;
        w.tabs.drop_hot = true;
        w.tabs.drop_visual = effects;
        if !changed {
            return;
        }
        stretch(w, [0.9; 2], 200.0, OUT, effects);
        motion::fade_to(w, 0.8, effects);
        swell(m, into, true);
    }
}

pub(super) fn hot_target(w: &NoteWindow) -> Option<Guid> {
    w.tabs.candidate.filter(|_| w.tabs.drop_hot)
}

pub(super) fn clear_drop(m: &mut NoteManager, id: Guid) {
    let effects = motion::effects_on(m);
    let Some(w) = m.window(id) else { return };
    if let Some(into) = take_target(w) {
        stretch(w, [1.0; 2], 200.0, OUT, effects);
        motion::fade_to(w, 1.0, effects);
        swell(m, into, false);
    }
}

pub(super) fn take_target(w: &mut NoteWindow) -> Option<Guid> {
    let candidate = w.tabs.candidate.take();
    w.tabs.drop_visual = false;
    candidate.filter(|_| std::mem::take(&mut w.tabs.drop_hot))
}

pub(super) fn tab_point(w: &NoteWindow) -> PixelPoint {
    let b = w.win.bounds();
    let scale = w.win.scale();
    let width = b.width as f32 / scale - 24.0;
    let x = if w.grouped() { (width - 60.0).min((w.tabs.ids.len() as f32 + 0.5) * MIN) } else { width * 0.55 };
    PixelPoint { x: b.x + ((12.0 + x) * scale) as i32, y: b.y + (29.0 * scale) as i32 }
}

pub fn tab_title(note: &Note) -> String {
    let title = note.title();
    if title.is_empty() { t("Untitled").into() } else { title }
}

/// "Put into another note": the notes on the desktop this one can join.
pub fn join_menu(m: &NoteManager, id: Guid) -> Item {
    let mut menu = Menu::new();
    let others = m.joinable_for(id);
    for other in others.iter().filter_map(|n| m.note(*n)) {
        let into = other.id;
        let icon = Icon::Swatch(super::color(super::Paper::of(other).strip, 255));
        let name = Text::new(&tab_title(other), &TextStyle::new(SYSTEM, 12.0), Fit::Trim(220.0));
        let _ = name; // shortcut: a long title isn't cut at 220 DIPs yet, the menu has no widest item
        menu.push(Item::new(tab_title(other), move |a: &mut App| a.notes.merge_notes(id, into)).icon(icon));
    }
    Item::submenu(t("Put into another note as a tab"), menu).enabled(!others.is_empty())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn widths_and_strip_slots_match_wpf() {
        assert_eq!(tab_widths(284.0 - 24.0, 2), (78.0, 125.0));
        assert_eq!(tab_widths(393.0 - 24.0, 4), (67.0, 111.0));
        assert_eq!(tab_widths(393.0 - 24.0, 9), (52.0, 52.0));
        let widths = [52.0, 101.0, 52.0];
        assert_eq!(place_at(widths.into_iter(), -1.0), 0);
        assert_eq!(place_at(widths.into_iter(), 51.9), 0);
        assert_eq!(place_at(widths.into_iter(), 52.0), 1);
        assert_eq!(place_at(widths.into_iter(), 999.0), 2);
    }
}
