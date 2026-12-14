//! Whether the app runs as a Microsoft Store (MSIX) package (Native/Packaging.cs). Packaged apps
//! start with Windows through the package's StartupTask instead of the Run registry key, and their
//! app-data writes are redirected into the package's own folder.

use std::path::{Path, PathBuf};
use std::sync::OnceLock;

use windows::core::PWSTR;
use windows::Win32::Foundation::ERROR_INSUFFICIENT_BUFFER;
use windows::Win32::Storage::Packaging::Appx::GetCurrentPackageFamilyName;
use windows::Win32::UI::Shell::FOLDERID_LocalAppData;

use crate::win32::known_folder;

fn family_name() -> Option<&'static str> {
    static NAME: OnceLock<Option<String>> = OnceLock::new();
    NAME.get_or_init(|| unsafe {
        let mut length = 0;
        if GetCurrentPackageFamilyName(&mut length, None) != ERROR_INSUFFICIENT_BUFFER {
            return None; // APPMODEL_ERROR_NO_PACKAGE: a normal (unpackaged) app
        }
        let mut name = vec![0u16; length as usize];
        GetCurrentPackageFamilyName(&mut length, Some(PWSTR(name.as_mut_ptr()))).ok().ok()?;
        Some(String::from_utf16_lossy(&name).trim_end_matches('\0').to_string())
    })
    .as_deref()
}

pub fn is_packaged() -> bool {
    family_name().is_some()
}

/// %LOCALAPPDATA%.
pub fn local_app_data() -> PathBuf {
    known_folder(&FOLDERID_LocalAppData).unwrap_or_default()
}

/// Where data written to %LOCALAPPDATA%\`folder` really lives, for opening it in Explorer
/// (Explorer doesn't see the package's redirection).
pub fn real_local_app_data_path(folder: &str) -> PathBuf {
    real_path(&local_app_data(), family_name(), folder)
}

fn real_path(local: &Path, family: Option<&str>, folder: &str) -> PathBuf {
    match family {
        Some(family) => local.join("Packages").join(family).join("LocalCache").join("Local").join(folder),
        None => local.join(folder),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn paths() {
        assert!(!is_packaged());
        let local = Path::new(r"C:\L");
        assert_eq!(real_path(local, None, "OpenNote"), Path::new(r"C:\L\OpenNote"));
        assert_eq!(real_path(local, Some("A_b"), "OpenNote"), Path::new(r"C:\L\Packages\A_b\LocalCache\Local\OpenNote"));
        assert!(local_app_data().is_absolute());
    }
}
