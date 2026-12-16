//! Pictures, videos and voice recordings in notes. Each is a file in its own subfolder of the data
//! folder, and the note keeps a line like "![image](images/3f2a….png)", "![video](videos/….mp4)" or
//! "![voice](voice/….wav)" where it sits, so notes.json stays small and plain.

use crate::guid::Guid;
use crate::sys::FileError;
use crate::ui;
use std::collections::HashSet;
use std::fs;
use std::io::{self, Read, Seek, Write};
use std::os::windows::fs::{MetadataExt, OpenOptionsExt};
use std::path::{Path, PathBuf};

pub const FOLDER_NAME: &str = "images";
pub const VIDEO_FOLDER: &str = "videos";
pub const VOICE_FOLDER: &str = "voice";

/// Video files a note takes (what Windows' own players read).
pub const VIDEO_EXTENSIONS: [&str; 7] = ["mp4", "m4v", "mov", "webm", "mkv", "avi", "wmv"];
const REPARSE_POINT: u32 = 0x400;
const OPEN_REPARSE_POINT: u32 = 0x0020_0000;

pub fn is_video(relative_path: &str) -> bool {
    relative_path.strip_prefix(VIDEO_FOLDER).is_some_and(|r| r.starts_with('/'))
}

pub fn is_voice(relative_path: &str) -> bool {
    relative_path.strip_prefix(VOICE_FOLDER).is_some_and(|r| r.starts_with('/'))
}

/// The line stored in a note for a picture, a video or a voice recording.
pub fn line(relative_path: &str) -> String {
    let kind = if is_video(relative_path) {
        "video"
    } else if is_voice(relative_path) {
        "voice"
    } else {
        "image"
    };
    format!("![{kind}]({relative_path})")
}

/// What lists and text files show instead of the picture, in the display language.
pub fn placeholder(relative_path: &str) -> &'static str {
    ui::t(if is_video(relative_path) {
        "[video]"
    } else if is_voice(relative_path) {
        "[voice recording]"
    } else {
        "[image]"
    })
}

/// The path, when the whole line is a picture, video or recording written by [`line`] (`IsImageLine`).
pub fn image_line(text: &str) -> Option<&str> {
    let text = text.trim();
    let path = text.strip_prefix("![")?.split_once("](")?.1.strip_suffix(')')?;
    (is_safe_path(path) && line(path) == text).then_some(path)
}

/// All pictures a note's text refers to.
pub fn referenced(text: &str) -> impl Iterator<Item = &str> {
    text.split('\n').filter_map(image_line)
}

/// Only names this app generates are accepted, so a hand-edited notes.json can't point outside the folder.
fn is_safe_path(path: &str) -> bool {
    let Some((folder, name)) = path.split_once('/') else { return false };
    let Some((id, extension)) = name.split_once('.') else { return false };
    is_id(id.as_bytes())
        && match folder {
            FOLDER_NAME => matches!(extension, "png" | "jpg"),
            VIDEO_FOLDER => VIDEO_EXTENSIONS.contains(&extension),
            VOICE_FOLDER => extension == "wav",
            _ => false,
        }
}

fn is_id(id: &[u8]) -> bool {
    id.len() == 32 && id.iter().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'))
}

/// The files' names anywhere in a raw file (a backup or a damaged notes.json, read as text).
fn names_in_file(raw: &str) -> impl Iterator<Item = String> + '_ {
    [FOLDER_NAME, VIDEO_FOLDER, VOICE_FOLDER].into_iter().flat_map(move |folder| {
        raw.match_indices(folder).filter_map(move |(at, _)| {
            let rest = &raw.as_bytes()[at + folder.len()..];
            let name = [b"/".as_slice(), br"\/", br"\u002f", br"\u002F"].into_iter().find_map(|slash| rest.strip_prefix(slash))?;
            let (id, rest) = name.split_at_checked(32)?;
            let extension = rest.strip_prefix(b".")?.iter().take(4).take_while(|b| b.is_ascii_lowercase() || b.is_ascii_digit()).count();
            (is_id(id) && extension >= 3).then(|| String::from_utf8_lossy(&name[..33 + extension]).into_owned())
        })
    })
}

/// The files themselves, in the data folder.
#[derive(Debug, Clone)]
pub struct ImageStore {
    data_directory: PathBuf,
}

impl ImageStore {
    pub fn new(data_directory: impl Into<PathBuf>) -> Self {
        ImageStore { data_directory: data_directory.into() }
    }

    pub fn folder(&self) -> PathBuf {
        self.data_directory.join(FOLDER_NAME)
    }

    /// Absolute path of a stored picture, or None for anything that isn't one of ours.
    pub fn full_path(&self, relative_path: &str) -> Option<PathBuf> {
        is_safe_path(relative_path).then(|| self.data_directory.join(relative_path.replace('/', "\\")))
    }

    /// A new, unused path for a file of this type ("png", "mp4", "wav"…); its folder exists afterwards.
    pub fn new_path(&self, extension: &str) -> Result<String, FileError> {
        let folder = match extension {
            "png" | "jpg" => FOLDER_NAME,
            "wav" => VOICE_FOLDER,
            _ if VIDEO_EXTENSIONS.contains(&extension) => VIDEO_FOLDER,
            _ => {
                let message = format!("Files of type \"{extension}\" aren't stored. (Parameter 'extension')");
                return Err(FileError { unauthorized: false, message });
            }
        };
        let path = self.data_directory.join(folder);
        fs::create_dir_all(&path).map_err(|e| FileError::new(&e, &path))?;
        Ok(format!("{folder}/{}.{extension}", Guid::new().to_n()))
    }

    /// Saves a file's bytes ("png", "jpg", "mp4", "wav"…) and returns the path to store in the note.
    pub fn save(&self, encoded: &[u8], extension: &str) -> Result<String, FileError> {
        let relative = self.new_path(extension)?;
        let path = self.data_directory.join(relative.replace('/', "\\"));
        let write = || {
            let mut file = fs::OpenOptions::new().write(true).create_new(true).open(&path)?;
            file.write_all(encoded)?;
            file.sync_all() // on disk before notes.json points at it
        };
        write().map_err(|e| FileError::new(&e, &path))?;
        Ok(relative)
    }

    pub fn publish_recording(&self, relative: &str) -> Result<(), FileError> {
        let file = self.full_path(relative).filter(|_| is_voice(relative)).ok_or_else(|| FileError {
            unauthorized: false, message: format!("Invalid recording path: {relative}"),
        })?;
        let pending = file.with_extension("wav.recording");
        if file.is_file() && !pending.exists() {
            return Ok(()); // a retry after the WAV was published but its note could not be saved
        }
        publish_wav(&pending, &file)
    }

    pub fn recording_saved(&self, relative: &str) {
        if let Some(file) = self.full_path(relative).filter(|_| is_voice(relative)) {
            let _ = fs::remove_file(file.with_extension("wav.unsaved"));
        }
    }

    /// Deletes pictures no note refers to any more (removed from a note, or the note was deleted).
    /// Run at startup only, after the notes loaded cleanly, never while notes are being edited.
    /// `other_files`: raw text of notes.json.bak and set-aside damaged notes files; pictures they mention
    /// are kept too, so going back to one of them doesn't lose its pictures.
    pub fn delete_unreferenced<'a>(&self, note_texts: impl IntoIterator<Item = &'a str>, other_files: &[Option<String>]) -> usize {
        let mut used: HashSet<String> =
            note_texts.into_iter().flat_map(referenced).filter_map(|p| Some(p.split_once('/')?.1.to_owned())).collect();
        for raw in other_files {
            // One of them can't be read now: keep everything, try again next start.
            let Some(raw) = raw else { return 0 };
            used.extend(names_in_file(raw));
            let mut reader = crate::json::Reader::new(raw.as_bytes(), true);
            while let Ok(token) = reader.read() {
                match token {
                    crate::json::Token::None => break,
                    crate::json::Token::Str => {
                        if let Some(decoded) = reader.text() {
                            used.extend(names_in_file(&decoded));
                        }
                    }
                    _ => {}
                }
            }
        }
        const BACKUP_SEMANTICS: u32 = 0x0200_0000;
        const SHARE_READ_WRITE: u32 = 3;
        [FOLDER_NAME, VIDEO_FOLDER, VOICE_FOLDER].into_iter().map(|folder| {
            let path = self.data_directory.join(folder);
            // Keep the directory open without delete sharing while following its path.
            let Ok(directory) = fs::OpenOptions::new().read(true).share_mode(SHARE_READ_WRITE)
                .custom_flags(OPEN_REPARSE_POINT | BACKUP_SEMANTICS).open(&path) else { return 0 };
            if !directory.metadata().is_ok_and(|m| m.is_dir() && m.file_attributes() & REPARSE_POINT == 0) {
                return 0;
            }
            let Ok(files) = fs::read_dir(path) else { return 0 };
            files.filter_map(Result::ok).filter(|file| {
                let name = file.file_name();
                let Some(name) = name.to_str() else { return false };
                if let Some(wav) = name.strip_suffix(".recording")
                    .filter(|wav| folder == VOICE_FOLDER && is_safe_path(&format!("{folder}/{wav}")))
                {
                    let pending = file.path();
                    let target = pending.with_file_name(wav);
                    if !target.exists() {
                        let _ = publish_wav(&pending, &target);
                    }
                    return false;
                }
                let stored_name = name.strip_suffix(".part").unwrap_or(name);
                if !is_safe_path(&format!("{folder}/{stored_name}")) {
                    return false;
                }
                let path = file.path();
                if folder == VOICE_FOLDER && stored_name == name {
                    let marker = path.with_extension("wav.unsaved");
                    if used.contains(name) {
                        let _ = fs::remove_file(marker);
                        return false;
                    }
                    if !matches!(fs::symlink_metadata(marker), Err(e) if e.kind() == std::io::ErrorKind::NotFound) {
                        return false;
                    }
                }
                delete_unless_used(&path, name, &used)
            }).count()
        }).sum()
    }
}

fn publish_wav(pending: &Path, file: &Path) -> Result<(), FileError> {
    repair_wav(pending).map_err(|e| FileError::new(&e, pending))?;
    // Startup cleanup must preserve the WAV until a saved note can account for it.
    let marker = file.with_extension("wav.unsaved");
    let protect = || fs::OpenOptions::new().write(true).create(true).truncate(false).open(&marker)?.sync_all();
    protect().map_err(|e| FileError::new(&e, &marker))?;
    crate::sys::move_new_file(pending, file)
}

fn repair_wav(pending: &Path) -> io::Result<()> {
    use crate::wave_file::{header, HEADER_SIZE};
    let mut file = fs::OpenOptions::new().read(true).write(true).share_mode(0).custom_flags(OPEN_REPARSE_POINT).open(pending)?;
    let meta = file.metadata()?;
    let invalid = || io::Error::from(io::ErrorKind::InvalidData);
    if !meta.is_file() || meta.file_attributes() & REPARSE_POINT != 0 {
        return Err(invalid());
    }
    let bytes = meta.len().checked_sub(HEADER_SIZE as u64).and_then(|n| i32::try_from(n & !1).ok())
        .filter(|n| *n > 0).ok_or_else(invalid)?;
    let mut found = [0; HEADER_SIZE];
    file.read_exact(&mut found)?;
    let fixed = header(bytes);
    if found[..4] != fixed[..4] || found[8..40] != fixed[8..40] {
        return Err(invalid());
    }
    if found != fixed {
        file.rewind()?;
        file.write_all(&fixed)?;
    }
    file.sync_all()
}

/// A file in use (e.g. open in a viewer) or read-only stays; next start tries again.
fn delete_unless_used(file: &Path, name: &str, used: &HashSet<String>) -> bool {
    // remove_file would delete a read-only file too, which C#'s File.Delete refuses.
    let deletable = fs::symlink_metadata(file).is_ok_and(|m| m.is_file() && !m.permissions().readonly());
    deletable && !used.contains(name) && fs::remove_file(file).is_ok()
}
