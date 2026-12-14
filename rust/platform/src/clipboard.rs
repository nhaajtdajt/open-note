//! The clipboard: text, RTF, files, "PNG", bitmaps and our own format. The decoding functions work on
//! plain bytes, so dropped data can use them too.

use std::path::PathBuf;
use std::time::Duration;

use windows::core::{Result, HSTRING};
use windows::Win32::Foundation::{GlobalFree, HANDLE, HGLOBAL, HWND};
use windows::Win32::Graphics::Gdi::{BITMAPINFOHEADER, BI_RGB, HBITMAP};
use windows::Win32::System::DataExchange::*;
use windows::Win32::System::Memory::{GlobalAlloc, GlobalLock, GlobalSize, GlobalUnlock, GMEM_MOVEABLE};
use windows::Win32::System::Ole::{CF_BITMAP, CF_DIB, CF_HDROP, CF_UNICODETEXT, CLIPBOARD_FORMAT};

use crate::shell_media::{pixels_of, Pixels};

pub const TEXT: u32 = CF_UNICODETEXT.0 as u32;
pub const FILES: u32 = CF_HDROP.0 as u32;
pub const BITMAP: u32 = CF_BITMAP.0 as u32;
const DIB: CLIPBOARD_FORMAT = CF_DIB;

/// The number of a named format: "Rich Text Format", "PNG", or one of our own.
pub fn format(name: &str) -> u32 {
    unsafe { RegisterClipboardFormatW(&HSTRING::from(name)) }
}

pub fn rtf_format() -> u32 {
    format("Rich Text Format")
}

pub fn png_format() -> u32 {
    format("PNG")
}

/// The clipboard, opened for reading; closed when dropped. Keep it only as long as needed: no other
/// app can use it meanwhile.
pub struct Clipboard(());

impl Clipboard {
    /// `owner` is one of our windows. None when another app keeps the clipboard open for a whole second (as long as WPF tries).
    pub fn open(owner: Option<HWND>) -> Option<Clipboard> {
        for attempt in 0..10 {
            if attempt > 0 {
                std::thread::sleep(Duration::from_millis(100));
            }
            if unsafe { OpenClipboard(owner) }.is_ok() {
                return Some(Clipboard(()));
            }
        }
        None
    }

    pub fn has(&self, format: u32) -> bool {
        unsafe { IsClipboardFormatAvailable(format) }.is_ok()
    }

    /// The bytes of a format (RTF, "PNG", our own…). The block may be a little longer than what was put in.
    pub fn bytes(&self, format: u32) -> Option<Vec<u8>> {
        unsafe {
            let block = HGLOBAL(GetClipboardData(format).ok()?.0);
            let at = GlobalLock(block) as *const u8;
            if at.is_null() {
                return None;
            }
            let bytes = std::slice::from_raw_parts(at, GlobalSize(block)).to_vec();
            let _ = GlobalUnlock(block);
            Some(bytes)
        }
    }

    pub fn text(&self) -> Option<String> {
        self.bytes(TEXT).map(|b| decode_text(&b))
    }

    /// The files copied in Explorer (or with "Copy as file" elsewhere); empty when there are none.
    pub fn files(&self) -> Vec<PathBuf> {
        self.bytes(FILES).map(|b| decode_files(&b)).unwrap_or_default()
    }

    /// The picture, from whichever bitmap format is there.
    pub fn bitmap(&self) -> Option<Pixels> {
        unsafe {
            let bitmap = HBITMAP(GetClipboardData(BITMAP).ok()?.0);
            let mut pixels = pixels_of(bitmap)?;
            // Most apps leave the fourth byte empty; only a picture that uses it has transparency.
            if pixels.bgra.chunks_exact(4).all(|p| p[3] == 0) {
                pixels.bgra.chunks_exact_mut(4).for_each(|p| p[3] = 255);
            }
            Some(pixels)
        }
    }
}

impl Drop for Clipboard {
    fn drop(&mut self) {
        unsafe {
            let _ = CloseClipboard();
        }
    }
}

/// Replaces what is on the clipboard: (format, bytes) in order of preference, best first. Use the
/// `encode_…` functions for text, files and pictures; RTF, "PNG" and our own format are plain bytes.
pub fn write(owner: Option<HWND>, formats: &[(u32, Vec<u8>)]) -> Result<()> {
    let _open = Clipboard::open(owner).ok_or_else(windows::core::Error::from_thread)?;
    unsafe {
        EmptyClipboard()?;
        for (format, bytes) in formats {
            // Never empty: Windows takes a block of no bytes for a deleted one.
            let block = GlobalAlloc(GMEM_MOVEABLE, bytes.len().max(1))?;
            let at = GlobalLock(block) as *mut u8;
            std::ptr::copy_nonoverlapping(bytes.as_ptr(), at, bytes.len());
            let _ = GlobalUnlock(block);
            if let Err(e) = SetClipboardData(*format, Some(HANDLE(block.0))) {
                let _ = GlobalFree(Some(block)); // Windows only owns it when it took it
                return Err(e);
            }
        }
    }
    Ok(())
}

pub fn write_text(owner: Option<HWND>, text: &str) -> Result<()> {
    write(owner, &[encode_text(text)])
}

// ---------- The formats ----------

pub fn encode_text(text: &str) -> (u32, Vec<u8>) {
    (TEXT, text.encode_utf16().chain([0]).flat_map(u16::to_le_bytes).collect())
}

fn units(bytes: &[u8]) -> Vec<u16> {
    bytes.chunks_exact(2).map(|b| u16::from_le_bytes([b[0], b[1]])).collect()
}

pub fn decode_text(bytes: &[u8]) -> String {
    let units = units(bytes);
    String::from_utf16_lossy(units.split(|&u| u == 0).next().unwrap_or_default())
}

const DROPFILES_SIZE: usize = 20; // offset of the names, a point, two flags: 4 bytes each

pub fn encode_files(files: &[PathBuf]) -> (u32, Vec<u8>) {
    use std::os::windows::ffi::OsStrExt;
    let mut bytes = vec![0u8; DROPFILES_SIZE];
    bytes[0] = DROPFILES_SIZE as u8;
    bytes[16] = 1; // the names are Unicode
    let names = files.iter().flat_map(|f| f.as_os_str().encode_wide().chain([0])).chain([0]);
    bytes.extend(names.flat_map(u16::to_le_bytes));
    (FILES, bytes)
}

pub fn decode_files(bytes: &[u8]) -> Vec<PathBuf> {
    use std::os::windows::ffi::OsStringExt;
    let Some(start) = bytes.first_chunk().map(|b| u32::from_le_bytes(*b) as usize) else { return Vec::new() };
    // Names in the old code page (apps of the 1990s) are left alone.
    let Some(names) = bytes.get(start..).filter(|_| bytes.get(16).is_some_and(|&wide| wide != 0)) else { return Vec::new() };
    units(names).split(|&u| u == 0).take_while(|n| !n.is_empty()).map(|n| std::ffi::OsString::from_wide(n).into()).collect()
}

/// A picture as a device-independent bitmap; Windows offers the other bitmap formats from it.
pub fn encode_bitmap(picture: &Pixels) -> (u32, Vec<u8>) {
    let header = BITMAPINFOHEADER {
        biSize: size_of::<BITMAPINFOHEADER>() as u32,
        biWidth: picture.width as i32,
        biHeight: picture.height as i32, // bottom row first, the one order every app reads
        biPlanes: 1,
        biBitCount: 32,
        biCompression: BI_RGB.0,
        ..Default::default()
    };
    let mut bytes = unsafe { std::slice::from_raw_parts(&header as *const _ as *const u8, size_of_val(&header)) }.to_vec();
    bytes.extend(picture.bgra.chunks_exact(picture.width.max(1) as usize * 4).rev().flatten());
    (DIB.0 as u32, bytes)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn text_and_file_lists() {
        assert_eq!(decode_text(&encode_text("Tiếng Việt 😀\r\n").1), "Tiếng Việt 😀\r\n");
        assert_eq!(decode_text(&[b'a', 0, b'b', 0, 0, 0, b'x', 0]), "ab"); // a longer block
        assert_eq!(decode_text(&[]), "");
        let files: Vec<PathBuf> = vec![r"C:\a b\ảnh.png".into(), r"D:\2.mp4".into()];
        assert_eq!(decode_files(&encode_files(&files).1), files);
        assert!(decode_files(&encode_files(&[]).1).is_empty());
        assert!(decode_files(&[]).is_empty() && decode_files(&[200, 0, 0, 0, 1]).is_empty());
    }
}
