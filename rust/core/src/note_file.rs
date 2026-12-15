//! A note saved as a file: plain text (.txt), or an .onote file that keeps everything (the
//! formatting, the paper color and glass, the font, the mark and the pictures) so it opens again
//! in Open Note as the same note, on this PC or another. Saving makes a copy; the note stays.

use crate::guid::Guid;
use crate::image_store::{self, image_line, is_video, is_voice, placeholder, referenced};
use crate::inline_markup;
use crate::json::{self, json_object, Json, JsonError, Reader, Token, Writer};
use crate::note::{Note, NoteFont};
use crate::note_marks;
use crate::note_store::without_bom;
use crate::palette;
use crate::sys::{self, FileError};
use crate::text::{byte_at, len16};
use crate::ui;
use std::fs;
use std::io::Write;
use std::os::windows::fs::OpenOptionsExt;
use std::path::Path;

pub const EXTENSION: &str = ".onote";
const FORMAT_NAME: &str = "Open Note";
const FORMAT_VERSION: i32 = 2;

/// Bigger files are refused before reading (a note with ten large photos is far smaller).
pub const MAX_BYTES: u64 = 200 * 1024 * 1024;

/// 2 only when the note uses what version 1 doesn't know (strikethrough, videos, recordings), so an older Open Note still opens the rest.
fn version_for(text: &str) -> i32 {
    if inline_markup::from_version_1(text) != text || referenced(text).any(|p| is_video(p) || is_voice(p)) {
        2
    } else {
        1
    }
}

/// The note as plain text: the title, a blank line, then the text without formatting marks (a picture becomes "[image]", a video "[video]"…).
pub fn to_text(note: &Note) -> String {
    let lines: Vec<String> = note
        .text
        .replace("\r\n", "\n")
        .split('\n')
        .map(|line| image_line(line).map_or_else(|| inline_markup::strip(line).into_owned(), |path| placeholder(path).into()))
        .collect();
    let body = lines.join("\r\n");
    let body = body.trim_matches(['\r', '\n']);
    match note.heading.trim() {
        "" => format!("{body}\r\n"),
        title => format!("{title}\r\n\r\n{body}\r\n"), // titles are plain text: * and { are kept as typed
    }
}

/// The bytes of a .txt file (UTF-8, which Notepad and every editor read).
pub fn to_text_file(note: &Note) -> Vec<u8> {
    to_text(note).into_bytes()
}

/// The bytes of an .onote file; `read_picture` gives a picture's bytes (None if it's gone).
pub fn to_onote(note: &Note, mut read_picture: impl FnMut(&str) -> Option<Vec<u8>>) -> Result<Vec<u8>, FileError> {
    let or_null = |name: &str, value: &str| (!value.is_empty() || !note.nulls.contains(&name)).then(|| value.to_owned());
    let mut pictures = Pictures::default();
    for path in referenced(&note.text) {
        if pictures.0.iter().all(|p| p.0 != path) {
            if let Some(bytes) = read_picture(path) {
                pictures.0.push((path.into(), Some(to_base64(&bytes))));
            }
        }
    }
    let file = OnoteContents {
        format: FORMAT_NAME.into(),
        version: version_for(&note.text),
        heading: or_null("heading", &note.heading),
        text: or_null("text", &note.text),
        color: or_null("color", &note.color),
        opacity: note.opacity,
        font_size: note.font_size,
        font: note.font,
        spell_check: note.spell_check,
        is_important: note.is_important,
        mark: or_null("mark", &note.mark),
        width: note.width,
        height: note.height,
        pictures,
    };
    Ok(json::serialize(&file)?)
}

/// Reads an .onote file into a new note (not yet added anywhere); its pictures are stored with
/// `save_picture` (bytes, "png"/"jpg"/"mp4"… → the new path) and the text points at them.
/// The error's message is for the user.
pub fn from_onote(bytes: &[u8], mut save_picture: impl FnMut(&[u8], &str) -> Result<String, FileError>) -> Result<Note, FileError> {
    let refused = |message: &str| Err(FileError { unauthorized: false, message: ui::t(message).into() });
    let file = match json::deserialize::<OnoteContents>(without_bom(bytes), false) {
        Ok(Some(file)) if file.format == FORMAT_NAME => file,
        _ => return refused("This isn't an Open Note file."),
    };
    if file.version > FORMAT_VERSION {
        return refused("This note was saved by a newer Open Note. Update Open Note to open it.");
    }

    let mut text = file.text.unwrap_or_default();
    if file.version < 2 {
        text = inline_markup::from_version_1(&text);
    }
    for (path, data) in &file.pictures.0 {
        let line = image_store::line(path);
        // Only pictures the note's own picture lines refer to, and only real PNG or JPEG data.
        if !text.contains(&line) || image_line(&line).is_none() {
            continue;
        }
        let Some(picture) = from_base64(data.as_deref().unwrap_or("")) else { continue };
        let Some(kind) = type_of(&picture, path) else { continue };
        text = text.replace(&line, &image_store::line(&save_picture(&picture, kind)?));
    }

    let (r, g, b) = palette::parse_rgb(file.color.as_deref().unwrap_or(""));
    Ok(Note {
        heading: file.heading.unwrap_or_default(),
        text,
        color: format!("#{r:02X}{g:02X}{b:02X}"),
        opacity: if file.opacity.is_finite() { file.opacity.clamp(0.2, 1.0) } else { 0.9 },
        font_size: if file.font_size.is_finite() { file.font_size.clamp(9.0, 40.0) } else { 14.0 },
        font: if matches!(file.font, NoteFont::Undefined(_)) { NoteFont::Mono } else { file.font },
        spell_check: file.spell_check,
        is_important: file.is_important,
        mark: file.mark.filter(|m| note_marks::is_flower(m)).unwrap_or(note_marks::STAR.into()),
        width: file.width.clamp(0, 8000),
        height: file.height.clamp(0, 8000),
        ..Default::default()
    })
}

/// Writes the file next to its final place first, then swaps it in, so a full disk can't
/// destroy an earlier copy being replaced.
pub fn write_file(path: &Path, bytes: &[u8]) -> Result<(), FileError> {
    let temp = path.with_file_name(format!(".opennote-{}.tmp", Guid::new().to_n()));
    let mut file = fs::OpenOptions::new().write(true).create_new(true).share_mode(0).open(&temp).map_err(|e| FileError::new(&e, &temp))?;
    let written = file.write_all(bytes).and_then(|()| file.sync_all());
    drop(file);
    written.map_err(|e| FileError::new(&e, &temp)).and_then(|()| sys::move_file(&temp, path)).inspect_err(|_| {
        let _ = fs::remove_file(&temp);
    })
}

/// The type to store a file from an .onote as: a picture's by its first bytes; a video or a
/// recording keeps its extension, but only when the bytes are that kind of file. Else None.
fn type_of<'a>(b: &[u8], path: &'a str) -> Option<&'a str> {
    let has = |at: usize, magic: &[u8]| b.get(at..).is_some_and(|rest| rest.starts_with(magic));
    if is_voice(path) {
        return (has(0, b"RIFF") && has(8, b"WAVE")).then_some("wav");
    }
    if !is_video(path) {
        return picture_type(b);
    }
    let extension = path.rsplit('.').next()?;
    let fits = match extension {
        "avi" => has(0, b"RIFF") && has(8, b"AVI "),
        "wmv" => has(0, &[0x30, 0x26, 0xB2, 0x75]),
        "webm" | "mkv" => has(0, &[0x1A, 0x45, 0xDF, 0xA3]),
        _ => [b"ftyp", b"moov", b"mdat", b"wide", b"free"].iter().any(|kind| has(4, *kind)),
    };
    fits.then_some(extension)
}

/// "png" or "jpg" from the first bytes, else None.
fn picture_type(b: &[u8]) -> Option<&'static str> {
    if b.len() > 8 && b.starts_with(&[0x89, 0x50, 0x4E, 0x47]) {
        Some("png")
    } else if b.len() > 3 && b.starts_with(&[0xFF, 0xD8, 0xFF]) {
        Some("jpg")
    } else {
        None
    }
}

/// A file name for the note: its name without characters Windows doesn't allow.
pub fn suggested_name(note: &Note) -> String {
    let name = note.title().replace(|c| matches!(c, '"' | '<' | '>' | '|' | ':' | '*' | '?' | '\\' | '/' | '\0'..='\x1f'), " ");
    let mut name = name.trim().trim_end_matches('.');
    if len16(name) > 60 {
        name = name[..byte_at(name, 60)].trim_end();
    }
    if name.is_empty() {
        "Note".into()
    } else {
        name.into()
    }
}

/// What an .onote file holds (camelCase JSON, like notes.json).
struct OnoteContents {
    format: String,
    version: i32,
    heading: Option<String>,
    text: Option<String>,
    color: Option<String>,
    opacity: f64,
    font_size: f64,
    font: NoteFont,
    spell_check: Option<bool>,
    is_important: bool,
    mark: Option<String>,
    width: i32,
    height: i32,

    /// Each picture the text refers to ("images/….png"), as base64.
    pictures: Pictures,
}

impl Default for OnoteContents {
    fn default() -> Self {
        OnoteContents {
            format: String::new(),
            version: 0,
            heading: None,
            text: None,
            color: None,
            opacity: 0.9,
            font_size: 14.0,
            font: NoteFont::Mono,
            spell_check: None,
            is_important: false,
            mark: None,
            width: 0,
            height: 0,
            pictures: Pictures::default(),
        }
    }
}

json_object!(OnoteContents, "OpenNote.Core.NoteFile+OnoteContents", _, {
    "format" => format,
    "version" => version,
    "heading" => heading,
    "text" => text,
    "color" => color,
    "opacity" => opacity,
    "fontSize" => font_size,
    "font" => font,
    "spellCheck" => spell_check,
    "isImportant" => is_important,
    "mark" => mark,
    "width" => width,
    "height" => height,
    "pictures" => pictures,
});

/// A dictionary that keeps its order; null counts as empty.
#[derive(Default)]
struct Pictures(Vec<(String, Option<String>)>);

impl Json for Pictures {
    fn type_name() -> String {
        "System.Collections.Generic.Dictionary`2[System.String,System.String]".into()
    }
    fn read(r: &mut Reader) -> Result<Self, JsonError> {
        let mut items: Vec<(String, Option<String>)> = vec![];
        if r.token != Token::Null {
            r.object::<Self>(|r, name| {
                let data = Option::read(r)?;
                match items.iter_mut().find(|item| item.0 == name) {
                    Some(item) => item.1 = data,
                    None => items.push((name.into(), data)),
                }
                Ok(())
            })?;
        }
        Ok(Pictures(items))
    }
    fn write(&self, w: &mut Writer) {
        w.object(|w| self.0.iter().for_each(|(path, data)| data.write(w.name(path))));
    }
}

const BASE64: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";

fn to_base64(bytes: &[u8]) -> String {
    let mut out = String::with_capacity(bytes.len().div_ceil(3) * 4);
    for chunk in bytes.chunks(3) {
        let n = chunk.iter().fold(0, |n, &b| n << 8 | b as u32) << (8 * (3 - chunk.len()));
        for i in 0..4 {
            out.push(if i <= chunk.len() { BASE64[(n >> (18 - 6 * i) & 63) as usize] as char } else { '=' });
        }
    }
    out
}

/// `Convert.FromBase64String`: spaces and line ends are skipped, anything else wrong gives None.
fn from_base64(text: &str) -> Option<Vec<u8>> {
    let mut values = [64u8; 256];
    BASE64.iter().enumerate().for_each(|(i, &c)| values[c as usize] = i as u8);
    let mut out = Vec::with_capacity(text.len() / 4 * 3);
    let (mut n, mut count, mut padding) = (0u32, 0, 0);
    for b in text.bytes().filter(|b| !matches!(b, b' ' | b'\t' | b'\r' | b'\n')) {
        let value = match values[b as usize] {
            64 if b == b'=' && count % 4 >= 2 => {
                padding += 1;
                0
            }
            64 => return None,
            _ if padding > 0 => return None,
            value => value as u32,
        };
        n = n << 6 | value;
        count += 1;
        if count % 4 == 0 {
            out.extend(&n.to_be_bytes()[1..4 - padding]);
        }
    }
    (count % 4 == 0).then_some(out)
}
