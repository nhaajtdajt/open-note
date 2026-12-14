//! Windows' own dialogs. Each runs its own message loop until the user answers, so messages for our
//! windows arrive meanwhile: the caller must not hold app state (see "State and events" in DESIGN.md).
//! Call them on the UI thread, which has COM.

use std::path::PathBuf;

use windows::core::{Interface, Result, HSTRING, PCWSTR};
use windows::Win32::Foundation::HWND;
use windows::Win32::System::Com::{CoCreateInstance, CLSCTX_INPROC_SERVER};
use windows::Win32::UI::Shell::Common::COMDLG_FILTERSPEC;
use windows::Win32::UI::Shell::*;
use windows::Win32::UI::WindowsAndMessaging::*;

use crate::win32::take_string;

/// A line of the file type list: its name and patterns ("*.mp4;*.mov").
pub type Filter<'a> = (&'a str, &'a str);

/// Picks existing files; empty when cancelled.
pub fn open_files(owner: Option<HWND>, filters: &[Filter], many: bool) -> Vec<PathBuf> {
    let ask = || -> Result<Vec<PathBuf>> {
        unsafe {
            let dialog: IFileOpenDialog = CoCreateInstance(&FileOpenDialog, None, CLSCTX_INPROC_SERVER)?;
            set_up(&dialog, filters, FOS_FILEMUSTEXIST | FOS_PATHMUSTEXIST | if many { FOS_ALLOWMULTISELECT } else { Default::default() })?;
            dialog.Show(owner)?;
            let items = dialog.GetResults()?;
            (0..items.GetCount()?).map(|i| path(&items.GetItemAt(i)?)).collect()
        }
    };
    ask().unwrap_or_default()
}

/// Asks where to save (and whether to replace an existing file): the path and which filter was
/// chosen (0 = the first); None when cancelled. A name without one of the known extensions gets the filter's.
pub fn save_file(owner: Option<HWND>, filters: &[Filter], file_name: &str) -> Option<(PathBuf, usize)> {
    let ask = || -> Result<(PathBuf, usize)> {
        unsafe {
            let dialog: IFileSaveDialog = CoCreateInstance(&FileSaveDialog, None, CLSCTX_INPROC_SERVER)?;
            set_up(&dialog, filters, FOS_OVERWRITEPROMPT | FOS_PATHMUSTEXIST)?;
            dialog.SetFileName(&HSTRING::from(file_name))?;
            let extension = filters.first().and_then(|(_, p)| p.split(';').next()).unwrap_or("").trim_start_matches("*.");
            dialog.SetDefaultExtension(&HSTRING::from(extension))?; // follows the chosen filter from here on
            dialog.Show(owner)?;
            Ok((path(&dialog.GetResult()?)?, dialog.GetFileTypeIndex()?.saturating_sub(1) as usize))
        }
    };
    ask().ok()
}

unsafe fn set_up(dialog: &impl Interface, filters: &[Filter], options: FILEOPENDIALOGOPTIONS) -> Result<()> {
    let dialog: IFileDialog = dialog.cast()?;
    let texts: Vec<(HSTRING, HSTRING)> = filters.iter().map(|(name, types)| (HSTRING::from(*name), HSTRING::from(*types))).collect();
    let specs: Vec<COMDLG_FILTERSPEC> =
        texts.iter().map(|(name, types)| COMDLG_FILTERSPEC { pszName: PCWSTR(name.as_ptr()), pszSpec: PCWSTR(types.as_ptr()) }).collect();
    if !specs.is_empty() {
        dialog.SetFileTypes(&specs)?;
    }
    dialog.SetOptions(dialog.GetOptions()? | FOS_FORCEFILESYSTEM | options)
}

unsafe fn path(item: &IShellItem) -> Result<PathBuf> {
    Ok(PathBuf::from(take_string(item.GetDisplayName(SIGDN_FILESYSPATH)?)))
}

/// A message with an OK button and the error sign.
pub fn show_error(owner: Option<HWND>, title: &str, text: &str) {
    unsafe { MessageBoxW(owner, &HSTRING::from(text), &HSTRING::from(title), MB_OK | MB_ICONERROR) };
}

/// A yes/no question with the warning sign; No is the default button.
pub fn ask_yes_no(owner: Option<HWND>, title: &str, text: &str) -> bool {
    let answer = unsafe { MessageBoxW(owner, &HSTRING::from(text), &HSTRING::from(title), MB_YESNO | MB_ICONWARNING | MB_DEFBUTTON2) };
    answer == IDYES
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Everything up to showing them (a dialog on the desktop would be in the way).
    #[test]
    fn the_dialogs_take_their_filters() {
        let _com = crate::win32::Com::new();
        unsafe {
            let dialog: IFileSaveDialog = CoCreateInstance(&FileSaveDialog, None, CLSCTX_INPROC_SERVER).unwrap();
            set_up(&dialog, &[("Ghi chú (*.onote)", "*.onote"), ("Text (*.txt)", "*.txt")], FOS_OVERWRITEPROMPT).unwrap();
            assert!(dialog.GetOptions().unwrap().contains(FOS_OVERWRITEPROMPT | FOS_FORCEFILESYSTEM));
            dialog.SetFileTypeIndex(2).unwrap();
            assert_eq!(dialog.GetFileTypeIndex().unwrap(), 2);
        }
    }
}
