//! Views/PictureView.cs, and storing pictures (NoteWindow.Pictures.cs).

use super::attachment_view::{File, Host, Live, BORDER, SELECTED};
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
        let target = decode_width(info.w, shown);
        p.request.store(target, Relaxed);
        if target <= p.decoded || p.decoding {
            return;
        }
        p.decoding = true;
        let (host, id, path, request, decoded) = (self.host, self.picture.id, self.file.full.clone(), p.request.clone(), p.decoded);
        std::thread::spawn(move || {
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
                    p.image = Some(image);
                    p.decoded = width;
                } else if width > p.decoded {
                    // Leave the last good bitmap up if the file is no longer readable.
                    p.decoded = width;
                }
                false
            });
        });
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

fn picture_size(width: f32, scale: f32, info: PictureInfo) -> Size {
    let w = (width - 2.0).max(0.0).min(info.w as f32 / scale);
    Size::new(w + 2.0, w * (info.h as f32 / info.w as f32) + 2.0)
}

impl<A: Application> Attachment for PictureView<A> {
    fn markup(&self) -> String { self.file.markup() }
    fn file(&self) -> Option<PathBuf> { Some(self.file.full.clone()) }
    fn is_picture(&self) -> bool { true }
    fn tip(&self) -> Option<String> { Some(t("Click to select, double-click to open").into()) }

    fn size_with_text(&self, width: f32, scale: f32, text: TextStyle) -> Size {
        self.text.set(TextStyle { line_height: 0.0, ..text });
        self.size(width, scale)
    }

    fn size(&self, width: f32, scale: f32) -> Size {
        let mut p = self.picture.state.borrow_mut();
        if let Some(info) = p.info {
            let size = picture_size(width, scale, info);
            if p.image.is_none() {
                let first = decode_width(info.w, ((size.w - 2.0) * scale).ceil() as u32).min(FIRST_DECODE);
                p.image = gfx::decode_file(&self.file.full, first).ok().and_then(|pixels| Image::new(&pixels).ok());
                p.decoded = first;
                if p.image.is_none() {
                    p.info = None;
                }
            }
            if p.info.is_some() {
                return size;
            }
        }
        let text = Text::single(t(p.problem), &self.text.get());
        Size::new((text.size.w + 14.0).min(width), text.size.h + 8.0)
    }

    fn paint(&self, c: &Canvas, r: Rect, selected: bool, ink: Color) {
        let edge = if selected { 2.0 } else { 1.0 };
        let inner = r.inset(edge);
        c.stroke_round(r.inset(edge / 2.0), RADIUS - edge / 2.0, if selected { SELECTED } else { BORDER }, edge);
        let p = self.picture.state.borrow();
        if let Some(image) = &p.image {
            c.clip_round(inner, RADIUS - 1.0, |c| c.image(image, inner));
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
    fn picture_fits_the_dpi_and_decodes_in_steps() {
        let info = PictureInfo { w: 250, h: 100, orientation: 1 };
        assert_eq!(picture_size(500.0, 2.0, info), Size::new(127.0, 52.0));
        assert_eq!(picture_size(102.0, 1.0, info), Size::new(102.0, 42.0));
        assert_eq!(decode_width(1200, 481), 512);
        assert_eq!(decode_width(500, 481), 500);
    }
}
