//! Views/PictureView.cs, and storing pictures (NoteWindow.Pictures.cs SavePictureFile, EncodePng).
// STUB: to be ported.

use opennote_core::{ImageStore, PictureError};
use std::path::Path;

/// JPEG photos are kept as they are; anything else is stored as PNG. Gives the path for the note's text.
pub fn save_file(_images: &ImageStore, _file: &Path) -> Result<String, PictureError> {
    Err(PictureError::NotAPicture)
}
