//! Pictures: decoding at a wanted width and upright (WIC), encoding, and the bitmaps that are drawn.

use super::{factories, Size};
use std::path::Path;
use std::sync::OnceLock;
use windows::core::{w, Result, PCWSTR};
use windows::Win32::Foundation::{GENERIC_READ, HGLOBAL};
use windows::Win32::Graphics::Direct2D::Common::*;
use windows::Win32::Graphics::Direct2D::*;
use windows::Win32::Graphics::Gdi::{HBITMAP, HPALETTE};
use windows::Win32::Graphics::Imaging::*;
use windows::Win32::System::Com::StructuredStorage::{CreateStreamOnHGlobal, GetHGlobalFromStream, PROPVARIANT};
use windows::Win32::System::Com::{CoCreateInstance, CoIncrementMTAUsage, IStream, CLSCTX_INPROC_SERVER};
use windows::Win32::System::Memory::{GlobalLock, GlobalUnlock};
use windows::Win32::UI::Shell::SHCreateMemStream;
use windows_core::Interface;

/// A decoded picture: premultiplied BGRA, upright. Can be made on any thread.
#[derive(Clone)]
pub struct Pixels {
    pub w: u32,
    pub h: u32,
    pub data: Vec<u8>,
}

/// What a file says about its picture before any pixel is decoded.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PictureInfo {
    /// Size of the upright picture.
    pub w: u32,
    pub h: u32,
    /// EXIF orientation, 1 to 8.
    pub orientation: u16,
}

impl PictureInfo {
    fn sideways(&self) -> bool {
        self.orientation >= 5
    }
}

struct Shared(IWICImagingFactory);
// WIC's objects may be used from any thread.
unsafe impl Send for Shared {}
unsafe impl Sync for Shared {}

fn wic() -> Result<&'static IWICImagingFactory> {
    static WIC: OnceLock<Shared> = OnceLock::new();
    if let Some(made) = WIC.get() {
        return Ok(&made.0);
    }
    unsafe {
        // COM for every thread, for good: without it WIC is unloaded when the last thread that used COM ends,
        // and the shared factory points at nothing. The UI thread keeps its own mode.
        CoIncrementMTAUsage()?;
        let made = CoCreateInstance(&CLSID_WICImagingFactory, None, CLSCTX_INPROC_SERVER)?;
        Ok(&WIC.get_or_init(|| Shared(made)).0)
    }
}

fn file_decoder(file: &Path) -> Result<IWICBitmapDecoder> {
    let name: Vec<u16> = std::os::windows::ffi::OsStrExt::encode_wide(file.as_os_str()).chain([0]).collect();
    unsafe { wic()?.CreateDecoderFromFilename(PCWSTR(name.as_ptr()), None, GENERIC_READ, WICDecodeMetadataCacheOnDemand) }
}

fn bytes_decoder(bytes: &[u8]) -> Result<IWICBitmapDecoder> {
    unsafe {
        let stream: IStream = SHCreateMemStream(Some(bytes)).ok_or(windows::Win32::Foundation::E_OUTOFMEMORY)?;
        wic()?.CreateDecoderFromStream(&stream, std::ptr::null(), WICDecodeMetadataCacheOnDemand)
    }
}

fn info(frame: &IWICBitmapFrameDecode) -> Result<PictureInfo> {
    let (mut w, mut h) = (0, 0);
    unsafe { frame.GetSize(&mut w, &mut h)? };
    // No EXIF block (PNG screenshots, most web pictures): already upright.
    let orientation = unsafe {
        let mut value = PROPVARIANT::default();
        frame
            .GetMetadataQueryReader()
            .and_then(|q| q.GetMetadataByName(w!("System.Photo.Orientation"), &mut value))
            .ok()
            .and_then(|_| u16::try_from(&value).ok())
            .filter(|o| (1..=8).contains(o))
            .unwrap_or(1)
    };
    let (w, h) = if orientation >= 5 { (h, w) } else { (w, h) };
    Ok(PictureInfo { w, h, orientation })
}

/// Size and orientation of a picture file, without decoding it.
pub fn probe(file: &Path) -> Result<PictureInfo> {
    unsafe { info(&file_decoder(file)?.GetFrame(0)?) }
}

/// Decodes a file so that the upright picture is at most `width` pixels wide (0: its full size).
pub fn decode_file(file: &Path, width: u32) -> Result<Pixels> {
    unsafe { decode_frame(&file_decoder(file)?.GetFrame(0)?, width) }
}

/// Saves the first frame with its original pixel format where PNG supports it.
pub fn encode_png_file(file: &Path) -> Result<Vec<u8>> {
    unsafe { encode_png(&file_decoder(file)?.GetFrame(0)?.cast()?) }
}

/// The same for a picture in memory.
pub fn decode(bytes: &[u8], width: u32) -> Result<Pixels> {
    unsafe { decode_frame(&bytes_decoder(bytes)?.GetFrame(0)?, width) }
}

fn decode_frame(frame: &IWICBitmapFrameDecode, width: u32) -> Result<Pixels> {
    let full = info(frame)?;
    let source: IWICBitmapSource = frame.cast()?;
    let source = if width > 0 && width < full.w {
        let height = (full.h as u64 * width as u64 / full.w as u64).max(1) as u32;
        let (w, h) = if full.sideways() { (height, width) } else { (width, height) };
        scaler(&source, w, h)? // scales while decoding: faster and better than shrinking afterwards
    } else {
        source
    };
    Ok(read(&source)?.upright(full.orientation))
}

/// Fant, which is what WPF's HighQuality scaling uses.
fn scaler(source: &IWICBitmapSource, w: u32, h: u32) -> Result<IWICBitmapSource> {
    unsafe {
        let s = wic()?.CreateBitmapScaler()?;
        s.Initialize(source, w.max(1), h.max(1), WICBitmapInterpolationModeFant)?;
        s.cast()
    }
}

fn converted(source: &IWICBitmapSource, format: &windows::core::GUID) -> Result<IWICBitmapSource> {
    unsafe {
        let c = wic()?.CreateFormatConverter()?;
        c.Initialize(source, format, WICBitmapDitherTypeNone, None, 0.0, WICBitmapPaletteTypeCustom)?;
        c.cast()
    }
}

fn read(source: &IWICBitmapSource) -> Result<Pixels> {
    unsafe {
        let source = converted(source, &GUID_WICPixelFormat32bppPBGRA)?;
        let (mut w, mut h) = (0, 0);
        source.GetSize(&mut w, &mut h)?;
        let stride = w.checked_mul(4).ok_or(windows::Win32::Foundation::E_OUTOFMEMORY)?;
        let size = stride.checked_mul(h).ok_or(windows::Win32::Foundation::E_OUTOFMEMORY)? as usize;
        let mut data = Vec::new();
        data.try_reserve_exact(size).map_err(|_| windows::Win32::Foundation::E_OUTOFMEMORY)?;
        data.resize(size, 0);
        source.CopyPixels(std::ptr::null(), stride, &mut data)?;
        Ok(Pixels { w, h, data })
    }
}

impl Pixels {
    pub fn new(w: u32, h: u32) -> Self {
        Self { w, h, data: vec![0; w as usize * h as usize * 4] }
    }

    /// The picture on a bitmap of the clipboard's. Its alpha is ignored: most programs leave rubbish there.
    pub fn from_hbitmap(bitmap: HBITMAP) -> Result<Pixels> {
        unsafe { read(&wic()?.CreateBitmapFromHBITMAP(bitmap, HPALETTE::default(), WICBitmapIgnoreAlpha)?.cast()?) }
    }

    /// Premultiplied BGRA of one pixel.
    pub fn at(&self, x: u32, y: u32) -> [u8; 4] {
        let i = (y as usize * self.w as usize + x as usize) * 4;
        self.data[i..i + 4].try_into().expect("four bytes")
    }

    fn source(&self) -> Result<IWICBitmapSource> {
        unsafe { wic()?.CreateBitmapFromMemory(self.w, self.h, &GUID_WICPixelFormat32bppPBGRA, self.w * 4, &self.data)?.cast() }
    }

    pub fn scaled(&self, w: u32, h: u32) -> Result<Pixels> {
        read(&scaler(&self.source()?, w, h)?)
    }

    pub fn to_png(&self) -> Result<Vec<u8>> {
        encode_png(&converted(&self.source()?, &GUID_WICPixelFormat32bppBGRA)?)
    }
}

fn encode_png(source: &IWICBitmapSource) -> Result<Vec<u8>> {
    unsafe {
            let stream = CreateStreamOnHGlobal(HGLOBAL::default(), true)?;
            let encoder = wic()?.CreateEncoder(&GUID_ContainerFormatPng, std::ptr::null())?;
            encoder.Initialize(&stream, WICBitmapEncoderNoCache)?;
            let mut frame = None;
            encoder.CreateNewFrame(&mut frame, std::ptr::null_mut())?;
            let frame = frame.ok_or(windows::Win32::Foundation::E_FAIL)?;
            frame.Initialize(None)?;
            let (mut width, mut height) = (0, 0);
            source.GetSize(&mut width, &mut height)?;
            frame.SetSize(width, height)?;
            let original = source.GetPixelFormat()?;
            let mut format = original;
            frame.SetPixelFormat(&mut format)?;
            if format == original {
                frame.WriteSource(source, std::ptr::null())?;
            } else {
                frame.WriteSource(&converted(source, &format)?, std::ptr::null())?;
            }
            frame.Commit()?;
            encoder.Commit()?;
            let mut end = 0;
            stream.Seek(0, windows::Win32::System::Com::STREAM_SEEK_END, Some(&mut end))?;
            let memory = GetHGlobalFromStream(&stream)?;
            let from = GlobalLock(memory) as *const u8;
            if from.is_null() {
                return Err(windows::core::Error::from_thread());
            }
            let bytes = std::slice::from_raw_parts(from, end as usize).to_vec();
            let _ = GlobalUnlock(memory);
            Ok(bytes)
    }
}

impl Pixels {
    /// Turned the way its EXIF orientation says.
    fn upright(self, orientation: u16) -> Pixels {
        if !(2..=8).contains(&orientation) {
            return self;
        }
        let (w, h) = (self.w as usize, self.h as usize);
        let (nw, nh) = if orientation >= 5 { (h, w) } else { (w, h) };
        let mut out = Vec::with_capacity(self.data.len());
        for y in 0..nh {
            for x in 0..nw {
                let (sx, sy) = match orientation {
                    2 => (w - 1 - x, y),
                    3 => (w - 1 - x, h - 1 - y),
                    4 => (x, h - 1 - y),
                    5 => (y, x),
                    6 => (y, h - 1 - x),
                    7 => (w - 1 - y, h - 1 - x),
                    _ => (w - 1 - y, x),
                };
                let i = (sy * w + sx) * 4;
                out.extend_from_slice(&self.data[i..i + 4]);
            }
        }
        Pixels { w: nw as u32, h: nh as u32, data: out }
    }
}

/// A picture ready to draw. Cheap to clone (the bitmap is shared); made and used on the UI thread.
#[derive(Clone)]
pub struct Image {
    pub(super) bitmap: ID2D1Bitmap,
    /// Size in its own pixels.
    pub w: u32,
    pub h: u32,
}

impl Image {
    pub fn new(p: &Pixels) -> Result<Image> {
        let size = D2D_SIZE_U { width: p.w, height: p.h };
        let bitmap = unsafe { factories().target.CreateBitmap(size, Some(p.data.as_ptr().cast()), p.w * 4, &super::bitmap_properties())? };
        Ok(Image { bitmap, w: p.w, h: p.h })
    }

    /// Reuses the drawing bitmap for the next frame of a video.
    pub fn update(&self, p: &Pixels) -> bool {
        (self.w, self.h) == (p.w, p.h) && p.data.len() == p.w as usize * p.h as usize * 4
            && unsafe { self.bitmap.CopyFromMemory(None, p.data.as_ptr().cast(), p.w * 4) }.is_ok()
    }

    /// Decodes an embedded picture, at most `width` pixels wide (0: its full size).
    pub fn from_bytes(bytes: &[u8], width: u32) -> Result<Image> {
        Image::new(&decode(bytes, width)?)
    }

    /// Its size in DIPs when one picture pixel is one screen pixel.
    pub fn size(&self, scale: f32) -> Size {
        Size::new(self.w as f32 / scale, self.h as f32 / scale)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn numbered() -> Pixels {
        // 3 x 2, the blue channel counts 1..6
        Pixels { w: 3, h: 2, data: (1..=6).flat_map(|n| [n, 0, 0, 255]).collect() }
    }

    fn order(p: &Pixels) -> Vec<u8> {
        p.data.iter().step_by(4).copied().collect()
    }

    #[test]
    fn orientation_turns_the_picture_upright() {
        let turned = |o| {
            let p = numbered().upright(o);
            (p.w, order(&p))
        };
        assert_eq!(turned(1), (3, vec![1, 2, 3, 4, 5, 6]));
        assert_eq!(turned(2), (3, vec![3, 2, 1, 6, 5, 4]));
        assert_eq!(turned(3), (3, vec![6, 5, 4, 3, 2, 1]));
        assert_eq!(turned(4), (3, vec![4, 5, 6, 1, 2, 3]));
        assert_eq!(turned(5), (2, vec![1, 4, 2, 5, 3, 6]));
        assert_eq!(turned(6), (2, vec![4, 1, 5, 2, 6, 3]));
        assert_eq!(turned(7), (2, vec![6, 3, 5, 2, 4, 1]));
        assert_eq!(turned(8), (2, vec![3, 6, 2, 5, 1, 4]));
    }

    #[test]
    fn png_round_trip_and_scaled_decode() {
        let p = Pixels { w: 64, h: 32, data: [10, 20, 30, 255].repeat(64 * 32) };
        let png = p.to_png().unwrap();
        assert_eq!(decode(&png, 0).unwrap().data, p.data);
        let small = decode(&png, 16).unwrap();
        assert_eq!((small.w, small.h, small.at(3, 3)), (16, 8, [10, 20, 30, 255]));
        assert_eq!(decode(&png, 500).unwrap().w, 64, "never blown up");
        assert!(decode(b"not a picture", 0).is_err());
    }
}
