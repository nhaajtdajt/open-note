//! The notification-area icon via Shell_NotifyIcon (Native/TrayIcon.cs). Re-adds itself when Explorer restarts.

use windows::core::{w, Result, HSTRING};
use windows::Win32::Foundation::{HWND, LRESULT};
use windows::Win32::UI::Shell::*;
use windows::Win32::UI::WindowsAndMessaging::*;

use crate::win32::HiddenWindow;

const WM_APP_TRAY: u32 = WM_APP + 1;

pub struct TrayIcon {
    window: HiddenWindow,
    icon: HICON,
    tip: String,
}

impl TrayIcon {
    /// The exe's own icon. The clicks run on this thread, from its message loop.
    pub fn new(tip: &str, left_click: impl Fn() + 'static, right_click: impl Fn() + 'static) -> Result<TrayIcon> {
        let mut icon = HICON::default();
        let exe = HSTRING::from(std::env::current_exe()?.as_path());
        unsafe { ExtractIconExW(&exe, 0, None, Some(&mut icon), 1) };

        let taskbar_created = unsafe { RegisterWindowMessageW(w!("TaskbarCreated")) };
        let text = tip.to_string();
        let window = HiddenWindow::new("OpenNoteTray", None, move |hwnd, msg, _, l| {
            if msg == WM_APP_TRAY {
                match l.0 as u32 & 0xFFFF {
                    WM_LBUTTONUP => left_click(),
                    WM_RBUTTONUP | WM_CONTEXTMENU => right_click(),
                    _ => {}
                }
                return Some(LRESULT(0));
            }
            if msg == taskbar_created {
                add(hwnd, icon, &text); // Explorer restarted and lost our icon
            }
            None
        })?;
        add(window.hwnd, icon, tip);
        Ok(TrayIcon { window, icon, tip: tip.to_string() })
    }

    /// The tray's hidden window, used to take foreground before showing a menu.
    pub fn hwnd(&self) -> HWND {
        self.window.hwnd
    }

    pub fn show_warning(&self, title: &str, text: &str) {
        self.show_balloon(title, text, NIIF_WARNING);
    }

    pub fn show_info(&self, title: &str, text: &str) {
        self.show_balloon(title, text, NIIF_INFO);
    }

    fn show_balloon(&self, title: &str, text: &str, icon: NOTIFY_ICON_INFOTIP_FLAGS) {
        let mut d = data(self.window.hwnd, self.icon, &self.tip, NIF_INFO);
        copy(&mut d.szInfoTitle, title);
        copy(&mut d.szInfo, text);
        d.dwInfoFlags = icon;
        unsafe {
            let _ = Shell_NotifyIconW(NIM_MODIFY, &d);
        }
    }
}

impl Drop for TrayIcon {
    fn drop(&mut self) {
        unsafe {
            let _ = Shell_NotifyIconW(NIM_DELETE, &data(self.window.hwnd, self.icon, "", Default::default()));
            if !self.icon.is_invalid() {
                let _ = DestroyIcon(self.icon);
            }
        }
    }
}

fn add(hwnd: HWND, icon: HICON, tip: &str) {
    unsafe {
        let _ = Shell_NotifyIconW(NIM_ADD, &data(hwnd, icon, tip, NIF_MESSAGE | NIF_ICON | NIF_TIP));
    }
}

fn data(hwnd: HWND, icon: HICON, tip: &str, flags: NOTIFY_ICON_DATA_FLAGS) -> NOTIFYICONDATAW {
    let mut d = NOTIFYICONDATAW {
        cbSize: size_of::<NOTIFYICONDATAW>() as u32,
        hWnd: hwnd,
        uID: 1,
        uFlags: flags,
        uCallbackMessage: WM_APP_TRAY,
        hIcon: icon,
        ..Default::default()
    };
    copy(&mut d.szTip, tip);
    d
}

/// Text into a fixed field with a final zero; what doesn't fit ends in "…".
fn copy(field: &mut [u16], text: &str) {
    let max = field.len() - 1;
    let mut units: Vec<u16> = text.encode_utf16().collect();
    if units.len() > max {
        units.truncate(max - 1);
        units.push('…' as u16);
    }
    field[..units.len()].copy_from_slice(&units);
    field[units.len()..].fill(0);
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{cell::Cell, rc::Rc, time::Duration};
    use windows::Win32::Foundation::{LPARAM, WPARAM};

    #[test]
    fn long_texts_end_in_an_ellipsis() {
        let mut field = [1u16; 8];
        copy(&mut field, "abcdefg");
        assert_eq!(String::from_utf16_lossy(&field), "abcdefg\0");
        copy(&mut field, "abcdefgh");
        assert_eq!(String::from_utf16_lossy(&field), "abcdef…\0");
        copy(&mut field, "é");
        assert_eq!(String::from_utf16_lossy(&field).trim_end_matches('\0'), "é");
    }

    /// Shows an icon for a moment (no balloon), so it only runs when asked for: `cargo test -- --ignored tray`.
    #[test]
    #[ignore]
    fn tray_clicks_arrive_and_the_icon_comes_back() {
        let clicks = Rc::new(Cell::new((0, 0)));
        let (l, r) = (clicks.clone(), clicks.clone());
        let tray = TrayIcon::new("Open Note test", move || l.set((l.get().0 + 1, l.get().1)), move || r.set((r.get().0, r.get().1 + 1))).unwrap();
        let there = || unsafe {
            let id = NOTIFYICONIDENTIFIER { cbSize: size_of::<NOTIFYICONIDENTIFIER>() as u32, hWnd: tray.hwnd(), uID: 1, ..Default::default() };
            Shell_NotifyIconGetRect(&id).is_ok()
        };
        assert!(there());
        unsafe {
            for button in [WM_LBUTTONUP, WM_RBUTTONUP, WM_MOUSEMOVE] {
                PostMessageW(Some(tray.hwnd()), WM_APP_TRAY, WPARAM(1), LPARAM(button as isize)).unwrap();
            }
            // Lose the icon as a restarting Explorer does, then say it is back.
            let _ = Shell_NotifyIconW(NIM_DELETE, &data(tray.hwnd(), tray.icon, "", Default::default()));
            assert!(!there());
            PostMessageW(Some(tray.hwnd()), RegisterWindowMessageW(w!("TaskbarCreated")), WPARAM(0), LPARAM(0)).unwrap();
        }
        crate::win32::pump_until(|| false, Duration::from_millis(50));
        assert_eq!(clicks.get(), (1, 1));
        assert!(there());
    }
}
