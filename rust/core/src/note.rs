use crate::date_time::DateTime;
use crate::guid::Guid;
use crate::image_store;
use crate::inline_markup;
use crate::json::{json_object, read_enum, Json, JsonError, Reader, Writer};
use crate::note_marks;
use crate::note_tabs::NoteGroup;
use crate::palette;

/// An enum kept in JSON by name; a number without a name is kept as it is, as C# does.
macro_rules! json_enum {
    ($type:ident { $($value:ident),* }) => {
        impl Json for $type {
            fn type_name() -> String {
                concat!("OpenNote.Core.", stringify!($type)).into()
            }
            fn read(r: &mut Reader) -> Result<Self, JsonError> {
                let n = read_enum::<Self>(r, &[$(stringify!($value)),*])?;
                Ok([$($type::$value),*].get(n as usize).copied().unwrap_or($type::Undefined(n)))
            }
            fn write(&self, w: &mut Writer) {
                match self {
                    $($type::$value => w.string(stringify!($value)),)*
                    $type::Undefined(n) => n.write(w),
                }
            }
        }
    };
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum NoteFont {
    /// Consolas: code-editor look, every character the same width.
    #[default]
    Mono,
    Sans,
    /// Ink Free, bundled with Windows.
    Hand,
    /// A number only a hand-edited file can hold.
    Undefined(i32),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum NoteState {
    /// Has a window on the desktop (it may be temporarily hidden by "hide all").
    #[default]
    Visible,
    /// Closed with the x button: no window, but still in the notes list (not in the Archive). Reopen it from the list.
    Hidden,
    /// Soft-deleted; restorable from the Archive tab until deleted permanently.
    Archived,
    /// A number only a hand-edited file can hold: neither on screen nor in the Archive.
    Undefined(i32),
}

json_enum!(NoteFont { Mono, Sans, Hand });
json_enum!(NoteState { Visible, Hidden, Archived });

#[derive(Debug, Clone, PartialEq)]
pub struct Note {
    pub id: Guid,

    /// Title shown in the note's header; empty means "untitled".
    pub heading: String,

    /// The body, with **bold** and *italic* kept as inline markers (see `inline_markup`).
    pub text: String,
    pub color: String,

    /// How solid the glass is (0.2–1). Text always stays fully opaque.
    pub opacity: f64,

    pub font_size: f64,

    pub font: NoteFont,

    /// Spell checking: None = automatic (on unless the note is Vietnamese), else forced on/off.
    pub spell_check: Option<bool>,

    /// The on/off handwriting flag from before fonts were selectable: read, never written.
    pub handwriting: OldFlag,

    // Window bounds in physical pixels (virtual-screen coordinates). width == 0 means "never placed".
    pub x: i32,
    pub y: i32,
    pub width: i32,
    pub height: i32,

    /// Size (physical pixels) to return to on the next double-click of the header, set while the
    /// note is shrunk to the normal size. 0 = nothing to restore.
    pub restore_width: i32,
    pub restore_height: i32,

    pub is_locked: bool,

    /// Marked with the star in the top-left corner: a note that matters. Listed first in the notes list.
    pub is_important: bool,

    /// How an important note is marked: the star (empty) or a flower id from `note_marks`.
    /// Kept when the mark is taken off, so Ctrl+Shift+S brings the same one back.
    pub mark: String,

    pub state: NoteState,
    pub created_utc: DateTime,
    pub modified_utc: DateTime,

    /// Strings that were null in the file (a hand edit): while still empty they are written as null again.
    pub nulls: Vec<&'static str>,
}

impl Default for Note {
    fn default() -> Self {
        Note {
            id: Guid::new(),
            heading: String::new(),
            text: String::new(),
            color: palette::default_color().hex.into(),
            opacity: 0.9,
            font_size: 14.0,
            font: NoteFont::Mono,
            spell_check: None,
            handwriting: OldFlag(None),
            x: 0,
            y: 0,
            width: 0,
            height: 0,
            restore_width: 0,
            restore_height: 0,
            is_locked: false,
            is_important: false,
            mark: note_marks::STAR.into(),
            state: NoteState::Visible,
            created_utc: DateTime::utc_now(),
            modified_utc: DateTime::utc_now(),
            nulls: vec![],
        }
    }
}

json_object!(Note, "OpenNote.Core.Note", nulls, {
    "id" => id,
    "heading" => heading,
    "text" => text,
    "color" => color,
    "opacity" => opacity,
    "fontSize" => font_size,
    "font" => font,
    "spellCheck" => spell_check,
    "handwriting" => handwriting,
    "x" => x,
    "y" => y,
    "width" => width,
    "height" => height,
    "restoreWidth" => restore_width,
    "restoreHeight" => restore_height,
    "isLocked" => is_locked,
    "isImportant" => is_important,
    "mark" => mark,
    "state" => state,
    "createdUtc" => created_utc,
    "modifiedUtc" => modified_utc,
});

/// A property older versions wrote: read, never written.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct OldFlag(pub Option<bool>);

impl Json for OldFlag {
    fn type_name() -> String {
        bool::type_name()
    }
    fn read(r: &mut Reader) -> Result<Self, JsonError> {
        Option::read(r).map(OldFlag)
    }
    fn write(&self, w: &mut Writer) {
        self.0.write(w)
    }
    fn write_property(&self, _: &mut Writer, _: &'static str) {}
}

impl Note {
    pub fn is_empty(&self) -> bool {
        self.text.trim().is_empty() && self.heading.trim().is_empty()
    }

    /// The heading if set, else the first non-blank line; used as the note's name in lists.
    pub fn title(&self) -> String {
        match self.heading.trim() {
            "" => self.lines().next().unwrap_or_default(),
            heading => heading.into(),
        }
    }

    /// The body lines not already used as the title, joined for a one-line preview.
    pub fn preview(&self) -> String {
        let used = if self.heading.trim().is_empty() { 1 } else { 0 };
        self.lines().skip(used).take(3).collect::<Vec<_>>().join("  /  ")
    }

    fn lines(&self) -> impl Iterator<Item = String> + '_ {
        self.text
            .split('\n')
            .map(|l| match image_store::image_line(l) {
                Some(path) => image_store::placeholder(path).to_owned(),
                None => inline_markup::strip(l).trim().to_owned(),
            })
            .filter(|l| !l.is_empty())
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct StoreData {
    pub version: i32,
    pub notes: Vec<Note>,

    /// The one saved selection: notes to show (and keep alone on screen) with the "saved selection"
    /// shortcut. Replaced whenever the selection is picked again.
    pub focus_set: Vec<Guid>,

    /// Notes kept together as the tabs of one window (see `note_tabs`).
    pub groups: Vec<NoteGroup>,
}

impl StoreData {
    /// 2: text may hold strikethrough tags (see `inline_markup::from_version_1`).
    pub const CURRENT_VERSION: i32 = 2;

    pub fn note(&self, id: Guid) -> Option<&Note> {
        self.notes.iter().find(|n| n.id == id)
    }
}

impl Default for StoreData {
    fn default() -> Self {
        StoreData { version: Self::CURRENT_VERSION, notes: vec![], focus_set: vec![], groups: vec![] }
    }
}

json_object!(StoreData, "OpenNote.Core.StoreData", _, {
    "version" => version,
    "notes" => notes,
    "focusSet" => focus_set,
    "groups" => groups,
});
