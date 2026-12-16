use crate::date_time::DateTime;
use crate::guid::Guid;
use crate::inline_markup;
use crate::json;
use crate::note::{NoteFont, OldFlag, StoreData};
use crate::note_tabs;
use crate::sys::{self, FileError};
use crate::text;
use std::cell::Cell;
use std::fs;
use std::path::{Path, PathBuf};
use std::time::Duration;

/// Reads and writes notes.json. Writes go to a temp file that then replaces the real file
/// (keeping the previous version as notes.json.bak), so a crash mid-save can't leave a
/// half-written file behind.
#[derive(Debug)]
pub struct NoteStore {
    pub directory: PathBuf,

    /// True when no notes file existed (used to show the welcome note once).
    pub is_first_run: bool,

    /// True when the notes came from notes.json itself (or there were none yet). After a fallback
    /// to the backup, files that only the newest notes used must not be cleaned up.
    pub loaded_cleanly: bool,
    preserve_backup: Cell<bool>,
}

impl NoteStore {
    pub fn new(directory: impl Into<PathBuf>) -> Self {
        NoteStore { directory: directory.into(), is_first_run: false, loaded_cleanly: false, preserve_backup: Cell::new(false) }
    }

    pub fn file_path(&self) -> PathBuf {
        self.directory.join("notes.json")
    }

    pub fn backup_path(&self) -> PathBuf {
        self.directory.join("notes.json.bak")
    }

    /// The raw text of notes.json.bak and of damaged notes files set aside (notes.corrupt-*), so the
    /// pictures they mention aren't cleaned up while someone may still go back to them. None for
    /// one that can't be read right now (then nothing is cleaned up this time).
    pub fn other_note_files(&self) -> Vec<Option<String>> {
        let Ok(entries) = fs::read_dir(&self.directory) else { return vec![None] };
        let mut raw = Vec::new();
        for entry in entries {
            let Ok(entry) = entry else { return vec![None] };
            let name = entry.file_name().to_string_lossy().to_ascii_lowercase();
            if name == "notes.json.bak" || name == "notes.json.tmp" || name.starts_with("notes.corrupt-") {
                raw.push(sys::read_file(&entry.path()).ok().map(|bytes| text::decode(&bytes)));
            }
        }
        raw
    }

    /// Loads the notes. A damaged file is set aside and the backup used instead; a file that is
    /// only locked (antivirus, sync tools) is retried, and still failing is an error
    /// rather than being mistaken for damage.
    pub fn load(&mut self) -> Result<StoreData, FileError> {
        sys::create_directory(&self.directory)?;
        let (file, backup, temp) = (self.file_path(), self.backup_path(), self.temp_path());
        if !file.is_file() && !backup.is_file() && !temp.is_file() {
            self.is_first_run = true;
            self.loaded_cleanly = true;
            return Ok(StoreData::default());
        }

        let current = try_read(&file)?;
        let backup_data = if current.is_some() {
            if backup.is_file() {
                match sys::read_file(&backup) {
                    Ok(bytes) => check_version(version_in(without_bom(&bytes)), &backup)?,
                    Err(error) => {
                        if let Some(data) = current {
                            self.preserve_backup.set(true);
                            self.loaded_cleanly = true;
                            return Ok(data);
                        }
                        return Err(error);
                    }
                }
            }
            None
        } else {
            try_read(&backup)?
        };
        if temp.is_file() {
            // A complete staging file newer than the committed copies is the interrupted save.
            let staged = match if current.is_some() { sys::read_file(&temp) } else { read_with_retry(&temp) } {
                Ok(bytes) => parse(&temp, &bytes)?,
                Err(error) => {
                    if let Some(data) = current {
                        self.loaded_cleanly = true;
                        return Ok(data);
                    }
                    return Err(error);
                }
            };
            let newer = |other: &Path| {
                !other.is_file() || fs::metadata(&temp).and_then(|m| m.modified()).ok()
                    .zip(fs::metadata(other).and_then(|m| m.modified()).ok()).is_some_and(|(temp, other)| temp > other)
            };
            if let Some(data) = staged.filter(|_| newer(&file) && newer(&backup)) {
                self.set_aside(&backup, "bak.json")?;
                if current.is_some() {
                    sys::replace_file(&temp, &file, &backup)?;
                } else {
                    self.set_aside(&file, "json")?;
                    sys::move_new_file(&temp, &file)?;
                }
                self.loaded_cleanly = true;
                return Ok(data);
            }
            let aside = self.set_aside(&temp, "tmp.json");
            if current.is_none() {
                aside?;
            }
        }
        if let Some(data) = current {
            self.loaded_cleanly = true;
            return Ok(data);
        }

        // The main file is missing or damaged. Set it aside, never
        // silently discard anything, then fall back to the previous good version.
        self.set_aside(&file, "json")?;
        if let Some(data) = backup_data {
            return Ok(data);
        }
        self.set_aside(&backup, "bak.json")?; // otherwise the second save would overwrite it
        Ok(StoreData::default())
    }

    fn set_aside(&self, path: &Path, extension: &str) -> Result<(), FileError> {
        if !path.is_file() {
            return Ok(());
        }
        let now = DateTime::utc_now().to_local_time().parts();
        let name = format!(
            "notes.corrupt-{:04}{:02}{:02}-{:02}{:02}{:02}.{extension}",
            now.year, now.month, now.day, now.hour, now.minute, now.second
        );
        let mut target = self.directory.join(name);
        if target.exists() {
            target = self.directory.join(format!("notes.corrupt-{}.{extension}", Guid::new().to_n()));
        }
        sys::move_new_file(path, &target)
    }

    fn temp_path(&self) -> PathBuf {
        self.directory.join("notes.json.tmp")
    }

    pub fn save(&self, data: &StoreData) -> Result<(), FileError> {
        sys::create_directory(&self.directory)?;
        let (file, temp) = (self.file_path(), self.temp_path());
        let bytes = json::serialize(data)?;
        self.set_aside(&temp, "tmp.json")?;
        sys::write_to_disk(&temp, &bytes)?;
        if file.is_file() {
            let backup = self.backup_path();
            if self.preserve_backup.get() {
                self.set_aside(&backup, "bak.json")?;
                self.preserve_backup.set(false);
            }
            sys::replace_file(&temp, &file, &backup)
        } else {
            sys::move_new_file(&temp, &file)
        }
    }
}

/// None when there is no such file or it isn't a notes file; an error when it can't be opened.
fn try_read(path: &Path) -> Result<Option<StoreData>, FileError> {
    if !path.is_file() {
        return Ok(None);
    }
    parse(path, &read_with_retry(path)?)
}

fn parse(path: &Path, bytes: &[u8]) -> Result<Option<StoreData>, FileError> {
    let bytes = without_bom(bytes);
    let Ok(Some(mut data)) = json::deserialize::<StoreData>(bytes, false) else {
        check_version(version_in(bytes), path)?;
        return Ok(None);
    };
    check_version(data.version, path)?;
    let mut ids: std::collections::HashSet<_> = data.notes.iter().map(|n| n.id).collect();
    let mut seen = std::collections::HashSet::new();
    for (index, n) in data.notes.iter_mut().enumerate() {
        if !seen.insert(n.id) {
            // Keep repaired IDs stable even if the collection is never written.
            let mut candidate = u128::from_be_bytes(n.id.0).wrapping_add((index as u128) << 96);
            loop {
                n.id = Guid(candidate.to_be_bytes());
                if ids.insert(n.id) {
                    break;
                }
                candidate = candidate.wrapping_add(1 << 96);
            }
        }
        n.nulls.retain(|name| !matches!(*name, "text" | "heading"));
        if n.handwriting == OldFlag(Some(true)) {
            n.font = NoteFont::Hand; // notes from before fonts were selectable
        }
        n.handwriting = OldFlag(None);
        // Numbers too big to be one (a hand edit such as 1e999) can't be written back: every later save would fail.
        let usual = crate::Note::default();
        n.opacity = if n.opacity.is_finite() { n.opacity } else { usual.opacity };
        n.font_size = if n.font_size.is_finite() { n.font_size } else { usual.font_size };
        if data.version < 2 {
            n.text = inline_markup::from_version_1(&n.text);
        }
    }
    data.version = StoreData::CURRENT_VERSION;
    note_tabs::clean(&mut data);
    Ok(Some(data))
}

fn check_version(version: i32, path: &Path) -> Result<(), FileError> {
    if version > StoreData::CURRENT_VERSION {
        return Err(FileError {
            unauthorized: false,
            message: format!("'{}' was saved by a newer Open Note. Update Open Note to open it.", path.display()),
        });
    }
    Ok(())
}

fn version_in(bytes: &[u8]) -> i32 {
    // Inspect only the version, so a future format can change the other fields.
    json::deserialize::<Version>(bytes, false).ok().flatten().map_or(0, |data| data.version)
}

#[derive(Default)]
struct Version {
    version: i32,
}

json::json_object!(Version, "OpenNote.Core.StoreData", _, { "version" => version });

/// The JSON without a UTF-8 byte order mark, which the parser rejects but editors such as
/// Notepad on older Windows 10 write.
pub(crate) fn without_bom(bytes: &[u8]) -> &[u8] {
    bytes.strip_prefix(b"\xEF\xBB\xBF").unwrap_or(bytes)
}

fn read_with_retry(path: &Path) -> Result<Vec<u8>, FileError> {
    for _ in 1..10 {
        match sys::read_file(path) {
            Err(e) if !e.unauthorized => std::thread::sleep(Duration::from_millis(300)),
            done => return done,
        }
    }
    sys::read_file(path)
}
