//! The monitors' work areas (Native/Displays.cs).

use windows::core::BOOL;
use windows::Win32::Foundation::{LPARAM, RECT};
use windows::Win32::Graphics::Gdi::*;

use crate::win32::Rect;

const MONITORINFOF_PRIMARY: u32 = 1;

unsafe extern "system" fn add(monitor: HMONITOR, _: HDC, _: *mut RECT, areas: LPARAM) -> BOOL {
    let areas = &mut *(areas.0 as *mut Vec<(bool, Rect)>);
    let mut info = MONITORINFO { cbSize: size_of::<MONITORINFO>() as u32, ..Default::default() };
    if GetMonitorInfoW(monitor, &mut info).as_bool() {
        areas.push((info.dwFlags & MONITORINFOF_PRIMARY != 0, info.rcWork.into()));
    }
    true.into()
}

/// Work areas (screen minus taskbar) of all monitors, primary first, in physical pixels (the process must be per-monitor DPI aware).
pub fn work_areas() -> Vec<Rect> {
    let mut areas: Vec<(bool, Rect)> = Vec::new();
    unsafe {
        let _ = EnumDisplayMonitors(None, None, Some(add), LPARAM(&mut areas as *mut _ as isize));
    }
    areas.sort_by_key(|(primary, _)| !primary); // stable: the others keep Windows' order
    areas.into_iter().map(|(_, r)| r).collect()
}

#[cfg(test)]
mod tests {
    #[test]
    fn the_primary_monitor_comes_first() {
        let areas = super::work_areas();
        assert!(!areas.is_empty() && areas.iter().all(|r| r.width > 0 && r.height > 0));
        // The primary monitor holds the point 0,0 (a taskbar may cover the point itself).
        assert!(areas[0].x >= 0 && areas[0].y >= 0 && areas[0].x < 200 && areas[0].y < 200);
    }
}
