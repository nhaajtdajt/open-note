//! The star or flower on a note's corner, and the little menu that picks one (ApplyStar, OpenMarkPicker).

use super::{set_mark, work_areas};
use crate::note_manager::NoteManager;
use opennote_core::ui::t;
use opennote_core::{note_marks, screen_math, Guid, Note};
use opennote_ui::gfx::*;
use opennote_ui::widgets::Press;
use opennote_ui::{Anim, Cursor, Ease, Event, PixelPoint, PixelRect, Place, WinId, WindowSpec};
use std::cell::RefCell;

const STAR: &str =
    "M 10,1.7 L 12.65,7.26 L 18.75,8.06 L 14.28,12.29 L 15.41,18.34 L 10,15.4 L 4.59,18.34 L 5.72,12.29 L 1.25,8.06 L 7.35,7.26 Z";
const NAVY: Color = Color::hex(0x1F2A5C);
/// The badge inside its button.
const BADGE: f32 = 31.0;
/// The whole button.
pub const BUTTON: f32 = 38.0;
const LAND: Ease = Ease::BackOut(0.8);

/// The star in a box of this size, with the room a pen of this width needs. It is wider than tall: WPF puts it in
/// the middle, on a whole pixel.
pub fn star(size: f32, pen: f32, c: &Canvas) -> Path {
    let star = Path::parse(STAR).uniform(Size::new(size, size), pen);
    let down = c.snap((size - star.bounds().h - pen) / 2.0);
    star.transformed(&Matrix::translation(0.0, down))
}

/// The same, this far inside the badge.
fn star_inside(margin: f32, pen: f32, c: &Canvas, draw: impl FnOnce(&Canvas, Path)) {
    let margin = c.snap(margin);
    c.translate(margin, margin, |c| draw(c, star(badge(c) - margin * 2.0, pen, c)));
}

/// The badge's size, on whole pixels.
fn badge(c: &Canvas) -> f32 {
    c.snap(BADGE)
}

fn badge_box(c: &Canvas) -> Rect {
    Rect::new(0.0, 0.0, badge(c), badge(c))
}

pub fn rounded(width: f32) -> Pen {
    Pen { joins: true, ..Pen::new(width) }
}

/// A flower's picture (Assets/marks).
fn flower_file(id: &str) -> Option<&'static [u8]> {
    Some(match id {
        "blue" => include_bytes!("../../../../../src/OpenNote/Assets/marks/blue.png"),
        "clover" => include_bytes!("../../../../../src/OpenNote/Assets/marks/clover.png"),
        "daisy" => include_bytes!("../../../../../src/OpenNote/Assets/marks/daisy.png"),
        "pink" => include_bytes!("../../../../../src/OpenNote/Assets/marks/pink.png"),
        "red" => include_bytes!("../../../../../src/OpenNote/Assets/marks/red.png"),
        "yellow" => include_bytes!("../../../../../src/OpenNote/Assets/marks/yellow.png"),
        _ => return None,
    })
}

thread_local! {
    /// Flowers at the sizes shown, and shadows, shared by every note: (what, width in pixels).
    static PICTURES: RefCell<Vec<((String, u32), Image)>> = const { RefCell::new(vec![]) };
}

fn kept(what: &str, width: u32, make: impl FnOnce() -> Option<Image>) -> Option<Image> {
    let key = (what.to_string(), width);
    if let Some(found) = PICTURES.with_borrow(|p| p.iter().find(|(k, _)| *k == key).map(|(_, i)| i.clone())) {
        return Some(found);
    }
    let made = make()?;
    PICTURES.with_borrow_mut(|p| p.push((key, made.clone())));
    Some(made)
}

/// Draws a flower in a square box.
pub fn paint_flower(id: &str, r: Rect, c: &Canvas) {
    let width = (r.w * c.scale()).round() as u32;
    if let Some(picture) = kept(id, width, || Image::from_bytes(flower_file(id)?, width).ok()) {
        c.image(&picture, r);
    }
}

/// What a drawing of the badge's size may stick out of it, in DIPs.
const SPREAD: f32 = 6.0;

/// Makes the soft shadow (blur 4) of the star or a flower, which can't be done while a window is being painted.
fn prepare_shadow(mark: &str, scale: f32) {
    let size = Size::new(BADGE + SPREAD * 2.0, BADGE + SPREAD * 2.0);
    kept(&format!("{mark} shadow"), (size.w * scale).round() as u32, || {
        let shape = draw_pixels(size, scale, |c| c.translate(SPREAD, SPREAD, |c| if mark == "star" { paint_halo(c) } else { paint_flower(mark, badge_box(c), c) }));
        Image::new(&shape.shadow(4.0 * scale, Color::BLACK.fade(0.35))).ok()
    });
}

fn paint_shadow(mark: &str, c: &Canvas) {
    let (scale, size) = (c.scale(), BADGE + SPREAD * 2.0);
    if let Some(shadow) = kept(&format!("{mark} shadow"), (size * scale).round() as u32, || None) {
        let size = shadow.size(scale);
        let out = SPREAD + (size.w - BADGE - SPREAD * 2.0) / 2.0;
        c.image(&shadow, Rect::at(Point::new(-out, 1.5 - out), size));
    }
}

/// Not marked, the star is a plain upright outline inside the corner. Marking it lights it up,
/// tilts it and flies it out to the corner, where it overlaps the edge of the note (a little
/// overshoot as it lands, and a flash of light); un-marking takes it back, quicker. A flower appears
/// where the star would land, with a little spin.
pub struct Mark {
    /// What the corner shows: "" when not important, "star", or a flower's id. None before the first time.
    shown: Option<String>,
    flower: String,
    size: Anim,
    turn: Anim,
    x: Anim,
    y: Anim,
    lit: Anim,
    outline: Anim,
    flower_shown: Anim,
    flower_size: Anim,
    flower_turn: Anim,
    flash_size: Anim,
    /// Up, then down.
    flash: [Anim; 2],
}

impl Default for Mark {
    fn default() -> Self {
        let still = Anim::fixed;
        Mark {
            shown: None,
            flower: String::new(),
            size: still(0.68),
            turn: still(0.0),
            x: still(8.0),
            y: still(10.0),
            lit: still(0.0),
            outline: still(0.7),
            flower_shown: still(0.0),
            flower_size: still(0.4),
            flower_turn: still(0.0),
            flash_size: still(0.5),
            flash: [still(0.0); 2],
        }
    }
}

impl Mark {
    /// `scale`: the window's, for the pictures that are made here.
    pub fn show(&mut self, note: &Note, scale: f32, animate: bool) {
        let shown = match () {
            _ if !note.is_important => "",
            _ if note_marks::is_flower(&note.mark) => &note.mark,
            _ => "star",
        };
        if !shown.is_empty() {
            prepare_shadow(shown, scale);
        }
        if self.shown.as_deref() == Some(shown) {
            return;
        }
        let animate = self.shown.replace(shown.into()).is_some() && animate;
        let (on, flower) = (shown == "star", !matches!(shown, "" | "star"));
        let to = |a: &mut Anim, to: f64, ms: f64, ease: Ease, from: Option<f64>| match from {
            _ if !animate => a.set(to),
            Some(from) => *a = Anim::new(from, to, ms, ease),
            None => a.go(to, ms, ease),
        };
        let ease = Ease::QuarticOut;
        let (ms, landing) = if on { (340.0, LAND) } else { (220.0, ease) };
        to(&mut self.size, if on { 1.0 } else { 0.68 }, ms, landing, None);
        to(&mut self.turn, if on { 12.0 } else { 0.0 }, ms, landing, None);
        to(&mut self.x, if on { 0.0 } else { 8.0 }, ms - 40.0, ease, None);
        to(&mut self.y, if on { 0.0 } else { 10.0 }, ms - 40.0, ease, None);
        to(&mut self.lit, if on { 1.0 } else { 0.0 }, if on { 160.0 } else { 140.0 }, ease, None);
        let marked = !shown.is_empty();
        to(&mut self.outline, if marked { 0.0 } else { 0.7 }, if marked { 120.0 } else { 200.0 }, ease, None);

        if flower {
            self.flower = shown.into();
        }
        let only = |v: f64| flower.then_some(v);
        to(&mut self.flower_shown, if flower { 1.0 } else { 0.0 }, if flower { 180.0 } else { 140.0 }, ease, None);
        let (size, ms, landing) = if flower { (1.0, 560.0, LAND) } else { (0.4, 200.0, ease) };
        to(&mut self.flower_size, size, ms, landing, only(0.3));
        to(&mut self.flower_turn, if flower { 12.0 } else { 0.0 }, if flower { 700.0 } else { 200.0 }, ease, only(-200.0));
        if marked && animate {
            self.flash_size = Anim::new(0.5, 1.1, 460.0, ease);
            self.flash = [Anim::new(0.0, 1.0, 110.0, Ease::Linear), Anim::new(1.0, 0.0, 350.0, ease).after(110.0)];
        }
    }

    /// `button`: its place in the window.
    pub fn paint(&self, button: Rect, hot: bool, ink: Color, c: &Canvas) {
        let middle = badge_box(c).center();
        let inset = c.snap((BUTTON - BADGE) / 2.0);
        let hover = if hot { 1.14 } else { 1.0 };
        // Each is scaled and turned around the badge's middle.
        let placed = |c: &Canvas, size: f32, turn: f32, draw: &dyn Fn(&Canvas)| c.rotated(turn, middle, |c| c.scaled(size, size, middle, draw));
        let flash = if self.flash[0].running() { self.flash[0].get() } else { self.flash[1].get() };
        let [size, turn, x, y, lit, outline] = [&self.size, &self.turn, &self.x, &self.y, &self.lit, &self.outline].map(Anim::get);
        let [flower_shown, flower_size, flower_turn, flash_size] = [&self.flower_shown, &self.flower_size, &self.flower_turn, &self.flash_size].map(Anim::get);
        c.translate(button.x + inset, button.y + inset, |c| {
            c.scaled(hover, hover, middle, |c| {
                if flash > 0.0 {
                    let light = [(0.0, Color(0xCCFFF3A8)), (0.5, Color(0x66FFD84A)), (1.0, Color(0x00FFD84A))].map(|(at, color)| (at, color.fade(flash)));
                    // Bigger than the badge, which cuts it off.
                    let r = c.snap(34.0) / 2.0;
                    c.scaled(flash_size, flash_size, middle, |c| c.clip(badge_box(c), |c| c.fill_ellipse(middle, r, r, Brush::Radial(&light))));
                }
                c.translate(x, y, |c| {
                    placed(c, size, turn, &|c| {
                        if outline > 0.0 {
                            star_inside(3.0, 1.9, c, |c, star| c.stroke_path(&star, ink.fade(outline), rounded(1.9)));
                        }
                        c.opacity(lit, paint_star);
                    })
                });
                placed(c, flower_size, flower_turn, &|c| {
                    c.opacity(flower_shown, |c| {
                        paint_shadow(&self.flower, c);
                        paint_flower(&self.flower, badge_box(c), c);
                    })
                });
            })
        });
    }
}

/// The lit star: navy with a white halo and a soft shadow.
fn paint_star(c: &Canvas) {
    paint_shadow("star", c);
    paint_halo(c);
    star_inside(3.0, 1.8, c, |c, star| {
        c.fill_path(&star, NAVY);
        c.stroke_path(&star, NAVY, rounded(1.8));
    });
}

fn paint_halo(c: &Canvas) {
    star_inside(1.0, 4.2, c, |c, halo| {
        c.fill_path(&halo, Color::WHITE);
        c.stroke_path(&halo, Color::WHITE, rounded(4.2));
    });
}

// ---------- The picker ----------

/// The star's little menu: the star or one of the flowers marks the note as important (the one in use is
/// ringed); ✕ takes the mark off.
pub struct Picker {
    pub win: WinId,
    choices: Vec<Choice>,
    appearing: Anim,
    paper: Rect,
}

struct Choice {
    press: Press,
    /// None takes the mark off.
    mark: Option<&'static str>,
    tip: &'static str,
    picked: bool,
}

/// `below`: the star button or a tab's mark, in the note's window.
pub fn open_picker(m: &mut NoteManager, id: Guid, below: Rect) {
    let Some((w, note)) = m.both(id) else { return };
    let current = note.is_important.then(|| if note_marks::is_flower(&note.mark) { note.mark.as_str() } else { note_marks::STAR });
    let marks = [(note_marks::STAR, "Star")].into_iter().chain(note_marks::FLOWERS).map(|(mark, name)| (Some(mark), name));
    let px = |v| snap(v, w.win.scale());
    let (border, row, face) = (px(1.0), px(5.0), px(36.0));
    let cell = face + 2.0 * border;
    let [left, top, right, bottom] = [6.0, 4.0, 10.0, 12.0].map(px);
    let inset = row + 2.0 * border;
    let choices: Vec<Choice> = marks
        .chain(note.is_important.then_some((None, "Remove the mark")))
        .enumerate()
        .map(|(i, (mark, tip))| Choice {
            press: Press::at(Rect::new(left + inset + cell * i as f32, top + inset, face, face)),
            mark,
            tip: t(tip),
            picked: mark.is_some() && mark == current,
        })
        .collect();
    let rim = 2.0 * (row + border);
    let paper = Rect::new(left, top, cell * choices.len() as f32 + rim, cell + rim);
    let size = Size::new(paper.right() + right, paper.bottom() + bottom);
    if let Some(old) = w.picker.take() {
        old.win.destroy();
    }
    let target = below.offset(-left, 0.0).pad(0.0, bottom, 0.0, top);
    let win = open_popup(w.win, target, size, 2.0, false);
    w.picker = Some(Picker { win, choices, appearing: Anim::new(0.0, 1.0, 150.0, Ease::Linear), paper });
    win.show();
}

/// Makes a popup of an app window as WPF's Popup does: a click elsewhere closes it. Placed below (or `above`) a part
/// of the window, on the other side when there is no room, `dx` DIPs to the right.
pub fn open_popup(owner: WinId, part: Rect, size: Size, dx: f32, above: bool) -> WinId {
    let scale = owner.scale();
    let px = |v: f32| (v * scale).round() as i32;
    let (a, b) = (owner.to_screen(part.origin()), owner.to_screen(Point::new(part.right(), part.bottom())));
    let target = PixelRect::new(a.x, a.y, b.x - a.x, b.y - a.y);
    let area = screen_math::area_for(PixelPoint { x: a.x, y: a.y }, &work_areas());
    let place = beside(target, (px(size.w), px(size.h)), px(dx), above, area);
    let spec = WindowSpec { place: Place::At(place), topmost: true, no_activate: true, light_dismiss: true, owner: Some(owner), ..Default::default() };
    spec.create()
}

fn beside(target: PixelRect, (w, h): (i32, i32), dx: i32, above: bool, area: PixelRect) -> PixelRect {
    let (over, under) = (target.y - h, target.bottom());
    let (wanted, other) = if above { (over, under) } else { (under, over) };
    let fits = |y: i32| y >= area.y && y + h <= area.bottom();
    let y = if !fits(wanted) && fits(other) { other } else { wanted };
    let within = |v: i32, from: i32, to: i32| v.min(to).max(from);
    PixelRect::new(within(target.x + dx, area.x, area.right() - w), within(y, area.y, area.bottom() - h), w, h)
}

pub fn picker_event(m: &mut NoteManager, id: Guid, e: &Event) -> bool {
    let Some(w) = m.window(id) else { return false };
    let Some(picker) = &mut w.picker else { return false };
    let win = picker.win;
    let mut chosen = None;
    for choice in &mut picker.choices {
        if choice.press.event(win, e) {
            chosen = Some(choice.mark);
        }
        if choice.press.hot && matches!(e, Event::MouseMove { .. }) {
            win.set_cursor(Cursor::Hand);
            win.tip(choice.press.rect, choice.tip);
        }
    }
    if chosen.is_some() || matches!(e, Event::Dismissed) {
        w.picker = None;
        win.destroy();
    }
    if let Some(mark) = chosen {
        set_mark(m, id, mark);
    }
    true
}

impl Picker {
    pub fn paint(&self, c: &Canvas) {
        c.opacity(self.appearing.get(), |c| {
            let r = self.paper;
            c.shadow(r.offset(0.0, 2.0), 22.0, 10.0, Color::BLACK.fade(0.22 * 0xF7 as f32 / 255.0));
            c.border(r, 22.0, 1.0, Color(0x22000000), Color(0xF7FFFDF8));
            for choice in &self.choices {
                let face = choice.press.rect;
                let back = if choice.picked { NAVY.with_alpha(0x2E) } else if choice.press.hot { Color(0x16000000) } else { Color::CLEAR };
                c.fill_round(face, 18.0, back);
                match choice.mark {
                    Some(note_marks::STAR) => {
                        let size = c.snap(22.0);
                        let inset = c.snap((face.w - size) / 2.0);
                        let path = star(size, 1.2, c);
                        c.translate(face.x + inset, face.y + inset, |c| {
                            c.fill_path(&path, NAVY);
                            c.stroke_path(&path, NAVY, rounded(1.2));
                        });
                    }
                    Some(flower) => paint_flower(flower, face.inset(c.snap(4.0)), c),
                    None => c.centered("✕", &TextStyle::new(SYSTEM, 15.0), face.center(), Color::hex(0x5A5048)),
                }
            }
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_popup_stays_on_the_screen() {
        let area = PixelRect::new(0, 0, 1000, 800);
        let at = |x, y, above| {
            let r = beside(PixelRect::new(x, y, 40, 20), (300, 50), 2, above, area);
            (r.x, r.y)
        };
        assert_eq!(at(100, 100, false), (102, 120));
        assert_eq!(at(100, 100, true), (102, 50));
        assert_eq!(at(100, 760, false), (102, 710), "no room below");
        assert_eq!(at(100, 30, true), (102, 50), "no room above");
        assert_eq!(at(900, 100, false), (700, 120));
        assert_eq!(at(-50, 100, false), (0, 120));
    }

    #[test]
    fn every_flower_has_its_picture() {
        for (id, _) in note_marks::FLOWERS {
            assert!(Image::from_bytes(flower_file(id).unwrap(), 31).is_ok(), "{id}");
        }
    }
}
