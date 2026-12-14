//! Window helpers (Native/Win32.cs), and what the other modules share: COM and hidden windows.

use std::path::PathBuf;
use std::rc::Rc;
use std::sync::Once;

use windows::core::{w, GUID, HSTRING, PCWSTR, PWSTR};
use windows::Win32::Foundation::*;
use windows::Win32::System::Com::*;
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::Shell::{SHGetKnownFolderPath, KF_FLAG_DEFAULT};
use windows::Win32::UI::WindowsAndMessaging::*;

/// A rectangle in physical pixels (= Core's PixelRect).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Rect {
    pub x: i32,
    pub y: i32,
    pub width: i32,
    pub height: i32,
}

impl From<RECT> for Rect {
    fn from(r: RECT) -> Self {
        Rect { x: r.left, y: r.top, width: r.right - r.left, height: r.bottom - r.top }
    }
}

const STAY: SET_WINDOW_POS_FLAGS = SET_WINDOW_POS_FLAGS(SWP_NOMOVE.0 | SWP_NOSIZE.0 | SWP_NOACTIVATE.0);

fn change_ex_style(hwnd: HWND, add: WINDOW_EX_STYLE) {
    unsafe {
        let ex = GetWindowLongPtrW(hwnd, GWL_EXSTYLE);
        SetWindowLongPtrW(hwnd, GWL_EXSTYLE, (ex | add.0 as isize) & !(WS_EX_APPWINDOW.0 as isize));
    }
}

/// Hides a window from Alt+Tab and the taskbar (tool window, never an app window) and
/// removes maximize/minimize so Win+Up or snapping can't blow a note up to full screen.
pub fn make_note_window(hwnd: HWND) {
    change_ex_style(hwnd, WS_EX_TOOLWINDOW);
    unsafe {
        let style = GetWindowLongPtrW(hwnd, GWL_STYLE) & !((WS_MAXIMIZEBOX.0 | WS_MINIMIZEBOX.0) as isize);
        SetWindowLongPtrW(hwnd, GWL_STYLE, style);
        let _ = SetWindowPos(hwnd, None, 0, 0, 0, 0, STAY | SWP_NOZORDER | SWP_FRAMECHANGED);
    }
}

/// An overlay the mouse passes straight through and that never takes focus: not in Alt+Tab,
/// not on the taskbar, and invisible to clicks.
pub fn make_overlay_window(hwnd: HWND) {
    change_ex_style(hwnd, WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE | WS_EX_TRANSPARENT);
    unsafe {
        let _ = SetWindowPos(hwnd, None, 0, 0, 0, 0, STAY | SWP_NOZORDER | SWP_FRAMECHANGED);
    }
}

/// Moves a window and puts it right behind `behind`; `size` None keeps its size.
pub fn move_behind(hwnd: HWND, behind: HWND, x: i32, y: i32, size: Option<(i32, i32)>) {
    let (width, height) = size.unwrap_or_default();
    let flags = if size.is_none() { SWP_NOACTIVATE | SWP_NOSIZE } else { SWP_NOACTIVATE };
    unsafe {
        let _ = SetWindowPos(hwnd, Some(behind), x, y, width, height, flags);
    }
}

/// Raises a non-topmost window to the top of the normal band without activating it.
/// (HWND_NOTOPMOST alone does nothing for a window that is already non-topmost.)
pub fn raise_to_top(hwnd: HWND) {
    unsafe {
        let _ = SetWindowPos(hwnd, Some(HWND_TOPMOST), 0, 0, 0, 0, STAY);
        let _ = SetWindowPos(hwnd, Some(HWND_NOTOPMOST), 0, 0, 0, 0, STAY);
    }
}

/// The next window down the stack.
pub fn window_below(hwnd: HWND) -> Option<HWND> {
    unsafe { GetWindow(hwnd, GW_HWNDNEXT).ok() }
}

pub fn get_bounds(hwnd: HWND) -> Option<Rect> {
    let mut r = RECT::default();
    unsafe { GetWindowRect(hwnd, &mut r).ok().map(|_| r.into()) }
}

pub fn set_bounds(hwnd: HWND, r: Rect, move_only: bool) {
    let flags = SWP_NOZORDER | SWP_NOACTIVATE | if move_only { SWP_NOSIZE } else { Default::default() };
    unsafe {
        let _ = SetWindowPos(hwnd, None, r.x, r.y, r.width, r.height, flags);
    }
}

pub fn cursor_position() -> (i32, i32) {
    let mut p = POINT::default();
    unsafe {
        let _ = GetCursorPos(&mut p);
    }
    (p.x, p.y)
}

// ---------- Shared by the other modules ----------

/// COM for the current thread while it lives. On a thread that already has COM (the UI thread) it
/// only adds a reference, whatever the apartment.
pub struct Com(bool);

impl Com {
    pub fn new() -> Com {
        Com(unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED | COINIT_DISABLE_OLE1DDE) }.is_ok())
    }
}

impl Default for Com {
    fn default() -> Self {
        Com::new()
    }
}

impl Drop for Com {
    fn drop(&mut self) {
        if self.0 {
            unsafe { CoUninitialize() }
        }
    }
}

/// Takes a string COM allocated, and frees it.
pub(crate) fn take_string(s: PWSTR) -> String {
    if s.is_null() {
        return String::new();
    }
    unsafe {
        let text = String::from_utf16_lossy(s.as_wide());
        CoTaskMemFree(Some(s.0 as _));
        text
    }
}

pub(crate) fn known_folder(id: &GUID) -> Option<PathBuf> {
    unsafe { SHGetKnownFolderPath(id, KF_FLAG_DEFAULT, None) }.ok().map(|p| PathBuf::from(take_string(p)))
}

type Handler = Rc<dyn Fn(HWND, u32, WPARAM, LPARAM) -> Option<LRESULT>>;

/// A window nobody sees that gets messages. Lives and dies on the thread that made it.
pub(crate) struct HiddenWindow {
    pub hwnd: HWND,
    handler: *mut Handler,
}

impl HiddenWindow {
    /// `parent` is HWND_MESSAGE for a message-only window; a top-level one also gets what Windows
    /// sends to every window (TaskbarCreated, the end of the session).
    pub fn new(
        title: &str,
        parent: Option<HWND>,
        handler: impl Fn(HWND, u32, WPARAM, LPARAM) -> Option<LRESULT> + 'static,
    ) -> windows::core::Result<HiddenWindow> {
        const CLASS: PCWSTR = w!("OpenNoteHidden");
        static REGISTER: Once = Once::new();
        unsafe {
            let module = GetModuleHandleW(None)?;
            REGISTER.call_once(|| {
                RegisterClassW(&WNDCLASSW {
                    lpfnWndProc: Some(window_proc),
                    hInstance: module.into(),
                    lpszClassName: CLASS,
                    ..Default::default()
                });
            });
            let hwnd = CreateWindowExW(
                Default::default(), CLASS, &HSTRING::from(title), WS_POPUP, 0, 0, 0, 0, parent, None, Some(module.into()), None,
            )?;
            let handler: Handler = Rc::new(handler);
            let handler = Box::into_raw(Box::new(handler));
            SetWindowLongPtrW(hwnd, GWLP_USERDATA, handler as isize);
            Ok(HiddenWindow { hwnd, handler })
        }
    }
}

impl Drop for HiddenWindow {
    fn drop(&mut self) {
        unsafe {
            SetWindowLongPtrW(self.hwnd, GWLP_USERDATA, 0);
            let _ = DestroyWindow(self.hwnd);
            drop(Box::from_raw(self.handler));
        }
    }
}

unsafe extern "system" fn window_proc(hwnd: HWND, msg: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    let handler = GetWindowLongPtrW(hwnd, GWLP_USERDATA) as *const Handler;
    // Held by a reference of its own: the callback may drop the window it belongs to.
    let handler = (!handler.is_null()).then(|| (*handler).clone());
    handler.and_then(|h| h(hwnd, msg, w, l)).unwrap_or_else(|| DefWindowProcW(hwnd, msg, w, l))
}

#[cfg(test)]
pub(crate) fn pump_until(mut done: impl FnMut() -> bool, limit: std::time::Duration) -> bool {
    let start = std::time::Instant::now();
    loop {
        let mut msg = MSG::default();
        while unsafe { PeekMessageW(&mut msg, None, 0, 0, PM_REMOVE) }.as_bool() {
            unsafe {
                DispatchMessageW(&msg);
            }
        }
        if done() {
            return true;
        }
        if start.elapsed() > limit {
            return false;
        }
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
}

#[cfg(test)]
pub(crate) fn temp_dir(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("opennote-platform-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn note_windows_leave_alt_tab_and_cannot_be_maximized() {
        let w = HiddenWindow::new("t", None, |_, _, _, _| None).unwrap();
        unsafe {
            SetWindowLongPtrW(w.hwnd, GWL_EXSTYLE, WS_EX_APPWINDOW.0 as isize);
            SetWindowLongPtrW(w.hwnd, GWL_STYLE, (WS_POPUP | WS_MAXIMIZEBOX | WS_MINIMIZEBOX).0 as isize);
        }
        make_note_window(w.hwnd);
        let (ex, style) = unsafe { (GetWindowLongPtrW(w.hwnd, GWL_EXSTYLE) as u32, GetWindowLongPtrW(w.hwnd, GWL_STYLE) as u32) };
        assert_eq!(ex & (WS_EX_TOOLWINDOW | WS_EX_APPWINDOW).0, WS_EX_TOOLWINDOW.0);
        assert_eq!(style & (WS_MAXIMIZEBOX | WS_MINIMIZEBOX).0, 0);
        make_overlay_window(w.hwnd);
        let ex = unsafe { GetWindowLongPtrW(w.hwnd, GWL_EXSTYLE) as u32 };
        assert_ne!(ex & WS_EX_TRANSPARENT.0, 0);
        let r = Rect { x: 10, y: 20, width: 300, height: 200 };
        set_bounds(w.hwnd, r, false);
        assert_eq!(get_bounds(w.hwnd), Some(r));
        set_bounds(w.hwnd, Rect { x: 5, width: 1, height: 1, ..r }, true);
        assert_eq!(get_bounds(w.hwnd), Some(Rect { x: 5, ..r }));
    }
}
