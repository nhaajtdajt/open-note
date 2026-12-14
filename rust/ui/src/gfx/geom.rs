//! Points, rectangles and colors, in DIPs. (Places on the desktop are core's PixelPoint and PixelRect.)

#[derive(Clone, Copy, PartialEq, Debug, Default)]
pub struct Point {
    pub x: f32,
    pub y: f32,
}

impl Point {
    pub const fn new(x: f32, y: f32) -> Self {
        Self { x, y }
    }

    pub fn offset(self, dx: f32, dy: f32) -> Self {
        Self::new(self.x + dx, self.y + dy)
    }

    pub fn distance(self, to: Point) -> f32 {
        (self.x - to.x).hypot(self.y - to.y)
    }
}

#[derive(Clone, Copy, PartialEq, Debug, Default)]
pub struct Size {
    pub w: f32,
    pub h: f32,
}

impl Size {
    pub const fn new(w: f32, h: f32) -> Self {
        Self { w, h }
    }
}

#[derive(Clone, Copy, PartialEq, Debug, Default)]
pub struct Rect {
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
}

impl Rect {
    pub const fn new(x: f32, y: f32, w: f32, h: f32) -> Self {
        Self { x, y, w, h }
    }

    pub const fn at(p: Point, s: Size) -> Self {
        Self::new(p.x, p.y, s.w, s.h)
    }

    /// A rectangle of this size around a middle point.
    pub fn around(middle: Point, w: f32, h: f32) -> Self {
        Self::new(middle.x - w / 2.0, middle.y - h / 2.0, w, h)
    }

    pub fn right(&self) -> f32 {
        self.x + self.w
    }

    pub fn bottom(&self) -> f32 {
        self.y + self.h
    }

    pub fn center(&self) -> Point {
        Point::new(self.x + self.w / 2.0, self.y + self.h / 2.0)
    }

    pub fn origin(&self) -> Point {
        Point::new(self.x, self.y)
    }

    pub fn size(&self) -> Size {
        Size::new(self.w, self.h)
    }

    pub fn contains(&self, p: Point) -> bool {
        p.x >= self.x && p.y >= self.y && p.x < self.right() && p.y < self.bottom()
    }

    pub fn offset(&self, dx: f32, dy: f32) -> Self {
        Self::new(self.x + dx, self.y + dy, self.w, self.h)
    }

    /// Smaller by this much on every side (bigger when negative); never less than empty.
    pub fn inset(&self, by: f32) -> Self {
        self.pad(by, by, by, by)
    }

    /// Without these margins, in WPF's order: left, top, right, bottom.
    pub fn pad(&self, left: f32, top: f32, right: f32, bottom: f32) -> Self {
        Self::new(self.x + left, self.y + top, (self.w - left - right).max(0.0), (self.h - top - bottom).max(0.0))
    }

    pub fn intersects(&self, o: &Rect) -> bool {
        self.x < o.right() && o.x < self.right() && self.y < o.bottom() && o.y < self.bottom()
    }

    pub fn union(&self, o: &Rect) -> Self {
        let (x, y) = (self.x.min(o.x), self.y.min(o.y));
        Self::new(x, y, self.right().max(o.right()) - x, self.bottom().max(o.bottom()) - y)
    }

    /// Edges moved to whole device pixels.
    pub fn snap(&self, scale: f32) -> Self {
        let r = |v| snap(v, scale);
        Self::new(r(self.x), r(self.y), r(self.right()) - r(self.x), r(self.bottom()) - r(self.y))
    }
}

/// A length or coordinate moved to a whole device pixel, like WPF's UseLayoutRounding (halves go to the even pixel).
pub fn snap(v: f32, scale: f32) -> f32 {
    (v * scale).round_ties_even() / scale
}

/// 0xAARRGGBB, straight alpha, as colors are written in XAML.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug, Default)]
pub struct Color(pub u32);

impl Color {
    pub const WHITE: Color = Color(0xFFFF_FFFF);
    pub const BLACK: Color = Color(0xFF00_0000);
    pub const CLEAR: Color = Color(0);

    /// 0xRRGGBB, opaque.
    pub const fn hex(rgb: u32) -> Self {
        Color(0xFF00_0000 | rgb)
    }

    pub const fn rgb(r: u8, g: u8, b: u8) -> Self {
        Self::argb(255, r, g, b)
    }

    pub const fn argb(a: u8, r: u8, g: u8, b: u8) -> Self {
        Color((a as u32) << 24 | (r as u32) << 16 | (g as u32) << 8 | b as u32)
    }

    pub const fn a(self) -> u8 {
        (self.0 >> 24) as u8
    }
    pub const fn r(self) -> u8 {
        (self.0 >> 16) as u8
    }
    pub const fn g(self) -> u8 {
        (self.0 >> 8) as u8
    }
    pub const fn b(self) -> u8 {
        self.0 as u8
    }

    pub const fn with_alpha(self, a: u8) -> Self {
        Color(self.0 & 0x00FF_FFFF | (a as u32) << 24)
    }

    /// This color at `opacity` (0 to 1) of its own alpha.
    pub fn fade(self, opacity: f32) -> Self {
        self.with_alpha((self.a() as f32 * opacity.clamp(0.0, 1.0)).round() as u8)
    }
}

/// How round each corner is.
#[derive(Clone, Copy, PartialEq, Debug, Default)]
pub struct Corners {
    pub tl: f32,
    pub tr: f32,
    pub br: f32,
    pub bl: f32,
}

impl Corners {
    pub const fn new(tl: f32, tr: f32, br: f32, bl: f32) -> Self {
        Self { tl, tr, br, bl }
    }

    pub const fn top(r: f32) -> Self {
        Self::new(r, r, 0.0, 0.0)
    }

    pub(crate) fn uniform(&self) -> Option<f32> {
        (self.tl == self.tr && self.tr == self.br && self.br == self.bl).then_some(self.tl)
    }

    pub(crate) fn map(self, f: impl Fn(f32) -> f32) -> Self {
        Self::new(f(self.tl), f(self.tr), f(self.br), f(self.bl))
    }
}

impl From<f32> for Corners {
    fn from(r: f32) -> Self {
        Self::new(r, r, r, r)
    }
}
