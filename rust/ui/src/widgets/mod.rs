//! The controls of the app's windows. Each is a plain value the view keeps: give it its `rect` when
//! laying out, pass it the window's events and paint it.

mod buttons;
mod combo_box;
mod list;
mod scroll_bar;
mod text_box;

pub use buttons::{Button, ButtonLook, CheckBox, Press, Skin};
pub use combo_box::ComboBox;
pub use list::{List, RowState};
pub use scroll_bar::{BarLook, ScrollBar};
pub use text_box::TextBox;

use crate::gfx::*;
use crate::time;

/// How far along something is, 0 to 1.
pub fn progress(c: &Canvas, r: Rect, value: f32, ink: Color, back: Color) {
    c.fill_rect(r, back);
    c.fill_rect(Rect { w: r.w * value.clamp(0.0, 1.0), ..r }, ink);
}

/// A bar for waiting without knowing how long: a block a quarter as wide goes across in two seconds, again and
/// again. `since`: when it began ([`time::now`]). Keeps its window painting: stop drawing it when the wait is over.
pub fn waiting(c: &Canvas, r: Rect, since: f64, ink: Color, back: Color) {
    c.fill_rect(r, back);
    let mut t = 0.5;
    if time::animations_on() {
        time::keep_painting();
        t = ((time::now() - since) / 2000.0).fract() as f32;
    }
    c.clip(r, |c| c.fill_rect(Rect::new(r.x + (-0.375 + 1.5 * t) * r.w, r.y, r.w * 0.25, r.h), ink));
}

/// WPF's dotted rectangle around what the keyboard is on.
pub fn focus_dots(c: &Canvas, r: Rect) {
    let (dot, r) = (c.line_width(1.0), r.snap(c.scale()));
    let step = dot * 3.0;
    let spot = |x, y| c.fill_rect(Rect::new(x, y, dot, dot), Color::BLACK);
    for i in 0..(r.w / step).ceil() as usize {
        let x = r.x + i as f32 * step;
        spot(x, r.y);
        spot(x, r.bottom() - dot);
    }
    for i in 0..(r.h / step).ceil() as usize {
        let y = r.y + i as f32 * step;
        spot(r.x, y);
        spot(r.right() - dot, y);
    }
}
