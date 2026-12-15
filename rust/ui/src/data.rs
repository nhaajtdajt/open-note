//! What is on the clipboard or dragged over a window, and putting things there.

use crate::event::{input, Event, Mods};
use crate::gfx::{Pixels, Point};
use crate::run::{self, WinId};
use std::cell::{Cell, RefCell};
use std::path::PathBuf;
use std::rc::Rc;
use windows::core::{implement, w, Ref, Result, HRESULT};
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Gdi::{ScreenToClient, BITMAPINFOHEADER};
use windows::Win32::System::Com::*;
use windows::Win32::System::DataExchange::RegisterClipboardFormatW;
use windows::Win32::System::Memory::{GlobalAlloc, GlobalLock, GlobalSize, GlobalUnlock, GMEM_MOVEABLE};
use windows::Win32::System::Ole::*;
use windows::Win32::System::SystemServices::{MK_CONTROL, MK_LBUTTON, MK_RBUTTON, MK_SHIFT, MODIFIERKEYS_FLAGS};
use windows::Win32::UI::Shell::{DragQueryFileW, SHCreateStdEnumFmtEtc, DROPFILES, HDROP};

/// Not in the SDK's list: the Alt key during a drag.
const MK_ALT: u32 = 0x20;

fn rtf_format() -> u16 {
    unsafe { RegisterClipboardFormatW(w!("Rich Text Format")) as u16 }
}

fn png_format() -> u16 {
    unsafe { RegisterClipboardFormatW(w!("PNG")) as u16 }
}

fn note_selection_format() -> u16 {
    unsafe { RegisterClipboardFormatW(w!("Open Note mixed selection")) as u16 }
}

fn wanted(format: u16, medium: TYMED) -> FORMATETC {
    FORMATETC { cfFormat: format, ptd: std::ptr::null_mut(), dwAspect: DVASPECT_CONTENT.0, lindex: -1, tymed: medium.0 as u32 }
}

/// What a drop would do.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum Effect {
    #[default]
    None,
    Copy,
    Move,
}

impl Effect {
    fn from(e: DROPEFFECT) -> Self {
        if e & DROPEFFECT_MOVE != DROPEFFECT_NONE {
            Effect::Move
        } else if e & DROPEFFECT_COPY != DROPEFFECT_NONE {
            Effect::Copy
        } else {
            Effect::None
        }
    }
}

/// Something offered to us: the clipboard's content, or what is being dragged.
pub struct Data {
    object: IDataObject,
    allowed: DROPEFFECT,
    effect: Cell<Effect>,
}

impl std::fmt::Debug for Data {
    fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        f.write_str("Data")
    }
}

thread_local! {
    /// Stands in for the clipboard while a script drives the app, so the user's own is left alone.
    static TEST_CLIPBOARD: RefCell<Option<IDataObject>> = const { RefCell::new(None) };
}

impl Data {
    fn new(object: IDataObject, allowed: DROPEFFECT) -> Self {
        Data { object, allowed, effect: Cell::default() }
    }

    /// What is on the clipboard now.
    pub fn clipboard() -> Option<Data> {
        if input::testing() {
            return TEST_CLIPBOARD.with_borrow(|c| c.clone()).map(|o| Data::new(o, DROPEFFECT_COPY));
        }
        patiently(|| unsafe { OleGetClipboard() }).ok().map(|o| Data::new(o, DROPEFFECT_COPY))
    }

    pub fn has_text(&self) -> bool {
        self.has(CF_UNICODETEXT.0, TYMED_HGLOBAL)
    }

    /// Whether the note can paste something, without fetching large clipboard data.
    pub fn has_paste_content(&self) -> bool {
        self.has_text()
            || self.has(rtf_format(), TYMED_HGLOBAL)
            || self.has(CF_HDROP.0, TYMED_HGLOBAL)
            || self.has(png_format(), TYMED_HGLOBAL)
            || self.has(CF_BITMAP.0, TYMED_GDI)
    }

    fn has(&self, format: u16, medium: TYMED) -> bool {
        unsafe { self.object.QueryGetData(&wanted(format, medium)) == S_OK }
    }

    fn bytes(&self, format: u16) -> Option<Vec<u8>> {
        self.medium(format, TYMED_HGLOBAL, |m| unsafe {
            let memory = m.u.hGlobal;
            let from = GlobalLock(memory) as *const u8;
            if from.is_null() {
                return None;
            }
            let bytes = std::slice::from_raw_parts(from, GlobalSize(memory)).to_vec();
            let _ = GlobalUnlock(memory);
            Some(bytes)
        })
    }

    fn medium<T>(&self, format: u16, medium: TYMED, read: impl FnOnce(&STGMEDIUM) -> Option<T>) -> Option<T> {
        unsafe {
            let mut m = self.object.GetData(&wanted(format, medium)).ok()?;
            let found = if m.tymed == medium.0 as u32 { read(&m) } else { None };
            ReleaseStgMedium(&mut m);
            found
        }
    }

    pub fn text(&self) -> Option<String> {
        let bytes = self.bytes(CF_UNICODETEXT.0)?;
        let wide: Vec<u16> = bytes.chunks_exact(2).map(|b| u16::from_le_bytes([b[0], b[1]])).take_while(|c| *c != 0).collect();
        Some(String::from_utf16_lossy(&wide))
    }

    pub fn rtf(&self) -> Option<Vec<u8>> {
        self.bytes(rtf_format())
    }

    pub fn note_selection(&self) -> Option<String> {
        let bytes = self.bytes(note_selection_format())?;
        String::from_utf8(bytes.into_iter().take_while(|&b| b != 0).collect()).ok()
    }

    /// Files copied or dragged in Explorer.
    pub fn files(&self) -> Vec<PathBuf> {
        self.medium(CF_HDROP.0, TYMED_HGLOBAL, |m| unsafe {
            let drop = HDROP(m.u.hGlobal.0);
            let count = DragQueryFileW(drop, u32::MAX, None);
            Some(
                (0..count)
                    .map(|i| {
                        let mut name = vec![0; DragQueryFileW(drop, i, None) as usize + 1];
                        let n = DragQueryFileW(drop, i, Some(&mut name)) as usize;
                        PathBuf::from(std::ffi::OsString::from(String::from_utf16_lossy(&name[..n])))
                    })
                    .collect(),
            )
        })
        .unwrap_or_default()
    }

    /// The bytes of a PNG file, when the other program offers one (it keeps transparency).
    pub fn png(&self) -> Option<Vec<u8>> {
        self.bytes(png_format())
    }

    /// A picture in the clipboard's own form.
    pub fn bitmap(&self) -> Option<Pixels> {
        self.medium(CF_BITMAP.0, TYMED_GDI, |m| Pixels::from_hbitmap(unsafe { m.u.hBitmap }).ok())
    }

    /// What was said about this drop so far.
    pub fn effect(&self) -> Effect {
        self.effect.get()
    }

    /// Answers a DragOver or Drop: what letting go here does. None when the source doesn't allow it.
    pub fn accept(&self, effect: Effect) {
        let want = match effect {
            Effect::Copy => DROPEFFECT_COPY,
            Effect::Move => DROPEFFECT_MOVE,
            Effect::None => DROPEFFECT_NONE,
        };
        self.effect.set(Effect::from(want & self.allowed));
    }
}

/// The clipboard belongs to one program at a time; another one may hold it for a moment.
fn patiently<T>(get: impl Fn() -> Result<T>) -> Result<T> {
    for _ in 0..10 {
        if let Ok(t) = get() {
            return Ok(t);
        }
        std::thread::sleep(std::time::Duration::from_millis(20));
    }
    get()
}

/// Things to put on the clipboard or drag out of a window, in as many forms as there are.
#[derive(Clone, Default)]
pub struct DataOut {
    pub text: Option<String>,
    pub rtf: Option<String>,
    pub files: Vec<PathBuf>,
    pub picture: Option<Pixels>,
    pub note_selection: Option<String>,
}

impl DataOut {
    pub fn text(text: impl Into<String>) -> Self {
        DataOut { text: Some(text.into()), ..Default::default() }
    }

    pub fn is_empty(&self) -> bool {
        self.text.is_none() && self.rtf.is_none() && self.files.is_empty() && self.picture.is_none()
    }

    fn formats(&self) -> Vec<(u16, Vec<u8>)> {
        let wide = |s: &str| s.encode_utf16().chain([0]).flat_map(u16::to_le_bytes).collect::<Vec<u8>>();
        let mut all = vec![];
        if let Some(rtf) = &self.rtf {
            all.push((rtf_format(), rtf.bytes().chain([0]).collect()));
        }
        if let Some(text) = &self.text {
            all.push((CF_UNICODETEXT.0, wide(text)));
        }
        if let Some(selection) = &self.note_selection {
            all.push((note_selection_format(), selection.bytes().chain([0]).collect()));
        }
        if !self.files.is_empty() {
            let start = size_of::<DROPFILES>() as u32;
            let mut bytes = vec![0; start as usize];
            bytes[..4].copy_from_slice(&start.to_le_bytes());
            bytes[start as usize - 4..].copy_from_slice(&1u32.to_le_bytes()); // fWide
            for f in &self.files {
                bytes.extend(wide(&f.to_string_lossy()));
            }
            bytes.extend([0, 0]);
            all.push((CF_HDROP.0, bytes));
        }
        if let Some(p) = &self.picture {
            if let Ok(png) = p.to_png() {
                all.push((png_format(), png));
            }
            all.push((CF_DIB.0, dib(p)));
        }
        all
    }

    fn object(&self) -> IDataObject {
        Offered { formats: self.formats() }.into()
    }

    /// Puts it on the clipboard; false when another program wouldn't let go of it.
    pub fn copy(&self) -> bool {
        let object = self.object();
        if input::testing() {
            TEST_CLIPBOARD.set(Some(object));
            return true;
        }
        // Flushed: it stays there after the app has closed.
        patiently(|| unsafe { OleSetClipboard(&object) }).is_ok() && patiently(|| unsafe { OleFlushClipboard() }).is_ok()
    }

    /// As if it had been dragged here or copied by another program (for scripted tests).
    pub fn offered(&self) -> Data {
        Data::new(self.object(), DROPEFFECT_COPY | DROPEFFECT_MOVE)
    }

    /// Lets the user drag it away while the left button is held, and says what became of it.
    /// Runs Windows' own loop: call it from [`run::outside`] only.
    pub fn drag(&self) -> Effect {
        let mut effect = DROPEFFECT_NONE;
        let source: IDropSource = Source.into();
        let result = unsafe { DoDragDrop(&self.object(), &source, DROPEFFECT_COPY | DROPEFFECT_MOVE, &mut effect) };
        if result == DRAGDROP_S_DROP { Effect::from(effect) } else { Effect::None }
    }
}

/// On white: the old bitmap format has no transparency.
fn dib(p: &Pixels) -> Vec<u8> {
    let header = BITMAPINFOHEADER {
        biSize: size_of::<BITMAPINFOHEADER>() as u32,
        biWidth: p.w as i32,
        biHeight: p.h as i32,
        biPlanes: 1,
        biBitCount: 32,
        ..Default::default()
    };
    let mut bytes = unsafe { std::slice::from_raw_parts((&raw const header).cast::<u8>(), size_of::<BITMAPINFOHEADER>()) }.to_vec();
    for row in p.data.chunks_exact(p.w as usize * 4).rev() {
        for px in row.chunks_exact(4) {
            let white = 255 - px[3];
            bytes.extend([px[0].saturating_add(white), px[1].saturating_add(white), px[2].saturating_add(white), 255]);
        }
    }
    bytes
}

#[implement(IDataObject)]
struct Offered {
    formats: Vec<(u16, Vec<u8>)>,
}

impl Offered {
    fn find(&self, f: *const FORMATETC) -> Option<&Vec<u8>> {
        let f = unsafe { f.as_ref()? };
        let fits = f.tymed & TYMED_HGLOBAL.0 as u32 != 0 && f.dwAspect == DVASPECT_CONTENT.0;
        self.formats.iter().find(|(id, _)| fits && *id == f.cfFormat).map(|(_, bytes)| bytes)
    }
}

impl IDataObject_Impl for Offered_Impl {
    fn GetData(&self, format: *const FORMATETC) -> Result<STGMEDIUM> {
        let bytes = self.find(format).ok_or(DV_E_FORMATETC)?;
        unsafe {
            let memory = GlobalAlloc(GMEM_MOVEABLE, bytes.len())?;
            let to = GlobalLock(memory) as *mut u8;
            if to.is_null() {
                let error = windows::core::Error::from_thread();
                let _ = GlobalFree(Some(memory));
                return Err(error);
            }
            std::ptr::copy_nonoverlapping(bytes.as_ptr(), to, bytes.len());
            let _ = GlobalUnlock(memory);
            Ok(STGMEDIUM { tymed: TYMED_HGLOBAL.0 as u32, u: STGMEDIUM_0 { hGlobal: memory }, ..Default::default() })
        }
    }

    fn GetDataHere(&self, _: *const FORMATETC, _: *mut STGMEDIUM) -> Result<()> {
        Err(E_NOTIMPL.into())
    }

    fn QueryGetData(&self, format: *const FORMATETC) -> HRESULT {
        if self.find(format).is_some() { S_OK } else { DV_E_FORMATETC }
    }

    fn GetCanonicalFormatEtc(&self, _: *const FORMATETC, to: *mut FORMATETC) -> HRESULT {
        if let Some(to) = unsafe { to.as_mut() } {
            to.ptd = std::ptr::null_mut();
        }
        E_NOTIMPL
    }

    fn SetData(&self, _: *const FORMATETC, _: *const STGMEDIUM, _: windows::core::BOOL) -> Result<()> {
        Err(E_NOTIMPL.into())
    }

    fn EnumFormatEtc(&self, direction: u32) -> Result<IEnumFORMATETC> {
        if direction != DATADIR_GET.0 as u32 {
            return Err(E_NOTIMPL.into());
        }
        let all: Vec<_> = self.formats.iter().map(|(id, _)| wanted(*id, TYMED_HGLOBAL)).collect();
        unsafe { SHCreateStdEnumFmtEtc(&all) }
    }

    fn DAdvise(&self, _: *const FORMATETC, _: u32, _: Ref<IAdviseSink>) -> Result<u32> {
        Err(OLE_E_ADVISENOTSUPPORTED.into())
    }

    fn DUnadvise(&self, _: u32) -> Result<()> {
        Err(OLE_E_ADVISENOTSUPPORTED.into())
    }

    fn EnumDAdvise(&self) -> Result<IEnumSTATDATA> {
        Err(OLE_E_ADVISENOTSUPPORTED.into())
    }
}

#[implement(IDropSource)]
struct Source;

impl IDropSource_Impl for Source_Impl {
    fn QueryContinueDrag(&self, escape: windows::core::BOOL, keys: MODIFIERKEYS_FLAGS) -> HRESULT {
        if escape.as_bool() || keys.0 & MK_RBUTTON.0 != 0 {
            DRAGDROP_S_CANCEL
        } else if keys.0 & MK_LBUTTON.0 == 0 {
            DRAGDROP_S_DROP
        } else {
            S_OK
        }
    }

    fn GiveFeedback(&self, _: DROPEFFECT) -> HRESULT {
        DRAGDROP_S_USEDEFAULTCURSORS
    }
}

/// Turns what is dragged over a window into its events.
#[implement(IDropTarget)]
pub(crate) struct Target {
    pub win: WinId,
    pub data: RefCell<Option<Rc<Data>>>,
}

impl Target {
    fn tell(&self, keys: MODIFIERKEYS_FLAGS, at: &POINTL, effect: *mut DROPEFFECT, event: impl FnOnce(Rc<Data>, Point, Mods) -> Event) {
        let Some(data) = self.data.borrow().clone() else { return };
        let mut p = POINT { x: at.x, y: at.y };
        let scale = self.win.scale();
        unsafe {
            let _ = ScreenToClient(self.win.hwnd(), &mut p);
        }
        let held = |m: MODIFIERKEYS_FLAGS| keys.0 & m.0 != 0;
        let mods = Mods { ctrl: held(MK_CONTROL), shift: held(MK_SHIFT), alt: keys.0 & MK_ALT != 0, win: false };
        data.effect.set(Effect::None);
        run::ui().dispatch(self.win, event(data.clone(), Point::new(p.x as f32 / scale, p.y as f32 / scale), mods));
        if let Some(effect) = unsafe { effect.as_mut() } {
            *effect = match data.effect.get() {
                Effect::None => DROPEFFECT_NONE,
                Effect::Copy => DROPEFFECT_COPY,
                Effect::Move => DROPEFFECT_MOVE,
            };
        }
    }
}

impl IDropTarget_Impl for Target_Impl {
    fn DragEnter(&self, data: Ref<IDataObject>, keys: MODIFIERKEYS_FLAGS, at: &POINTL, effect: *mut DROPEFFECT) -> Result<()> {
        let allowed = unsafe { *effect };
        *self.data.borrow_mut() = data.as_ref().map(|d| Rc::new(Data::new(d.clone(), allowed)));
        self.DragOver(keys, at, effect)
    }

    fn DragOver(&self, keys: MODIFIERKEYS_FLAGS, at: &POINTL, effect: *mut DROPEFFECT) -> Result<()> {
        self.tell(keys, at, effect, |data, at, mods| Event::DragOver { data, at, mods });
        Ok(())
    }

    fn DragLeave(&self) -> Result<()> {
        self.data.replace(None);
        run::ui().dispatch(self.win, Event::DragLeave);
        Ok(())
    }

    fn Drop(&self, _: Ref<IDataObject>, keys: MODIFIERKEYS_FLAGS, at: &POINTL, effect: *mut DROPEFFECT) -> Result<()> {
        self.tell(keys, at, effect, |data, at, mods| Event::Drop { data, at, mods });
        self.data.replace(None);
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn clipboard_lock_failure_returns_an_error() {
        let format = wanted(CF_UNICODETEXT.0, TYMED_HGLOBAL);
        let data: IDataObject = Offered { formats: vec![(format.cfFormat, vec![])] }.into();
        assert!(unsafe { data.GetData(&format) }.is_err());
    }

    #[test]
    fn everything_offered_can_be_read_back() {
        let picture = Pixels { w: 2, h: 1, data: vec![1, 2, 3, 255, 0, 0, 0, 0] };
        let out = DataOut {
            text: Some("chữ Việt 😀".into()),
            rtf: Some("{\\rtf1 x}".into()),
            files: vec!["C:\\a b\\ảnh.png".into(), "D:\\v.mp4".into()],
            picture: Some(picture.clone()),
            note_selection: Some("note text with an attachment".into()),
        };
        let data = out.offered();
        assert!(data.has_text());
        assert!(!DataOut::default().offered().has_paste_content());
        assert!(DataOut { rtf: out.rtf.clone(), ..DataOut::default() }.offered().has_paste_content());
        assert_eq!(data.text(), out.text);
        assert_eq!(data.rtf().unwrap()[..9], *b"{\\rtf1 x}");
        assert_eq!(data.files(), out.files);
        assert_eq!(data.note_selection(), out.note_selection);
        assert_eq!(crate::gfx::decode(&data.png().unwrap(), 0).unwrap().data, picture.data);
        assert_eq!(DataOut::text("x").offered().files(), Vec::<PathBuf>::new());
        assert_eq!(dib(&picture)[40..], [1, 2, 3, 255, 255, 255, 255, 255]);
    }
}
