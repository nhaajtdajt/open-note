//! The "Open Note" entry in the Start menu (Services/StartMenuShortcut.cs), so the app can be found
//! by typing its name. The installer makes the same shortcut; this covers a copy that was just
//! unzipped. A Store package gets its entry from the package itself.

use std::path::{Path, PathBuf};

use windows::core::{Interface, Result, HSTRING};
use windows::Win32::System::Com::{CoCreateInstance, IPersistFile, CLSCTX_INPROC_SERVER};
use windows::Win32::UI::Shell::{FOLDERID_Programs, IShellLinkW, ShellLink};

use crate::win32::{known_folder, Com};

pub fn path() -> PathBuf {
    known_folder(&FOLDERID_Programs).unwrap_or_default().join("Open Note.lnk")
}

pub fn exists() -> bool {
    path().exists()
}

/// Creates the shortcut, or points an existing one at this exe. False if it couldn't be written.
pub fn write() -> bool {
    write_to(&path()).is_ok()
}

fn write_to(path: &Path) -> Result<()> {
    let _com = Com::new();
    let exe = std::env::current_exe()?;
    unsafe {
        let link: IShellLinkW = CoCreateInstance(&ShellLink, None, CLSCTX_INPROC_SERVER)?;
        link.SetPath(&HSTRING::from(exe.as_path()))?;
        link.SetWorkingDirectory(&HSTRING::from(exe.parent().unwrap_or(Path::new(""))))?;
        link.SetDescription(&HSTRING::from("Open Note: sticky notes for your desktop"))?;
        link.SetIconLocation(&HSTRING::from(exe.as_path()), 0)?;
        link.cast::<IPersistFile>()?.Save(&HSTRING::from(path), true)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use windows::Win32::System::Com::STGM_READ;

    #[test]
    fn the_shortcut_points_at_this_exe() {
        let dir = crate::win32::temp_dir("lnk");
        let file = dir.join("Thử.lnk");
        write_to(&file).unwrap();
        let _com = Com::new();
        unsafe {
            let link: IShellLinkW = CoCreateInstance(&ShellLink, None, CLSCTX_INPROC_SERVER).unwrap();
            link.cast::<IPersistFile>().unwrap().Load(&HSTRING::from(file.as_path()), STGM_READ).unwrap();
            let mut target = [0u16; 600];
            link.GetPath(&mut target, std::ptr::null_mut(), 0).unwrap();
            let target = String::from_utf16_lossy(&target);
            assert_eq!(Path::new(target.trim_end_matches('\0')), std::env::current_exe().unwrap());
        }
        std::fs::remove_dir_all(dir).unwrap();
    }
}
