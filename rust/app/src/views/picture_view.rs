//! Views/PictureView.cs, and storing pictures (NoteWindow.Pictures.cs).

use super::attachment_view::{File, Host, Live, Preview, BORDER, SELECTED};
use opennote_core::{ui::t, FileError, ImageStore, PictureError};
use opennote_ui::editor::Attachment;
use opennote_ui::gfx::{self, Canvas, Color, Image, PictureInfo, Point, Rect, Size, Text, TextStyle};
use opennote_ui::Application;
use std::cell::Cell;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU32, Ordering::Relaxed};
use std::sync::Arc;
use std::time::Duration;

const MISSING: &str = "[picture not found]";
const BAD: &str = "[picture can't be shown]";
const FIRST_DECODE: u32 = 480;
const SYNC_PIXELS: u64 = 16_000_000;
const STEP: u32 = 128;
const RADIUS: f32 = 6.0;

struct Picture {
    info: Option<PictureInfo>,
    image: Option<Image>,
    decoded: u32,
    problem: &'static str,
    request: Arc<AtomicU32>,
    decoding: bool,
}

pub(super) struct PictureView<A> {
    file: File,
    host: Host<A>,
    picture: Live<Picture>,
    text: Cell<TextStyle>,
}

impl<A: Application> PictureView<A> {
    pub fn new(file: File, host: Host<A>) -> Self {
        let info = gfx::probe(&file.full).ok().filter(|p| p.w > 0 && p.h > 0);
        let problem = if std::fs::metadata(&file.full).is_err_and(|e| e.kind() == std::io::ErrorKind::NotFound) { MISSING } else { BAD };
        let picture = Live::new(Picture { info, image: None, decoded: 0, problem, request: Arc::default(), decoding: false });
        let text = Cell::new(TextStyle::new("Consolas, Cascadia Mono, Segoe UI Symbol", 14.0));
        Self { file, host, picture, text }
    }

    fn sharpen(&self, shown: u32) {
        let mut p = self.picture.state.borrow_mut();
        let Some(info) = p.info else { return };
        let mut target = decode_width(info.w, shown);
        if p.image.is_none() {
            target = target.min(FIRST_DECODE);
        }
        p.request.store(target, Relaxed);
        if target <= p.decoded || p.decoding {
            return;
        }
        p.decoding = true;
        let (host, path, request, decoded) = (self.host, self.file.full.clone(), p.request.clone(), p.decoded);
        if !self.picture.queue_preview(Preview::Picture, move |id| {
            let mut width = target;
            loop {
                std::thread::sleep(Duration::from_millis(120));
                let next = request.load(Relaxed);
                if next == width || next <= decoded {
                    width = next;
                    break;
                }
                width = next;
            }
            let result = (width > decoded).then(|| gfx::decode_file(&path, width).ok()).flatten();
            host.deliver(id, (width, result), |p: &mut Picture, (width, pixels)| {
                p.decoding = false;
                if let Some(image) = pixels.and_then(|bits| Image::new(&bits).ok()) {
                    let changed = p.image.as_ref().is_none_or(|old| u64::from(old.w) * u64::from(image.h) != u64::from(image.w) * u64::from(old.h));
                    p.image = Some(image);
                    p.decoded = width;
                    return changed;
                } else if width > p.decoded {
                    // Leave the last good bitmap up if the file is no longer readable.
                    p.decoded = width;
                    if p.image.is_none() {
                        p.info = None;
                        return true;
                    }
                }
                false
            });
        }) {
            p.decoding = false;
            p.decoded = target;
            if p.image.is_none() {
                p.info = None;
                self.host.win.invalidate();
            }
        }
    }

    fn measure(&self, width: f32, scale: f32, selected: bool) -> Size {
        let mut p = self.picture.state.borrow_mut();
        if let Some(info) = p.info {
            if p.image.is_none() {
                let shown = ((width - 2.0) * scale).ceil() as u32;
                let first = decode_width(info.w, shown).min(FIRST_DECODE);
                // A PNG decoder may read every source pixel even for a small preview.
                if u64::from(info.w) * u64::from(info.h) > SYNC_PIXELS {
                    return measured_picture(width, scale, info.w, (info.w, info.h), selected);
                }
                p.image = gfx::decode_file(&self.file.full, first).ok().and_then(|pixels| Image::new(&pixels).ok());
                p.decoded = first;
                if p.image.is_none() {
                    p.info = None;
                }
            }
            if let Some(image) = &p.image {
                return measured_picture(width, scale, info.w, (image.w, image.h), selected);
            }
        }
        let text = Text::single(t(p.problem), &self.text.get());
        let frame = 2.0 * edge_width(scale, selected);
        Size::new(gfx::snap((text.size.w + 12.0 + frame).min(width), scale), gfx::snap(text.size.h + 6.0 + frame, scale))
    }
}

impl<A> Drop for PictureView<A> {
    fn drop(&mut self) {
        self.picture.state.borrow().request.store(0, Relaxed);
    }
}

fn decode_width(natural: u32, shown: u32) -> u32 {
    natural.min(shown.max(1).div_ceil(STEP).saturating_mul(STEP))
}

fn edge_width(scale: f32, selected: bool) -> f32 {
    let dips = if selected { 2.0 } else { 1.0 };
    (dips * scale).round_ties_even().max(1.0) / scale
}

fn measured_picture(width: f32, scale: f32, natural: u32, decoded: (u32, u32), selected: bool) -> Size {
    let frame = 2.0 * edge_width(scale, selected);
    let width = gfx::snap(width.min(natural as f32 / scale + 2.0), scale);
    let height = |frame: f32| frame + (width - frame).max(0.0) * decoded.1 as f32 / decoded.0 as f32;
    // Growing the WPF border can shrink the image inside, but doesn't shorten the row.
    Size::new(width, gfx::snap(height(frame).max(height(2.0 * edge_width(scale, false))), scale))
}

fn fit_picture(inner: Rect, (w, h): (u32, u32), scale: f32) -> Rect {
    let (width, height) = ((inner.w * scale).round(), (inner.h * scale).round());
    let factor = (width / w as f32).min(height / h as f32);
    let (w, h) = ((w as f32 * factor).round_ties_even(), (h as f32 * factor).round_ties_even());
    let x = (inner.x * scale).round() + ((width - w) / 2.0).round_ties_even();
    let y = (inner.y * scale).round() + ((height - h) / 2.0).round_ties_even();
    Rect::new(x / scale, y / scale, w / scale, h / scale)
}

impl<A: Application> Attachment for PictureView<A> {
    fn markup(&self) -> String { self.file.markup() }
    fn file(&self) -> Option<PathBuf> { Some(self.file.full.clone()) }
    fn is_picture(&self) -> bool { true }
    fn tip(&self) -> Option<String> { Some(t("Click to select, double-click to open").into()) }

    fn size_with_text(&self, width: f32, scale: f32, text: TextStyle) -> Size {
        self.size_selected(width, scale, text, false)
    }

    fn size_selected(&self, width: f32, scale: f32, text: TextStyle, selected: bool) -> Size {
        self.text.set(TextStyle { line_height: 0.0, ..text });
        self.measure(width, scale, selected)
    }

    fn size(&self, width: f32, scale: f32) -> Size { self.measure(width, scale, false) }

    fn paint(&self, c: &Canvas, r: Rect, selected: bool, ink: Color) {
        let edge = edge_width(c.scale(), selected);
        let inner = r.inset(edge);
        c.border(r, RADIUS, edge, if selected { SELECTED } else { BORDER }, Color::CLEAR);
        let p = self.picture.state.borrow();
        if let Some(image) = &p.image {
            let area = fit_picture(inner, (image.w, image.h), c.scale());
            if area.w > 0.0 && area.h > 0.0 {
                c.clip_round(area, RADIUS - 1.0, |c| c.image(image, area));
            }
            drop(p);
            self.sharpen((area.w * c.scale()).ceil() as u32);
        } else if p.info.is_some() {
            drop(p);
            self.sharpen((inner.w * c.scale()).ceil() as u32);
        } else {
            let text = Text::single(t(p.problem), &self.text.get());
            c.clip(inner, |c| c.text(&text, Point::new(inner.x + 6.0, inner.y + 3.0), ink.fade(0.5)));
        }
    }
}

/// PNG and JPEG keep their original bytes. Other formats are stored as a PNG of the first frame.
pub fn save_file(images: &ImageStore, file: &Path) -> Result<String, PictureError> {
    let extension = file.extension().and_then(|e| e.to_str()).unwrap_or_default().to_ascii_lowercase();
    let (bytes, extension) = match extension.as_str() {
        "jpg" | "jpeg" | "png" => {
            let bytes = std::fs::read(file).map_err(|e| PictureError::File(FileError::new(&e, file)))?;
            (bytes, if extension == "png" { "png" } else { "jpg" })
        }
        _ => {
            std::fs::File::open(file).map_err(|e| PictureError::File(FileError::new(&e, file)))?;
            (gfx::encode_png_file(file).map_err(|_| PictureError::NotAPicture)?, "png")
        }
    };
    images.save(&bytes, extension).map_err(PictureError::File)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn measuring_an_offscreen_huge_picture_does_not_start_a_decode() {
        let picture = PictureView::<crate::app::App> {
            file: File { full: PathBuf::new(), relative: String::new() },
            host: Host::for_test(),
            picture: Live::new(Picture {
                info: Some(PictureInfo { w: 20_000, h: 20_000, orientation: 1 }),
                image: None, decoded: 0, problem: BAD, request: Arc::default(), decoding: false,
            }),
            text: Cell::new(TextStyle::new("Consolas", 14.0)),
        };
        assert_eq!(picture.measure(250.0, 1.0, false), Size::new(250.0, 250.0));
        assert!(!picture.picture.state.borrow().decoding);
    }

    #[test]
    fn picture_fits_the_dpi_and_decodes_in_steps() {
        assert_eq!(measured_picture(500.0, 2.0, 250, (250, 100), false), Size::new(127.0, 52.0));
        assert_eq!(measured_picture(102.0, 1.0, 250, (250, 100), false), Size::new(102.0, 42.0));
        assert_eq!(decode_width(1200, 481), 512);
        assert_eq!(decode_width(500, 481), 500);
    }

    #[test]
    fn rounded_picture_borders_change_the_measured_height_when_selected() {
        assert_eq!(measured_picture(342.4, 1.25, 1220, (512, 117), false), Size::new(342.4, 79.2));
        assert_eq!(measured_picture(342.4, 1.25, 1220, (512, 117), true), Size::new(342.4, 80.8));
        assert_eq!(measured_picture(342.4, 1.25, 280, (280, 1220), true), Size::new(225.6, 977.6));
        let area = fit_picture(Rect::new(2.0, 2.0, 278.0, 1218.0), (280, 1220), 1.0);
        assert_eq!(area, Rect::new(2.0, 6.0, 278.0, 1211.0));
    }
}
