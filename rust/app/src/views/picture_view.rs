//! Views/PictureView.cs, and storing pictures (NoteWindow.Pictures.cs SavePictureFile, EncodePng).
use opennote_core::{FileError, ImageStore, PictureError};
use opennote_ui::gfx::decode_file;
use std::path::Path;

/// JPEG photos are kept as they are; anything else is stored as PNG. Gives the path for the note's text.
pub fn save_file(images: &ImageStore, file: &Path) -> Result<String, PictureError> {
    let ext = file.extension().unwrap_or_default().to_string_lossy().to_ascii_lowercase();
    let (format, bytes) = match ext.as_str() {
        "png" | "jpg" | "jpeg" => {
            let bytes = std::fs::read(file).map_err(|e| PictureError::File(FileError::new(&e, file)))?;
            (if ext == "png" { "png" } else { "jpg" }, bytes)
        }
        _ => {
            let bytes = decode_file(file, 0).and_then(|pixels| pixels.to_png()).map_err(|e| PictureError::File(FileError {
                unauthorized: false,
                message: e.message(),
            }))?;
            ("png", bytes)
        }
    };
    images.save(&bytes, format).map_err(PictureError::File)
}
