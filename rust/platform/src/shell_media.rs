//! What Explorer knows about a video without playing it (Native/ShellMedia.cs): a still picture and its length.

use std::path::Path;
use std::time::Duration;

use windows::core::{Result, GUID, HSTRING};
use windows::Win32::Foundation::{PROPERTYKEY, SIZE};
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::System::Variant::VT_UI8;
use windows::Win32::UI::Shell::PropertiesSystem::{IPropertyStore, SHGetPropertyStoreFromParsingName, GPS_DEFAULT};
use windows::Win32::UI::Shell::{IShellItemImageFactory, SHCreateItemFromParsingName, SIIGBF_BIGGERSIZEOK, SIIGBF_THUMBNAILONLY};

use crate::win32::Com;

/// A picture: 32-bit BGRA, top row first, no gaps between rows.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Pixels {
    pub width: u32,
    pub height: u32,
    pub bgra: Vec<u8>,
}

/// A frame of the video (opaque), about `size` pixels wide or high; None when Windows can't make one.
/// Slow: call it from a background thread.
pub fn thumbnail(file: &Path, size: i32) -> Option<Pixels> {
    let _com = Com::new();
    unsafe {
        let item: IShellItemImageFactory = SHCreateItemFromParsingName(&HSTRING::from(file), None).ok()?;
        let bitmap = item.GetImage(SIZE { cx: size, cy: size }, SIIGBF_BIGGERSIZEOK | SIIGBF_THUMBNAILONLY).ok()?;
        let mut picture = pixels_of(bitmap);
        let _ = DeleteObject(bitmap.into());
        if let Some(p) = &mut picture {
            p.bgra.chunks_exact_mut(4).for_each(|p| p[3] = 255); // video has no transparency, whatever the handler left there
        }
        picture
    }
}

/// The length Windows reads from the file, or zero.
pub fn length(file: &Path) -> Duration {
    let _com = Com::new();
    // System.Media.Duration, in 100 ns
    let duration = PROPERTYKEY { fmtid: GUID::from_u128(0x64440490_4C8B_11D1_8B70_080036B11A03), pid: 3 };
    let read = || -> Result<Duration> {
        unsafe {
            let store: IPropertyStore = SHGetPropertyStoreFromParsingName(&HSTRING::from(file), None, GPS_DEFAULT)?;
            let value = store.GetValue(&duration)?;
            let value = &value.Anonymous.Anonymous;
            Ok(if value.vt == VT_UI8 { Duration::from_nanos(value.Anonymous.uhVal * 100) } else { Duration::ZERO })
        }
    };
    read().unwrap_or_default()
}

/// Any GDI bitmap's pixels.
pub(crate) unsafe fn pixels_of(bitmap: HBITMAP) -> Option<Pixels> {
    let mut size = BITMAP::default();
    if GetObjectW(bitmap.into(), size_of::<BITMAP>() as i32, Some(&mut size as *mut _ as _)) == 0 || size.bmWidth <= 0 || size.bmHeight == 0 {
        return None;
    }
    let (width, height) = (size.bmWidth as u32, size.bmHeight.unsigned_abs());
    let mut info = BITMAPINFO {
        bmiHeader: BITMAPINFOHEADER {
            biSize: size_of::<BITMAPINFOHEADER>() as u32,
            biWidth: width as i32,
            biHeight: -(height as i32), // top row first
            biPlanes: 1,
            biBitCount: 32,
            biCompression: BI_RGB.0,
            ..Default::default()
        },
        ..Default::default()
    };
    let mut bgra = vec![0u8; width as usize * height as usize * 4];
    let screen = GetDC(None);
    let lines = GetDIBits(screen, bitmap, 0, height, Some(bgra.as_mut_ptr() as _), &mut info, DIB_RGB_COLORS);
    ReleaseDC(None, screen);
    (lines > 0).then_some(Pixels { width, height, bgra })
}

#[cfg(test)]
pub(crate) fn media(name: &str) -> std::path::PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../tools/media").join(name).canonicalize().map(|p| {
        // Without \\?\: the shell doesn't take it.
        p.to_string_lossy().trim_start_matches(r"\\?\").into()
    }).unwrap()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_video_has_a_still_and_a_length() {
        let video = media("v.mp4");
        let still = thumbnail(&video, 640).unwrap();
        assert!(still.width.max(still.height) >= 256, "{}x{}", still.width, still.height);
        assert!((still.width as f64 / still.height as f64 - 16.0 / 9.0).abs() < 0.05, "{}x{}", still.width, still.height);
        assert_eq!(still.bgra.len(), (still.width * still.height * 4) as usize);
        let light = still.bgra.chunks_exact(4).filter(|p| p[0] as u32 + p[1] as u32 + p[2] as u32 > 90).count();
        assert!(light * 10 > still.bgra.len() / 4, "not black");
        assert!(still.bgra.chunks_exact(4).all(|p| p[3] == 255));
        assert!((length(&video).as_secs_f64() - 8.0).abs() < 0.2, "{:?}", length(&video));
        assert_eq!(length(&media("a.wav")).as_millis(), 6455);
    }

    #[test]
    fn what_is_not_a_video() {
        let dir = crate::win32::temp_dir("shell");
        let file = dir.join("fake.mp4");
        std::fs::write(&file, "no video").unwrap();
        assert_eq!(thumbnail(&file, 640), None);
        assert_eq!(length(&file), Duration::ZERO);
        assert_eq!(thumbnail(&dir.join("gone.mp4"), 640), None);
        assert_eq!(length(&dir.join("gone.mp4")), Duration::ZERO);
        std::fs::remove_dir_all(dir).unwrap();
    }
}
