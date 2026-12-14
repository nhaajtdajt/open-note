//! Scroll bars: the app's thin one (App.xaml), and Windows' usual one as WPF draws it.

use crate::event::{Button, Event};
use crate::gfx::*;
use crate::run::WinId;

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum BarLook {
    /// 8 wide, only a thumb, in the window's text color.
    Thin(Color),
    /// 17 wide, with arrows.
    Classic,
}

impl BarLook {
    /// How much room it takes beside the content.
    pub fn width(self) -> f32 {
        match self {
            BarLook::Thin(_) => 8.0,
            BarLook::Classic => 17.0,
        }
    }
}

#[derive(Clone, Copy, PartialEq, Debug, Default)]
enum Part {
    #[default]
    None,
    Less,
    More,
    Thumb,
    Track,
}

/// Set `rect`, `extent`, `view` and `value` when laying out; read `value` after an event it took.
#[derive(Clone, Debug)]
pub struct ScrollBar {
    pub look: BarLook,
    pub horizontal: bool,
    pub rect: Rect,
    /// Size of the content, size of the part that shows, and how far it is scrolled.
    pub extent: f32,
    pub view: f32,
    pub value: f32,
    /// What an arrow moves.
    pub step: f32,
    hot: Part,
    /// Where in the thumb it is held.
    grip: Option<f32>,
}

impl ScrollBar {
    pub fn new(look: BarLook, horizontal: bool) -> Self {
        Self { look, horizontal, rect: Rect::default(), extent: 0.0, view: 0.0, value: 0.0, step: 16.0, hot: Part::None, grip: None }
    }

    pub fn max(&self) -> f32 {
        (self.extent - self.view).max(0.0)
    }

    pub fn set(&mut self, value: f32) {
        self.value = value.clamp(0.0, self.max());
    }

    pub fn dragging(&self) -> bool {
        self.grip.is_some()
    }

    fn along(&self, p: Point) -> f32 {
        if self.horizontal { p.x } else { p.y }
    }

    /// Start and length of the thumb's way.
    fn track(&self) -> (f32, f32) {
        let (start, len) = if self.horizontal { (self.rect.x, self.rect.w) } else { (self.rect.y, self.rect.h) };
        let end = match self.look {
            BarLook::Thin(_) => 3.0,
            BarLook::Classic => 17.0,
        };
        (start + end, (len - end * 2.0).max(0.0))
    }

    fn thumb(&self) -> Rect {
        let (start, way) = self.track();
        let len = (way * self.view / self.extent.max(1e-3)).clamp(8.0_f32.min(way), way);
        let at = start + (way - len) * if self.max() > 0.0 { self.value / self.max() } else { 0.0 };
        if self.horizontal { Rect::new(at, self.rect.y, len, self.rect.h) } else { Rect::new(self.rect.x, at, self.rect.w, len) }
    }

    fn part(&self, p: Point) -> Part {
        if !self.rect.contains(p) || self.max() <= 0.0 {
            return Part::None;
        }
        let (start, way) = self.track();
        match self.along(p) {
            _ if self.thumb().contains(p) => Part::Thumb,
            at if at < start => Part::Less,
            at if at >= start + way => Part::More,
            _ => Part::Track,
        }
    }

    /// True when it took the event: look at `value` then.
    pub fn event(&mut self, win: WinId, e: &Event) -> bool {
        match e {
            Event::MouseMove { at, .. } => {
                if let Some(grip) = self.grip {
                    let ((start, way), len) = (self.track(), self.along(Point::new(self.thumb().w, self.thumb().h)));
                    if way > len {
                        self.set((self.along(*at) - grip - start) / (way - len) * self.max());
                    }
                    win.invalidate();
                    return true;
                }
                let hot = self.part(*at);
                if std::mem::replace(&mut self.hot, hot) != hot {
                    win.invalidate();
                }
                hot != Part::None
            }
            Event::MouseLeave if self.hot != Part::None => {
                self.hot = Part::None;
                win.invalidate();
                false
            }
            Event::MouseDown { at, button: Button::Left, .. } => {
                let part = self.part(*at);
                let classic = self.look == BarLook::Classic;
                match part {
                    Part::None => return false,
                    Part::Thumb => {
                        let thumb = self.thumb();
                        self.grip = Some(self.along(*at) - self.along(thumb.origin()));
                        win.capture_mouse();
                    }
                    // shortcut: holding an arrow doesn't repeat; add a timer if anyone holds one.
                    Part::Less if classic => self.set(self.value - self.step),
                    Part::More if classic => self.set(self.value + self.step),
                    Part::Track if classic => {
                        let up = self.along(*at) < self.along(self.thumb().origin());
                        self.set(self.value + if up { -self.view } else { self.view });
                    }
                    _ => {}
                }
                win.invalidate();
                true
            }
            Event::MouseUp { button: Button::Left, .. } | Event::CaptureLost if self.grip.is_some() => {
                self.grip = None;
                win.release_mouse();
                win.invalidate();
                true
            }
            _ => false,
        }
    }

    pub fn paint(&self, c: &Canvas) {
        let thumb = self.thumb();
        let held = self.grip.is_some();
        match self.look {
            BarLook::Thin(ink) => {
                if self.max() > 0.0 {
                    // The track is 8 wide less 2 at the right; the thumb is 4 wide in its middle.
                    let side = c.snap((c.snap(6.0) - 4.0) / 2.0);
                    let r = if self.horizontal { Rect::new(thumb.x, self.rect.y + side, thumb.w, 4.0) } else { Rect::new(self.rect.x + side, thumb.y, 4.0, thumb.h) };
                    c.fill_round(r.snap(c.scale()), 2.0, ink.fade(if held || self.hot == Part::Thumb { 0.5 } else { 0.28 }));
                }
            }
            BarLook::Classic => {
                c.fill_rect(self.rect.snap(c.scale()), Color::hex(0xF0F0F0));
                let on = self.max() > 0.0;
                for (part, back) in [(Part::Less, false), (Part::More, true)] {
                    let r = match (self.horizontal, back) {
                        (false, false) => Rect { h: 17.0, ..self.rect },
                        (false, true) => Rect::new(self.rect.x, self.rect.bottom() - 17.0, self.rect.w, 17.0),
                        (true, false) => Rect { w: 17.0, ..self.rect },
                        (true, true) => Rect::new(self.rect.right() - 17.0, self.rect.y, 17.0, self.rect.h),
                    };
                    if on && self.hot == part {
                        c.fill_rect(r.snap(c.scale()), Color::hex(0xDADADA));
                    }
                    let (m, way) = (r.center(), if back { 1.75 } else { -1.75 });
                    let p = |a: f32, b: f32| if self.horizontal { Point::new(m.x + b, m.y + a) } else { Point::new(m.x + a, m.y + b) };
                    let ink = Color::hex(if on { 0x606060 } else { 0xBFBFBF });
                    c.line(p(-3.5, -way), p(0.0, way), ink, 1.2);
                    c.line(p(0.0, way), p(3.5, -way), ink, 1.2);
                }
                if on {
                    let ink = if held { 0x606060 } else if self.hot == Part::Thumb { 0xA6A6A6 } else { 0xCDCDCD };
                    c.fill_rect(thumb.snap(c.scale()), Color::hex(ink));
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_thumb_follows_the_value_and_back() {
        let mut b = ScrollBar::new(BarLook::Thin(Color::BLACK), false);
        (b.rect, b.extent, b.view) = (Rect::new(100.0, 0.0, 8.0, 206.0), 400.0, 100.0);
        assert_eq!(b.thumb(), Rect::new(100.0, 3.0, 8.0, 50.0));
        b.set(1000.0);
        assert_eq!((b.value, b.thumb().bottom()), (300.0, 203.0));
        assert_eq!(b.part(Point::new(104.0, 10.0)), Part::Track);
        b.extent = 1e6;
        assert_eq!(b.thumb().h, 8.0, "never too small to grab");
        b.extent = 50.0;
        assert_eq!(b.part(Point::new(104.0, 10.0)), Part::None, "nothing to scroll");
    }
}
