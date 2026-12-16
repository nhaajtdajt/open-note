//! The few Windows functions the .NET runtime itself calls for what Core does (the app runs with
//! `UseNls`, so comparing text is Windows' own work), declared here so this crate needs nothing else.

use crate::json::JsonError;
use std::ffi::c_void;
use std::fmt;
use std::fs;
use std::io::{self, Read, Write};
use std::os::windows::ffi::OsStrExt;
use std::os::windows::fs::OpenOptionsExt;
use std::path::{Component, Path, Prefix};
use std::ptr::null;

#[repr(C)]
#[derive(Default, Clone, Copy)]
pub(crate) struct SystemTime {
    pub year: u16,
    pub month: u16,
    pub day_of_week: u16,
    pub day: u16,
    pub hour: u16,
    pub minute: u16,
    pub second: u16,
    pub ms: u16,
}

#[link(name = "kernel32")]
extern "system" {
    fn FindNLSStringEx(
        locale: *const u16,
        flags: u32,
        source: *const u16,
        source_len: i32,
        value: *const u16,
        value_len: i32,
        found_len: *mut i32,
        version: *const c_void,
        reserved: *const c_void,
        sort: isize,
    ) -> i32;
    fn CompareStringEx(
        locale: *const u16,
        flags: u32,
        a: *const u16,
        a_len: i32,
        b: *const u16,
        b_len: i32,
        version: *const c_void,
        reserved: *const c_void,
        param: isize,
    ) -> i32;
    fn LCMapStringEx(
        locale: *const u16,
        flags: u32,
        source: *const u16,
        source_len: i32,
        dest: *mut u16,
        dest_len: i32,
        version: *const c_void,
        reserved: *const c_void,
        sort: isize,
    ) -> i32;
    fn GetUserDefaultLocaleName(buffer: *mut u16, len: i32) -> i32;
    fn GetUserPreferredUILanguages(flags: u32, count: *mut u32, buffer: *mut u16, len: *mut u32) -> i32;
    fn SystemTimeToTzSpecificLocalTimeEx(zone: *const c_void, utc: *const SystemTime, local: *mut SystemTime) -> i32;
    fn TzSpecificLocalTimeToSystemTimeEx(zone: *const c_void, local: *const SystemTime, utc: *mut SystemTime) -> i32;
    fn ReplaceFileW(
        replaced: *const u16,
        replacement: *const u16,
        backup: *const u16,
        flags: u32,
        exclude: *const c_void,
        reserved: *const c_void,
    ) -> i32;
    fn MoveFileExW(source: *const u16, destination: *const u16, flags: u32) -> i32;
}

#[link(name = "ole32")]
extern "system" {
    fn CoCreateGuid(guid: *mut [u8; 16]) -> i32;
}

const INVARIANT: *const u16 = &0;
const USER_DEFAULT: *const u16 = null();
const LINGUISTIC_CASING: u32 = 0x0800_0000;
const IGNORE_CASE_AND_ACCENTS: u32 = LINGUISTIC_CASING | 0x1 | 0x2; // NORM_IGNORECASE | NORM_IGNORENONSPACE

fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().collect()
}

/// `CompareInfo.IndexOf(text, word, IgnoreCase | IgnoreNonSpace) >= 0` in the invariant culture.
pub(crate) fn contains_ignoring_case_and_accents(text: &str, word: &str) -> bool {
    const FIND_FROMSTART: u32 = 0x0040_0000;
    find(INVARIANT, FIND_FROMSTART | IGNORE_CASE_AND_ACCENTS, text, word)
}

/// C#'s `text.StartsWith(prefix)`: compares as the user's language does, not character by character.
pub(crate) fn starts_with_in_user_culture(text: &str, prefix: &str) -> bool {
    const FIND_STARTSWITH: u32 = 0x0010_0000;
    find(USER_DEFAULT, FIND_STARTSWITH | LINGUISTIC_CASING, text, prefix)
}

fn find(locale: *const u16, flags: u32, text: &str, value: &str) -> bool {
    let (text, value) = (wide(text), wide(value));
    let (text_len, value_len) = (text.len() as i32, value.len() as i32);
    // SAFETY: both buffers live through the call and are passed with their lengths.
    unsafe {
        FindNLSStringEx(locale, flags, text.as_ptr(), text_len, value.as_ptr(), value_len, std::ptr::null_mut(), null(), null(), 0) >= 0
    }
}

/// `string.Compare(a, b, InvariantCulture, IgnoreCase | IgnoreNonSpace) == 0`.
pub(crate) fn equal_ignoring_case_and_accents(a: &str, b: &str) -> bool {
    const CSTR_EQUAL: i32 = 2;
    let (a, b) = (wide(a), wide(b));
    let (a_len, b_len) = (a.len() as i32, b.len() as i32);
    // SAFETY: as in `find`.
    unsafe { CompareStringEx(INVARIANT, IGNORE_CASE_AND_ACCENTS, a.as_ptr(), a_len, b.as_ptr(), b_len, null(), null(), 0) == CSTR_EQUAL }
}

/// `string.ToLowerInvariant()`.
pub(crate) fn to_lower_invariant(s: &str) -> String {
    const LCMAP_LOWERCASE: u32 = 0x100;
    if s.is_ascii() {
        return s.to_ascii_lowercase();
    }
    let source = wide(s);
    let len = source.len() as i32;
    let mut out = vec![0; source.len()]; // this mapping never changes the length
                                         // SAFETY: both buffers are `len` long and live through the call.
    let n = unsafe { LCMapStringEx(INVARIANT, LCMAP_LOWERCASE, source.as_ptr(), len, out.as_mut_ptr(), len, null(), null(), 0) };
    if n > 0 {
        String::from_utf16_lossy(&out[..n as usize])
    } else {
        s.to_owned()
    }
}

/// Two-letter code of Windows' display language (`CultureInfo.CurrentUICulture`).
pub(crate) fn display_language() -> String {
    const MUI_LANGUAGE_NAME: u32 = 0x8;
    let (mut count, mut len, mut buffer) = (0, 512, [0; 512]);
    // SAFETY: `len` is the size of `buffer`.
    let ok = unsafe { GetUserPreferredUILanguages(MUI_LANGUAGE_NAME, &mut count, buffer.as_mut_ptr(), &mut len) };
    if ok != 0 && count > 0 {
        language_code(&buffer)
    } else {
        format_language()
    }
}

/// Two-letter code of the region's format language (`CultureInfo.CurrentCulture`).
pub(crate) fn format_language() -> String {
    let mut buffer = [0; 85]; // LOCALE_NAME_MAX_LENGTH
                              // SAFETY: the length passed is the buffer's.
    unsafe { GetUserDefaultLocaleName(buffer.as_mut_ptr(), buffer.len() as i32) };
    language_code(&buffer)
}

/// "vi" of "vi-VN".
fn language_code(name: &[u16]) -> String {
    let end = name.iter().position(|&c| c == 0 || c == b'-' as u16).unwrap_or(name.len());
    String::from_utf16_lossy(&name[..end])
}

/// UTC to this PC's local time, with the daylight rules of that year; None outside the years Windows handles.
pub(crate) fn utc_to_local(utc: &SystemTime) -> Option<SystemTime> {
    let mut local = SystemTime::default();
    // SAFETY: plain structs; a null zone means the PC's own.
    (unsafe { SystemTimeToTzSpecificLocalTimeEx(null(), utc, &mut local) } != 0).then_some(local)
}

pub(crate) fn local_to_utc(local: &SystemTime) -> Option<SystemTime> {
    let mut utc = SystemTime::default();
    // SAFETY: as above.
    (unsafe { TzSpecificLocalTimeToSystemTimeEx(null(), local, &mut utc) } != 0).then_some(utc)
}

/// The bytes of a new random GUID, as Windows lays them out.
pub(crate) fn new_guid() -> [u8; 16] {
    let mut bytes = [0; 16];
    // SAFETY: a GUID is 16 bytes.
    let result = unsafe { CoCreateGuid(&mut bytes) };
    assert!(result == 0, "CoCreateGuid failed: {result:#x}");
    bytes
}

/// `File.ReadAllBytes`: fails while another program is writing the file.
pub(crate) fn read_file(path: &Path) -> Result<Vec<u8>, FileError> {
    const FILE_SHARE_READ: u32 = 1;
    let read = || {
        let mut bytes = vec![];
        fs::OpenOptions::new().read(true).share_mode(FILE_SHARE_READ).open(path)?.read_to_end(&mut bytes)?;
        Ok(bytes)
    };
    read().map_err(|e| FileError::new(&e, path))
}

/// Writes a file nobody else can open meanwhile, and waits until it is really on the disk.
pub(crate) fn write_to_disk(path: &Path, bytes: &[u8]) -> Result<(), FileError> {
    let write = || {
        let mut file = fs::OpenOptions::new().write(true).create(true).truncate(true).share_mode(0).open(path)?;
        file.write_all(bytes)?;
        file.sync_all()
    };
    write().map_err(|e| FileError::new(&e, path))
}

pub(crate) fn create_directory(path: &Path) -> Result<(), FileError> {
    fs::create_dir_all(path).map_err(|e| FileError::new(&e, path))
}

/// `File.Move(source, destination, overwrite: true)`.
pub(crate) fn move_file(source: &Path, destination: &Path) -> Result<(), FileError> {
    fs::rename(source, destination).map_err(|e| FileError::without_path(&e))
}

pub(crate) fn move_new_file(source: &Path, destination: &Path) -> Result<(), FileError> {
    const MOVEFILE_WRITE_THROUGH: u32 = 0x8;
    let (source, destination) = (swap_path(source)?, swap_path(destination)?);
    if unsafe { MoveFileExW(source.as_ptr(), destination.as_ptr(), MOVEFILE_WRITE_THROUGH) } != 0 {
        Ok(())
    } else {
        Err(FileError::without_path(&io::Error::last_os_error()))
    }
}

/// `File.Replace(source, destination, backup, ignoreMetadataErrors: true)`.
pub(crate) fn replace_file(source: &Path, destination: &Path, backup: &Path) -> Result<(), FileError> {
    const REPLACEFILE_IGNORE_MERGE_ERRORS: u32 = 0x2;
    let (source, destination, backup) = (swap_path(source)?, swap_path(destination)?, swap_path(backup)?);
    // SAFETY: three null-terminated paths that live through the call.
    let ok =
        unsafe { ReplaceFileW(destination.as_ptr(), source.as_ptr(), backup.as_ptr(), REPLACEFILE_IGNORE_MERGE_ERRORS, null(), null()) };
    if ok != 0 {
        Ok(())
    } else {
        Err(FileError::without_path(&io::Error::last_os_error()))
    }
}

fn swap_path(path: &Path) -> Result<Vec<u16>, FileError> {
    let absolute = std::path::absolute(path).map_err(|e| FileError::new(&e, path))?;
    let mut wide: Vec<_> = absolute.as_os_str().encode_wide().chain([0]).collect();
    if wide.len() > 260 {
        let prefix = match absolute.components().next() {
            Some(Component::Prefix(p)) => p.kind(),
            _ => return Ok(wide),
        };
        // Extended syntax avoids MAX_PATH without asking the SMB server to resolve each ancestor.
        match prefix {
            Prefix::UNC(..) => { wide.splice(..2, r"\\?\UNC\".encode_utf16()); }
            Prefix::Disk(_) => { wide.splice(..0, r"\\?\".encode_utf16()); }
            _ => {}
        }
    }
    Ok(wide)
}

#[cfg(test)]
mod swap_path_tests {
    use super::*;

    #[test]
    fn long_unc_swap_paths_need_no_file_or_ancestor_lookup() {
        let rest = format!(r"server\share\{}\{}\notes.json", "a".repeat(150), "b".repeat(150));
        let path = format!(r"\\{rest}");
        let result = swap_path(Path::new(&path)).unwrap();
        assert_eq!(String::from_utf16(&result[..result.len() - 1]).unwrap(), format!(r"\\?\UNC\{rest}"));
        assert_eq!(swap_path(Path::new("notes.json")).unwrap(), swap_path(&std::env::current_dir().unwrap().join("notes.json")).unwrap());
    }
}

/// A file that couldn't be read or written: .NET's IOException or UnauthorizedAccessException, with the message it gives.
#[derive(Debug, Clone, PartialEq)]
pub struct FileError {
    /// No permission (UnauthorizedAccessException): waiting doesn't help, unlike for a file another program has open.
    pub unauthorized: bool,
    pub message: String,
}

impl fmt::Display for FileError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.message)
    }
}

impl std::error::Error for FileError {}

impl From<JsonError> for FileError {
    fn from(e: JsonError) -> Self {
        FileError { unauthorized: false, message: e.0 }
    }
}

impl FileError {
    pub fn new(e: &io::Error, path: &Path) -> Self {
        Self::describe(e, &format!(" '{}'", path.display()))
    }

    /// Moving and replacing don't say which file it was, as in .NET.
    fn without_path(e: &io::Error) -> Self {
        Self::describe(e, "")
    }

    fn describe(e: &io::Error, path: &str) -> Self {
        let message = match e.raw_os_error() {
            Some(2) if path.is_empty() => "Unable to find the specified file.".into(),
            Some(2) => format!("Could not find file{path}."),
            Some(3) => format!("Could not find a part of the path{path}."),
            Some(5) => format!("Access to the path{path} is denied."),
            Some(32) => format!("The process cannot access the file{path} because it is being used by another process."),
            Some(80) if !path.is_empty() => format!("The file{path} already exists."),
            Some(183) if !path.is_empty() => {
                format!("Cannot create{path} because a file or directory with the same name already exists.")
            }
            Some(206) if !path.is_empty() => format!("The path{path} is too long, or a component of the specified path is too long."),
            Some(code) => {
                let windows = e.to_string();
                let windows = windows.trim_end_matches(&format!(" (os error {code})"));
                if path.is_empty() {
                    windows.into()
                } else {
                    format!("{windows} :{path}.")
                }
            }
            None => e.to_string(),
        };
        FileError { unauthorized: e.raw_os_error() == Some(5), message }
    }
}
