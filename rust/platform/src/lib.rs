//! Windows without user interface: tray, hotkeys, sound, speech, spelling, files, the agent pipe.
//!
//! Plain functions and types; callbacks are closures. Texts the user sees are returned as English
//! keys (or errors that give one), for the app to translate with `Ui.T`'s counterpart.

pub mod agent_pipe;
pub mod ai_http;
pub mod clipboard;
pub mod dialogs;
pub mod displays;
pub mod hotkeys;
pub mod media_player;
pub mod memory;
pub mod packaging;
pub mod shell_media;
pub mod shortcut;
pub mod single_instance;
pub mod speech;
pub mod spelling;
pub mod startup;
pub mod system;
pub mod tray_icon;
pub mod voice_recorder;
pub mod win32;
