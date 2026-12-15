//! Drawing: one software Direct2D target for the whole app, bound to a 32-bit bitmap for each
//! paint, and [`Canvas`], the only thing views draw with. Coordinates are DIPs.

mod geom;
mod image;
mod path;
mod shadow;
mod text;

pub use geom::*;
pub use image::{decode, decode_file, encode_png_file, probe, Image, PictureInfo, Pixels};
pub use path::Path;
pub use text::*;
pub use windows_numerics::Matrix3x2 as Matrix;

use std::cell::{Cell, OnceCell, RefCell};
use std::collections::HashMap;
use windows::Win32::Foundation::{HANDLE, HWND, RECT};
use windows::Win32::Graphics::Direct2D::Common::*;
use windows::Win32::Graphics::Direct2D::*;
use windows::Win32::Graphics::DirectWrite::{DWriteCreateFactory, IDWriteFactory2, DWRITE_FACTORY_TYPE_SHARED};
use windows::Win32::Graphics::Dxgi::Common::DXGI_FORMAT_B8G8R8A8_UNORM;
use windows::Win32::Graphics::Gdi::*;
use windows_core::Interface;
use windows_numerics::Vector2;

pub(crate) struct Factories {
    pub d2d: ID2D1Factory,
    pub dwrite: IDWriteFactory2,
    pub target: ID2D1DCRenderTarget,
    /// The same target as a Windows 8 device context, for good scaling of pictures.
    context: Option<ID2D1DeviceContext>,
    text: text::Cache,
    /// Device pixels per DIP of the window being handled (GDI-like text is laid out for it).
    pub scale: Cell<f32>,
    brushes: RefCell<HashMap<u32, ID2D1SolidColorBrush>>,
    shadows: RefCell<HashMap<shadow::Key, ID2D1Bitmap>>,
    drawing: Cell<bool>,
}

thread_local! {
    static FACTORIES: OnceCell<&'static Factories> = const { OnceCell::new() };
}

/// Kept until the process ends: letting Direct2D go while a thread ends hangs it.
pub(crate) fn factories() -> &'static Factories {
    FACTORIES.with(|f| *f.get_or_init(|| Box::leak(Box::new(Factories::new().expect("Direct2D and DirectWrite are part of Windows")))))
}

/// Measures display-formatted text for a window before its first paint, independent of the last window drawn.
pub fn with_scale<R>(scale: f32, measure: impl FnOnce() -> R) -> R {
    let f = factories();
    let before = f.scale.replace(scale);
    let _restore = AtEnd(|| f.scale.set(before));
    measure()
}

impl Factories {
    fn new() -> windows::core::Result<Self> {
        unsafe {
            let d2d: ID2D1Factory = D2D1CreateFactory(D2D1_FACTORY_TYPE_SINGLE_THREADED, None)?;
            let target = d2d.CreateDCRenderTarget(&D2D1_RENDER_TARGET_PROPERTIES {
                r#type: D2D1_RENDER_TARGET_TYPE_SOFTWARE,
                pixelFormat: PREMULTIPLIED,
                ..Default::default()
            })?;
            target.SetTextAntialiasMode(D2D1_TEXT_ANTIALIAS_MODE_GRAYSCALE);
            Ok(Self {
                context: target.cast().ok(),
                d2d,
                dwrite: DWriteCreateFactory(DWRITE_FACTORY_TYPE_SHARED)?,
                target,
                text: text::Cache::default(),
                scale: Cell::new(1.0),
                brushes: RefCell::default(),
                shadows: RefCell::default(),
                drawing: Cell::new(false),
            })
        }
    }

    pub(crate) fn brush(&self, color: Color) -> ID2D1SolidColorBrush {
        let mut brushes = self.brushes.borrow_mut();
        if brushes.len() > 256 {
            brushes.clear();
        }
        brushes
            .entry(color.0)
            .or_insert_with(|| unsafe { self.target.CreateSolidColorBrush(&color_f(color), None).expect("a brush") })
            .clone()
    }
}

const PREMULTIPLIED: D2D1_PIXEL_FORMAT = D2D1_PIXEL_FORMAT { format: DXGI_FORMAT_B8G8R8A8_UNORM, alphaMode: D2D1_ALPHA_MODE_PREMULTIPLIED };

fn bitmap_properties() -> D2D1_BITMAP_PROPERTIES {
    D2D1_BITMAP_PROPERTIES { pixelFormat: PREMULTIPLIED, dpiX: 96.0, dpiY: 96.0 }
}

fn color_f(c: Color) -> D2D1_COLOR_F {
    let f = |v: u8| v as f32 / 255.0;
    D2D1_COLOR_F { r: f(c.r()), g: f(c.g()), b: f(c.b()), a: f(c.a()) }
}

fn rect_f(r: Rect) -> D2D_RECT_F {
    D2D_RECT_F { left: r.x, top: r.y, right: r.right(), bottom: r.bottom() }
}

/// What a shape is filled or outlined with.
#[derive(Clone, Copy)]
pub enum Brush<'a> {
    Solid(Color),
    /// From one point to another, both as parts (0 to 1) of the shape's box, like XAML's StartPoint and EndPoint.
    Linear(Point, Point, &'a [(f32, Color)]),
    /// From the middle of the shape's box to its edges.
    Radial(&'a [(f32, Color)]),
}

impl From<Color> for Brush<'_> {
    fn from(c: Color) -> Self {
        Brush::Solid(c)
    }
}

/// The line of a stroke.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Pen {
    pub width: f32,
    /// Round line ends.
    pub caps: bool,
    /// Round corners.
    pub joins: bool,
}

impl Pen {
    pub const fn new(width: f32) -> Self {
        Self { width, caps: false, joins: false }
    }

    pub const fn round(width: f32) -> Self {
        Self { width, caps: true, joins: true }
    }
}

impl From<f32> for Pen {
    fn from(width: f32) -> Self {
        Pen::new(width)
    }
}

/// Draws on a window (or a picture being made). Everything is in DIPs of that window.
pub struct Canvas {
    f: &'static Factories,
    rt: ID2D1RenderTarget,
    scale: f32,
    size: Size,
}

impl Canvas {
    /// Device pixels per DIP.
    pub fn scale(&self) -> f32 {
        self.scale
    }

    pub fn size(&self) -> Size {
        self.size
    }

    /// A length or coordinate moved to a whole device pixel.
    pub fn snap(&self, v: f32) -> f32 {
        snap(v, self.scale)
    }

    /// A border width as WPF's layout rounding draws it: whole pixels, at least one.
    pub fn line_width(&self, v: f32) -> f32 {
        if v <= 0.0 { 0.0 } else { (v * self.scale).round_ties_even().max(1.0) / self.scale }
    }

    fn brush(&self, brush: Brush, area: Rect) -> ID2D1Brush {
        let stops = |stops: &[(f32, Color)]| unsafe {
            let stops: Vec<_> = stops.iter().map(|(at, c)| D2D1_GRADIENT_STOP { position: *at, color: color_f(*c) }).collect();
            self.rt.CreateGradientStopCollection(&stops, D2D1_GAMMA_2_2, D2D1_EXTEND_MODE_CLAMP).expect("gradient stops")
        };
        unsafe {
            match brush {
                Brush::Solid(c) => self.f.brush(c).cast().expect("a brush"),
                Brush::Linear(from, to, s) => {
                    let part = |p: Point| Vector2::new(area.x + p.x * area.w, area.y + p.y * area.h);
                    let p = D2D1_LINEAR_GRADIENT_BRUSH_PROPERTIES { startPoint: part(from), endPoint: part(to) };
                    self.rt.CreateLinearGradientBrush(&p, None, &stops(s)).expect("a gradient").cast().expect("a brush")
                }
                Brush::Radial(s) => {
                    let p = D2D1_RADIAL_GRADIENT_BRUSH_PROPERTIES {
                        center: path::v(area.center()),
                        gradientOriginOffset: Vector2::zero(),
                        radiusX: area.w / 2.0,
                        radiusY: area.h / 2.0,
                    };
                    self.rt.CreateRadialGradientBrush(&p, None, &stops(s)).expect("a gradient").cast().expect("a brush")
                }
            }
        }
    }

    fn stroke_style(&self, pen: Pen) -> Option<ID2D1StrokeStyle> {
        if !pen.caps && !pen.joins {
            return None;
        }
        let cap = if pen.caps { D2D1_CAP_STYLE_ROUND } else { D2D1_CAP_STYLE_FLAT };
        let p = D2D1_STROKE_STYLE_PROPERTIES {
            startCap: cap,
            endCap: cap,
            dashCap: cap,
            lineJoin: if pen.joins { D2D1_LINE_JOIN_ROUND } else { D2D1_LINE_JOIN_MITER },
            miterLimit: 10.0,
            ..Default::default()
        };
        unsafe { self.f.d2d.CreateStrokeStyle(&p, None).ok() }
    }

    // ---------- Shapes ----------

    pub fn fill_rect<'a>(&self, r: Rect, brush: impl Into<Brush<'a>>) {
        unsafe { self.rt.FillRectangle(&rect_f(r), &self.brush(brush.into(), r)) }
    }

    /// Filled with rounded corners.
    pub fn fill_round<'a>(&self, r: Rect, corners: impl Into<Corners>, brush: impl Into<Brush<'a>>) {
        if r.w <= 0.0 || r.h <= 0.0 {
            return;
        }
        let (corners, brush) = (corners.into(), self.brush(brush.into(), r));
        unsafe {
            match corners.uniform() {
                Some(radius) if radius <= 0.0 => self.rt.FillRectangle(&rect_f(r), &brush),
                Some(radius) => self.rt.FillRoundedRectangle(&rounded(r, radius), &brush),
                None => self.rt.FillGeometry(&Path::rounded(r, corners).0, &brush, None),
            }
        }
    }

    /// Outlined; the middle of the line runs along `r`.
    pub fn stroke_round<'a>(&self, r: Rect, corners: impl Into<Corners>, brush: impl Into<Brush<'a>>, width: f32) {
        let (corners, brush) = (corners.into(), self.brush(brush.into(), r));
        unsafe {
            match corners.uniform() {
                Some(radius) if radius <= 0.0 => self.rt.DrawRectangle(&rect_f(r), &brush, width, None),
                Some(radius) => self.rt.DrawRoundedRectangle(&rounded(r, radius), &brush, width, None),
                None => self.rt.DrawGeometry(&Path::rounded(r, corners).0, &brush, width, None),
            }
        }
    }

    /// A WPF `Border`: the line lies inside `r`, the background inside the line, corners as WPF rounds them.
    pub fn border<'a>(&self, r: Rect, corners: impl Into<Corners>, width: f32, line: impl Into<Brush<'a>>, back: impl Into<Brush<'a>>) {
        let (corners, width, r) = (corners.into(), self.line_width(width), r.snap(self.scale));
        let half = |c: f32| if c > 0.0 { (c - width / 2.0).max(0.0) } else { 0.0 };
        self.fill_round(r.inset(width), corners.map(half), back);
        if width > 0.0 {
            self.stroke_round(r.inset(width / 2.0), corners, line, width);
        }
    }

    pub fn fill_ellipse<'a>(&self, middle: Point, rx: f32, ry: f32, brush: impl Into<Brush<'a>>) {
        let brush = self.brush(brush.into(), Rect::around(middle, rx * 2.0, ry * 2.0));
        unsafe { self.rt.FillEllipse(&D2D1_ELLIPSE { point: path::v(middle), radiusX: rx, radiusY: ry }, &brush) }
    }

    pub fn stroke_ellipse<'a>(&self, middle: Point, rx: f32, ry: f32, brush: impl Into<Brush<'a>>, width: f32) {
        let brush = self.brush(brush.into(), Rect::around(middle, rx * 2.0, ry * 2.0));
        unsafe { self.rt.DrawEllipse(&D2D1_ELLIPSE { point: path::v(middle), radiusX: rx, radiusY: ry }, &brush, width, None) }
    }

    pub fn line(&self, from: Point, to: Point, color: Color, pen: impl Into<Pen>) {
        let pen = pen.into();
        unsafe { self.rt.DrawLine(path::v(from), path::v(to), &self.f.brush(color), pen.width, self.stroke_style(pen).as_ref()) }
    }

    pub fn fill_path<'a>(&self, path: &Path, brush: impl Into<Brush<'a>>) {
        unsafe { self.rt.FillGeometry(&path.0, &self.brush(brush.into(), path.bounds()), None) }
    }

    pub fn stroke_path<'a>(&self, path: &Path, brush: impl Into<Brush<'a>>, pen: impl Into<Pen>) {
        let pen = pen.into();
        unsafe { self.rt.DrawGeometry(&path.0, &self.brush(brush.into(), path.bounds()), pen.width, self.stroke_style(pen).as_ref()) }
    }

    /// WPF's DropShadowEffect under a rounded box. `r` is where the shadow falls (the box moved by the
    /// ShadowDepth), `blur` the BlurRadius, `color` carries the effect's opacity.
    pub fn shadow(&self, r: Rect, radius: f32, blur: f32, color: Color) {
        shadow::draw(self, r, radius, blur, color);
    }

    // ---------- Pictures and text ----------

    pub fn image(&self, image: &Image, to: Rect) {
        self.image_with(image, to, 1.0);
    }

    pub fn image_with(&self, image: &Image, to: Rect, opacity: f32) {
        let same = |shown: f32, own: u32| (shown * self.scale - own as f32).abs() < 1.0;
        unsafe {
            match &self.f.context {
                // As many pixels as it has (or turned, or moving): smooth enough, and much quicker.
                Some(context) if !(same(to.w, image.w) && same(to.h, image.h)) => {
                    context.DrawBitmap(&image.bitmap, Some(&rect_f(to)), opacity, D2D1_INTERPOLATION_MODE_HIGH_QUALITY_CUBIC, None, None)
                }
                _ => self.rt.DrawBitmap(&image.bitmap, Some(&rect_f(to)), opacity, D2D1_BITMAP_INTERPOLATION_MODE_LINEAR, None),
            }
        }
    }

    /// Text with its top left corner at `at`.
    pub fn text(&self, text: &Text, at: Point, color: Color) {
        unsafe { self.rt.DrawTextLayout(path::v(at), &text.layout, &self.f.brush(color), D2D1_DRAW_TEXT_OPTIONS_NONE) }
    }

    /// One line in a box, vertically in its middle, ending in "…" when it doesn't fit.
    pub fn label(&self, text: &str, style: &TextStyle, r: Rect, align: Align, color: Color) {
        let t = Text::new(text, style, Fit::Trim(r.w)).align(r.w, align);
        self.text(&t, Point::new(r.x, r.y + (r.h - t.size.h) / 2.0), color);
    }

    /// Text with its middle at a point.
    pub fn centered(&self, text: &str, style: &TextStyle, middle: Point, color: Color) {
        let t = Text::single(text, style);
        self.text(&t, Point::new(middle.x - t.size.w / 2.0, middle.y - t.size.h / 2.0), color);
    }

    // ---------- Groups ----------

    /// Draws with everything outside `r` cut off.
    pub fn clip(&self, r: Rect, draw: impl FnOnce(&Canvas)) {
        unsafe {
            self.rt.PushAxisAlignedClip(&rect_f(r), D2D1_ANTIALIAS_MODE_PER_PRIMITIVE);
            let _pop = AtEnd(|| self.rt.PopAxisAlignedClip());
            draw(self);
        }
    }

    pub fn clip_round(&self, r: Rect, corners: impl Into<Corners>, draw: impl FnOnce(&Canvas)) {
        let shape = Path::rounded(r, corners.into());
        self.layer(1.0, Some(&shape), None, draw);
    }

    /// Draws as one picture, then puts it down see-through (WPF's Opacity on a group).
    pub fn opacity(&self, opacity: f32, draw: impl FnOnce(&Canvas)) {
        if opacity >= 1.0 {
            draw(self)
        } else if opacity > 0.0 {
            self.layer(opacity, None, None, draw)
        }
    }

    /// WPF's OpacityMask: keeps what is drawn only where `mask`, stretched over `r`, is opaque.
    pub fn mask(&self, mask: &Image, r: Rect, draw: impl FnOnce(&Canvas)) {
        let fit = Matrix { M11: r.w / mask.w as f32, M12: 0.0, M21: 0.0, M22: r.h / mask.h as f32, M31: r.x, M32: r.y };
        let brush = unsafe {
            self.rt
                .CreateBitmapBrush(&mask.bitmap, None, Some(&D2D1_BRUSH_PROPERTIES { opacity: 1.0, transform: fit }))
                .and_then(|b| b.cast::<ID2D1Brush>())
        };
        self.clip(r, |c| c.layer(1.0, None, brush.ok(), draw));
    }

    fn layer(&self, opacity: f32, shape: Option<&Path>, mask: Option<ID2D1Brush>, draw: impl FnOnce(&Canvas)) {
        let mut p = D2D1_LAYER_PARAMETERS {
            contentBounds: D2D_RECT_F { left: f32::MIN, top: f32::MIN, right: f32::MAX, bottom: f32::MAX },
            geometricMask: std::mem::ManuallyDrop::new(shape.map(|s| s.0.clone())),
            maskAntialiasMode: D2D1_ANTIALIAS_MODE_PER_PRIMITIVE,
            maskTransform: Matrix::identity(),
            opacity,
            opacityBrush: std::mem::ManuallyDrop::new(mask),
            layerOptions: D2D1_LAYER_OPTIONS_NONE,
        };
        unsafe {
            self.rt.PushLayer(&p, None);
            {
                let _pop = AtEnd(|| self.rt.PopLayer());
                draw(self);
            }
            std::mem::ManuallyDrop::drop(&mut p.geometricMask);
            std::mem::ManuallyDrop::drop(&mut p.opacityBrush);
        }
    }

    /// Draws moved, turned or scaled, on top of what already applies.
    pub fn transform(&self, m: Matrix, draw: impl FnOnce(&Canvas)) {
        let mut before = Matrix::identity();
        unsafe {
            self.rt.GetTransform(&mut before);
            self.rt.SetTransform(&(m * before));
            draw(self);
            self.rt.SetTransform(&before);
        }
    }

    pub fn translate(&self, dx: f32, dy: f32, draw: impl FnOnce(&Canvas)) {
        self.transform(Matrix::translation(dx, dy), draw)
    }

    /// Scaled around a point.
    pub fn scaled(&self, x: f32, y: f32, around: Point, draw: impl FnOnce(&Canvas)) {
        self.transform(Matrix::scale_around(x, y, path::v(around)), draw)
    }

    /// Turned clockwise by degrees around a point.
    pub fn rotated(&self, degrees: f32, around: Point, draw: impl FnOnce(&Canvas)) {
        self.transform(rotation(degrees, around), draw)
    }
}

/// Runs when it goes out of scope, also when the drawing in between panicked: Direct2D wants its calls in pairs.
struct AtEnd<F: FnMut()>(F);

impl<F: FnMut()> Drop for AtEnd<F> {
    fn drop(&mut self) {
        (self.0)()
    }
}

/// Clockwise, in degrees.
pub fn rotation(degrees: f32, around: Point) -> Matrix {
    let (sin, cos) = degrees.to_radians().sin_cos();
    let (x, y) = (around.x, around.y);
    Matrix { M11: cos, M12: sin, M21: -sin, M22: cos, M31: x - x * cos + y * sin, M32: y - x * sin - y * cos }
}

fn rounded(r: Rect, radius: f32) -> D2D1_ROUNDED_RECT {
    D2D1_ROUNDED_RECT { rect: rect_f(r), radiusX: radius.min(r.w / 2.0), radiusY: radius.min(r.h / 2.0) }
}

/// A 32-bit bitmap Direct2D draws in and Windows copies from.
pub(crate) struct Surface {
    pub dc: HDC,
    bitmap: HBITMAP,
    before: HGDIOBJ,
    bits: *mut u8,
    pub w: i32,
    pub h: i32,
}

impl Surface {
    pub fn new(w: i32, h: i32) -> Option<Surface> {
        let (w, h) = (w.max(1), h.max(1));
        let info = BITMAPINFO {
            bmiHeader: BITMAPINFOHEADER {
                biSize: size_of::<BITMAPINFOHEADER>() as u32,
                biWidth: w,
                biHeight: -h,
                biPlanes: 1,
                biBitCount: 32,
                ..Default::default()
            },
            ..Default::default()
        };
        unsafe {
            let dc = CreateCompatibleDC(None);
            let mut bits = std::ptr::null_mut();
            let Ok(bitmap) = CreateDIBSection(Some(dc), &info, DIB_RGB_COLORS, &mut bits, Some(HANDLE::default()), 0) else {
                let _ = DeleteDC(dc);
                return None;
            };
            let before = SelectObject(dc, bitmap.into());
            Some(Surface { dc, bitmap, before, bits: bits.cast(), w, h })
        }
    }

    /// Draws on this bitmap; with `only`, just that part is cleared and drawn again (in DIPs).
    pub fn draw(&self, scale: f32, only: Option<Rect>, paint: impl FnOnce(&Canvas)) {
        let f = factories();
        debug_assert!(!f.drawing.get(), "a paint inside a paint");
        f.drawing.set(true);
        let _done = AtEnd(|| f.drawing.set(false));
        f.scale.set(scale);
        unsafe {
            let area = RECT { left: 0, top: 0, right: self.w, bottom: self.h };
            if f.target.BindDC(self.dc, &area).is_ok() {
                f.target.SetDpi(96.0 * scale, 96.0 * scale);
                f.target.BeginDraw();
                // A software target is never lost; a failed frame is simply drawn again next time.
                let _end = AtEnd(|| drop(f.target.EndDraw(None, None)));
                f.target.SetTransform(&Matrix::identity());
                let canvas = Canvas {
                    rt: f.target.cast().expect("a render target"),
                    scale,
                    size: Size::new(self.w as f32 / scale, self.h as f32 / scale),
                    f,
                };
                let body = |c: &Canvas| {
                    c.rt.Clear(None);
                    paint(c);
                };
                match only {
                    Some(r) => canvas.clip(r, body),
                    None => body(&canvas),
                }
            }
        }
    }

    pub fn pixels(&self) -> Pixels {
        let len = self.w as usize * self.h as usize * 4;
        unsafe {
            let _ = GdiFlush();
            Pixels { w: self.w as u32, h: self.h as u32, data: std::slice::from_raw_parts(self.bits, len).to_vec() }
        }
    }

    /// Copies to a window (an opaque one, in WM_PAINT).
    pub fn blit(&self, to: HDC) {
        unsafe {
            let _ = BitBlt(to, 0, 0, self.w, self.h, Some(self.dc), 0, 0, SRCCOPY);
        }
    }
}

impl Drop for Surface {
    fn drop(&mut self) {
        unsafe {
            SelectObject(self.dc, self.before);
            let _ = DeleteObject(self.bitmap.into());
            let _ = DeleteDC(self.dc);
        }
    }
}

/// Draws a picture in memory, `size` DIPs at `scale`. Not while a window is being painted.
pub fn draw_pixels(size: Size, scale: f32, paint: impl FnOnce(&Canvas)) -> Pixels {
    let (w, h) = ((size.w * scale).ceil() as i32, (size.h * scale).ceil() as i32);
    let Some(surface) = Surface::new(w, h) else { return Pixels::new(1, 1) };
    surface.draw(scale, None, paint);
    surface.pixels()
}

/// The scale of the window, from its monitor.
pub(crate) fn window_scale(hwnd: HWND) -> f32 {
    let dpi = unsafe { windows::Win32::UI::HiDpi::GetDpiForWindow(hwnd) };
    if dpi == 0 { 1.0 } else { dpi as f32 / 96.0 }
}
