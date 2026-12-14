//! Port of `src/OpenNote/Core`: the notes, their files and every rule that needs no window.
//!
//! Text is `str`; offsets into it are UTF-16 code units, as in C# (see [`text`]).

mod agent_commands;
mod ai_context;
pub mod ai_corrector;
mod app_identity;
mod app_settings;
pub mod checklist;
mod date_time;
pub mod gemini_key_checker;
mod guid;
mod hotkey_gesture;
mod http;
pub mod image_store;
pub mod inline_markup;
pub mod json;
mod json_ranges;
mod language;
pub mod language_hint;
pub mod motion;
mod note;
pub mod note_file;
pub mod note_marks;
pub mod note_search;
mod note_store;
pub mod note_tabs;
pub mod note_visibility;
pub mod palette;
pub mod quick_insert;
pub mod screen_math;
pub mod size_toggle;
mod sys;
pub mod text;
pub mod translations;
pub mod ui;
pub mod wave_file;

pub use agent_commands::{AgentCommands, AgentNotes, PictureError};
pub use ai_context::AiContext;
pub use ai_corrector::{AiCorrector, AiError, AiProvider, ApiStyle, Correction, Verdict};
pub use app_identity::AppIdentity;
pub use app_settings::{AiServiceSetting, AppSettings};
pub use checklist::TextEdit;
pub use date_time::{DateParts, DateTime, DateTimeKind};
pub use guid::Guid;
pub use hotkey_gesture::HotkeyGesture;
pub use http::{HttpClient, HttpError, HttpRequest, HttpResponse};
pub use image_store::ImageStore;
pub use inline_markup::StyledSpan;
pub use language::Language;
pub use note::{Note, NoteFont, NoteState, StoreData};
pub use note_store::NoteStore;
pub use note_tabs::NoteGroup;
pub use sys::FileError;
