use crate::date_time::DateTime;
use crate::inline_markup;
use crate::json;
use crate::note::{NoteFont, OldFlag, StoreData};
use crate::note_tabs;
use crate::sys::{self, FileError};
use crate::text;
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
}

impl NoteStore {
    pub fn new(directory: impl Into<PathBuf>) -> Self {
        NoteStore { directory: directory.into(), is_first_run: false, loaded_cleanly: false }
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
        let Ok(entries) = fs::read_dir(&self.directory) else { return vec![] };
        let set_aside = entries
            .flatten()
            .filter(|e| e.file_name().to_string_lossy().to_ascii_lowercase().starts_with("notes.corrupt-"))
            .map(|e| e.path());
        std::iter::once(self.backup_path())
            .chain(set_aside)
            .filter(|file| file.is_file())
            .map(|file| sys::read_file(&file).ok().map(|bytes| text::decode(&bytes)))
            .collect()
    }

    /// Loads the notes. A damaged file is set aside and the backup used instead; a file that is
    /// only locked (antivirus, sync tools) is retried, and still failing is an error
    /// rather than being mistaken for damage.
    pub fn load(&mut self) -> Result<StoreData, FileError> {
        sys::create_directory(&self.directory)?;
        let (file, backup) = (self.file_path(), self.backup_path());
        if !file.is_file() && !backup.is_file() {
            self.is_first_run = true;
            self.loaded_cleanly = true;
            return Ok(StoreData::default());
        }

        if let Some(data) = try_read(&file)? {
            self.loaded_cleanly = true;
            return Ok(data);
        }

        // The main file is missing or damaged (or from a newer version). Set it aside, never
        // silently discard anything, then fall back to the previous good version.
        self.set_aside(&file, "json")?;
        if let Some(data) = try_read(&backup)? {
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
        sys::move_file(path, &self.directory.join(name))
    }

    pub fn save(&self, data: &StoreData) -> Result<(), FileError> {
        sys::create_directory(&self.directory)?;
        let (file, temp) = (self.file_path(), self.directory.join("notes.json.tmp"));
        sys::write_to_disk(&temp, &json::serialize(data)?)?;
        if file.is_file() {
            sys::replace_file(&temp, &file, &self.backup_path())
        } else {
            sys::move_file(&temp, &file)
        }
    }
}

/// None when there is no such file or it isn't a notes file; an error when it can't be opened.
fn try_read(path: &Path) -> Result<Option<StoreData>, FileError> {
    if !path.is_file() {
        return Ok(None);
    }
    let bytes = read_with_retry(path)?;
    let Ok(Some(mut data)) = json::deserialize::<StoreData>(without_bom(&bytes), false) else { return Ok(None) };
    for n in &mut data.notes {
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
