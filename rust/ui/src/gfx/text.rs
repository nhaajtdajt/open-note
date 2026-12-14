//! Text formats and layouts: WPF's font lists (each character from the first family that has it), trimming, measuring.

use super::{factories, Color, Point, Rect, Size};
use std::collections::HashMap;
use std::cell::RefCell;
use windows::core::{w, BOOL, PCWSTR};
use windows::Win32::Graphics::DirectWrite::*;
use windows_core::Interface;

/// The icon fonts of App.xaml.
pub const ICONS: &str = "Segoe Fluent Icons, Segoe MDL2 Assets";
pub const UI_TEXT: &str = "Segoe UI Variable Text, Segoe UI";
/// What menus and tooltips use (the system's message font).
pub const SYSTEM: &str = "Segoe UI";

pub const REGULAR: u16 = 400;
pub const SEMIBOLD: u16 = 600;
pub const BOLD: u16 = 700;

/// How text looks: a XAML font list and the rest of the TextBlock properties.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct TextStyle {
    pub fonts: &'static str,
    pub size: f32,
    pub weight: u16,
    pub italic: bool,
    /// WPF's LineHeight: every line is this tall (0: what the font wants).
    pub line_height: f32,
    /// TextOptions.TextFormattingMode="Display": letters on whole pixels, as GDI spaces them.
    pub display: bool,
}

impl TextStyle {
    pub const fn new(fonts: &'static str, size: f32) -> Self {
        Self { fonts, size, weight: REGULAR, italic: false, line_height: 0.0, display: false }
    }

    pub const fn weight(mut self, weight: u16) -> Self {
        self.weight = weight;
        self
    }

    pub const fn italic(mut self) -> Self {
        self.italic = true;
        self
    }

    pub const fn line_height(mut self, height: f32) -> Self {
        self.line_height = height;
        self
    }

    pub const fn display(mut self) -> Self {
        self.display = true;
        self
    }

    /// Height of one line.
    pub fn height(&self) -> f32 {
        if self.line_height > 0.0 { self.line_height } else { font(self.fonts).natural(self.size) }
    }
}

/// The first family of a font list that is on this PC, with the measurements WPF lays lines out by.
#[derive(Clone)]
pub struct Font {
    name: Vec<u16>,
    fallback: Option<IDWriteFontFallback>,
    /// Per em: top of the line to the baseline, and the whole line.
    pub ascent: f32,
    pub spacing: f32,
    /// Per em: the middle of a line through the text, above the baseline, and how thick it is.
    pub strike: (f32, f32),
}

impl Font {
    pub fn natural(&self, size: f32) -> f32 {
        self.spacing * size
    }
}

type FormatKey = (&'static str, u32, u16, bool);

#[derive(Default)]
pub(super) struct Cache {
    fonts: RefCell<HashMap<&'static str, Font>>,
    formats: RefCell<HashMap<FormatKey, IDWriteTextFormat>>,
}

pub fn font(list: &'static str) -> Font {
    let f = factories();
    if let Some(font) = f.text.fonts.borrow().get(list) {
        return font.clone();
    }
    let made = make_font(&f.dwrite, list).unwrap_or(Font { name: wide("Segoe UI"), fallback: None, ascent: 1.079, spacing: 1.33, strike: (0.25, 0.05) });
    f.text.fonts.borrow_mut().insert(list, made.clone());
    made
}

fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain([0]).collect()
}

fn make_font(dwrite: &IDWriteFactory2, list: &str) -> Option<Font> {
    unsafe {
        let mut fonts = None;
        dwrite.GetSystemFontCollection(&mut fonts, false).ok()?;
        let fonts = fonts?;
        let mut families = list.split(',').map(|n| wide(n.trim())).filter_map(|name| {
            let (mut index, mut there) = (0, BOOL(0));
            fonts.FindFamilyName(PCWSTR(name.as_ptr()), &mut index, &mut there).ok()?;
            there.as_bool().then_some((name, index))
        });
        let (name, index) = families.next()?;
        let face = fonts.GetFontFamily(index).ok()?.GetFirstMatchingFont(DWRITE_FONT_WEIGHT_NORMAL, DWRITE_FONT_STRETCH_NORMAL, DWRITE_FONT_STYLE_NORMAL).ok()?;
        let mut m = DWRITE_FONT_METRICS::default();
        face.GetMetrics(&mut m);
        let em = m.designUnitsPerEm as f32;

        // The rest of the list, then whatever Windows would take: ☐ ☑ come from Segoe UI Symbol as outlines.
        let others: Vec<_> = families.collect();
        let builder = dwrite.CreateFontFallbackBuilder().ok()?;
        let all = [DWRITE_UNICODE_RANGE { first: 0, last: 0x10FFFF }];
        for (other, _) in &others {
            builder.AddMapping(&all, &[other.as_ptr()], None, PCWSTR::null(), PCWSTR::null(), 1.0).ok()?;
        }
        builder.AddMappings(&dwrite.GetSystemFontFallback().ok()?).ok()?;
        Some(Font {
            name,
            fallback: builder.CreateFontFallback().ok(),
            ascent: m.ascent as f32 / em,
            strike: (m.strikethroughPosition as f32 / em, m.strikethroughThickness as f32 / em),
            spacing: (m.ascent as f32 + m.descent as f32 + m.lineGap as f32) / em,
        })
    }
}

fn format(style: &TextStyle) -> IDWriteTextFormat {
    let f = factories();
    let key = (style.fonts, style.size.to_bits(), style.weight, style.italic);
    if let Some(format) = f.text.formats.borrow().get(&key) {
        return format.clone();
    }
    let font = font(style.fonts);
    let slant = if style.italic { DWRITE_FONT_STYLE_ITALIC } else { DWRITE_FONT_STYLE_NORMAL };
    let format = unsafe {
        let format = f
            .dwrite
            .CreateTextFormat(PCWSTR(font.name.as_ptr()), None, DWRITE_FONT_WEIGHT(style.weight as i32), slant, DWRITE_FONT_STRETCH_NORMAL, style.size.max(0.1), w!("en-us"))
            .expect("a text format");
        let _ = format.SetIncrementalTabStop(style.size * 4.0); // WPF's default tab
        if let (Ok(format), Some(fallback)) = (format.cast::<IDWriteTextFormat1>(), &font.fallback) {
            let _ = format.SetFontFallback(fallback);
        }
        format
    };
    let mut formats = f.text.formats.borrow_mut();
    if formats.len() > 64 {
        formats.clear(); // sizes tried with the slider; what is still used comes back
    }
    formats.insert(key, format.clone());
    format
}

/// Where a line goes when it doesn't fit.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Fit {
    /// One line, as wide as it is.
    Single,
    /// One line that ends in "…" at this width.
    Trim(f32),
    /// Wrapped at this width (words first, then anywhere).
    Wrap(f32),
}

/// Text laid out, ready to measure and draw.
#[derive(Clone)]
pub struct Text {
    pub layout: IDWriteTextLayout,
    /// What it takes: the width of its longest line (spaces at the end included) and its height.
    pub size: Size,
}

impl Text {
    pub fn new(text: &str, style: &TextStyle, fit: Fit) -> Text {
        Self::from_wide(&text.encode_utf16().collect::<Vec<_>>(), style, fit)
    }

    pub fn single(text: &str, style: &TextStyle) -> Text {
        Self::new(text, style, Fit::Single)
    }

    pub(crate) fn from_wide(text: &[u16], style: &TextStyle, fit: Fit) -> Text {
        let f = factories();
        let format = format(style);
        let width = match fit {
            Fit::Single => f32::MAX / 4.0,
            Fit::Trim(w) | Fit::Wrap(w) => w.max(0.0),
        };
        unsafe {
            let layout = if style.display {
                f.dwrite.CreateGdiCompatibleTextLayout(text, &format, width, f32::MAX / 4.0, f.scale.get(), None, false)
            } else {
                f.dwrite.CreateTextLayout(text, &format, width, f32::MAX / 4.0)
            }
            .expect("a text layout");
            if !matches!(fit, Fit::Wrap(_)) {
                let _ = layout.SetWordWrapping(DWRITE_WORD_WRAPPING_NO_WRAP);
            }
            if let Fit::Trim(_) = fit {
                let trimming = DWRITE_TRIMMING { granularity: DWRITE_TRIMMING_GRANULARITY_CHARACTER, ..Default::default() };
                if let Ok(sign) = f.dwrite.CreateEllipsisTrimmingSign(&format) {
                    let _ = layout.SetTrimming(&trimming, &sign);
                }
            }
            if style.line_height > 0.0 {
                // WPF keeps the baseline's share of the line when it makes the line taller.
                let font = font(style.fonts);
                let _ = layout.SetLineSpacing(DWRITE_LINE_SPACING_METHOD_UNIFORM, style.line_height, style.line_height * font.ascent / font.spacing);
            }
            let mut text = Text { layout, size: Size::default() };
            text.measure();
            if let Fit::Trim(w) = fit {
                text.size.w = text.size.w.min(w);
            }
            text
        }
    }

    pub(crate) fn measure(&mut self) {
        let mut m = DWRITE_TEXT_METRICS::default();
        unsafe {
            let _ = self.layout.GetMetrics(&mut m);
        }
        self.size = Size::new(m.widthIncludingTrailingWhitespace, m.height);
    }

    /// Lines in the middle or at the right of `width`.
    pub fn align(self, width: f32, align: Align) -> Text {
        unsafe {
            let _ = self.layout.SetMaxWidth(width);
            let _ = self.layout.SetTextAlignment(match align {
                Align::Start => DWRITE_TEXT_ALIGNMENT_LEADING,
                Align::Center => DWRITE_TEXT_ALIGNMENT_CENTER,
                Align::End => DWRITE_TEXT_ALIGNMENT_TRAILING,
            });
        }
        self
    }

    /// Other formatting for a part of the text (UTF-16 offsets).
    pub fn weight(self, range: std::ops::Range<usize>, weight: u16) -> Text {
        unsafe {
            let _ = self.layout.SetFontWeight(DWRITE_FONT_WEIGHT(weight as i32), text_range(range));
        }
        self
    }

    pub fn color(self, range: std::ops::Range<usize>, color: Color) -> Text {
        unsafe {
            let _ = self.layout.SetDrawingEffect(&factories().brush(color), text_range(range));
        }
        self
    }

    pub fn underline(self, range: std::ops::Range<usize>) -> Text {
        unsafe {
            let _ = self.layout.SetUnderline(true, text_range(range));
        }
        self
    }

    pub fn font(mut self, range: std::ops::Range<usize>, fonts: &'static str) -> Text {
        unsafe {
            let _ = self.layout.SetFontFamilyName(PCWSTR(font(fonts).name.as_ptr()), text_range(range));
        }
        self.measure();
        self
    }

    /// Which character (UTF-16) is at this point of the text, if any (links in a text).
    pub fn hit(&self, at: Point) -> Option<usize> {
        let (mut trailing, mut inside, mut m) = (BOOL(0), BOOL(0), DWRITE_HIT_TEST_METRICS::default());
        unsafe { self.layout.HitTestPoint(at.x, at.y, &mut trailing, &mut inside, &mut m).ok()? };
        inside.as_bool().then_some(m.textPosition as usize)
    }

    /// The boxes a part of the text covers, one per line.
    pub fn boxes(&self, range: std::ops::Range<usize>) -> Vec<Rect> {
        unsafe {
            let (mut n, r) = (0, text_range(range));
            let _ = self.layout.HitTestTextRange(r.startPosition, r.length, 0.0, 0.0, None, &mut n);
            let mut found = vec![DWRITE_HIT_TEST_METRICS::default(); n as usize];
            let _ = self.layout.HitTestTextRange(r.startPosition, r.length, 0.0, 0.0, Some(&mut found), &mut n);
            found.iter().map(|m| Rect::new(m.left, m.top, m.width, m.height)).collect()
        }
    }
}

pub(crate) fn text_range(r: std::ops::Range<usize>) -> DWRITE_TEXT_RANGE {
    DWRITE_TEXT_RANGE { startPosition: r.start as u32, length: (r.end - r.start) as u32 }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Align {
    Start,
    Center,
    End,
}
