//! "Start with Windows" via the per-user Run key (Services/StartupRegistration.cs; no admin rights, easy to undo).
//! `name` is the entry's name: AppIdentity.Folder.

use windows::core::{w, Result, HSTRING, PCWSTR};
use windows::Win32::Foundation::ERROR_FILE_NOT_FOUND;
use windows::Win32::System::Registry::*;

const RUN_KEY: PCWSTR = w!(r"Software\Microsoft\Windows\CurrentVersion\Run");
const LEGACY_NAME: &str = "DeskNotes";

pub fn is_enabled(name: &str) -> bool {
    has_value(RUN_KEY, name)
}

/// Keeps the startup entry pointing at this exe (it may have moved, or been installed under
/// the old name) and removes the entry of the old DeskNotes name.
pub fn refresh(name: &str) -> Result<()> {
    refresh_in(RUN_KEY, name)
}

pub fn set_enabled(name: &str, enabled: bool) -> Result<()> {
    set_in(RUN_KEY, name, enabled)
}

fn refresh_in(key: PCWSTR, name: &str) -> Result<()> {
    let was_enabled = has_value(key, name) || has_value(key, LEGACY_NAME);
    let key = Key::open(key)?;
    key.delete(LEGACY_NAME)?;
    if was_enabled { key.set(name) } else { Ok(()) }
}

fn set_in(key: PCWSTR, name: &str, enabled: bool) -> Result<()> {
    let key = Key::open(key)?;
    // Either way the old DeskNotes entry goes: it would start the old app next to this one.
    key.delete(LEGACY_NAME)?;
    if enabled { key.set(name) } else { key.delete(name) }
}

fn has_value(key: PCWSTR, name: &str) -> bool {
    let mut bytes = 0u32;
    let found = unsafe { RegGetValueW(HKEY_CURRENT_USER, key, &HSTRING::from(name), RRF_RT_REG_SZ, None, None, Some(&mut bytes)) };
    found.is_ok() && bytes > 2 // more than the final zero
}

struct Key(HKEY);

impl Key {
    fn open(path: PCWSTR) -> Result<Key> {
        let mut key = HKEY::default();
        unsafe { RegCreateKeyExW(HKEY_CURRENT_USER, path, None, None, REG_OPTION_NON_VOLATILE, KEY_SET_VALUE, None, &mut key, None).ok()? };
        Ok(Key(key))
    }

    /// Writes this exe's path, in quotes.
    fn set(&self, name: &str) -> Result<()> {
        let exe = std::env::current_exe()?;
        let command: Vec<u8> = format!("\"{}\"\0", exe.display()).encode_utf16().flat_map(u16::to_le_bytes).collect();
        unsafe { RegSetValueExW(self.0, &HSTRING::from(name), None, REG_SZ, Some(&command)).ok() }
    }

    fn delete(&self, name: &str) -> Result<()> {
        match unsafe { RegDeleteValueW(self.0, &HSTRING::from(name)) } {
            ERROR_FILE_NOT_FOUND => Ok(()),
            other => other.ok(),
        }
    }
}

impl Drop for Key {
    fn drop(&mut self) {
        unsafe {
            let _ = RegCloseKey(self.0);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Against a key of its own, never the real Run key.
    #[test]
    fn entries_follow_the_exe_and_replace_the_old_name() {
        let path = HSTRING::from(format!(r"Software\OpenNotePlatformTest-{}", std::process::id()));
        let key = PCWSTR(path.as_ptr());
        refresh_in(key, "OpenNote").unwrap();
        assert!(!has_value(key, "OpenNote"), "refresh turns nothing on");
        Key::open(key).unwrap().set(LEGACY_NAME).unwrap();
        refresh_in(key, "OpenNote").unwrap();
        assert!(has_value(key, "OpenNote") && !has_value(key, LEGACY_NAME));
        let mut text = [0u16; 600];
        let mut bytes = size_of_val(&text) as u32;
        unsafe { RegGetValueW(HKEY_CURRENT_USER, key, w!("OpenNote"), RRF_RT_REG_SZ, None, Some(text.as_mut_ptr() as _), Some(&mut bytes)).ok().unwrap() };
        assert_eq!(String::from_utf16_lossy(&text[..bytes as usize / 2 - 1]), format!("\"{}\"", std::env::current_exe().unwrap().display()));
        set_in(key, "OpenNote", false).unwrap();
        set_in(key, "OpenNote", false).unwrap(); // already gone: fine
        assert!(!has_value(key, "OpenNote"));
        unsafe { RegDeleteKeyW(HKEY_CURRENT_USER, key).ok().unwrap() };
    }
}
