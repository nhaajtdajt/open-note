//! The toolkit the app is drawn with: layered windows, text, events, animations, menus, the rich text editor.

pub mod data;
pub mod editor;
pub mod event;
pub mod gfx;
pub mod menu;
pub mod run;
pub mod time;
pub mod tooltip;
pub mod widgets;

pub use event::{input, Button, Cursor, Event, Ime, Key, Mods};
pub use opennote_core::screen_math::{PixelPoint, PixelRect};
pub use run::{later, outside, post, quit, run, Application, Place, WinId, WindowSpec};
pub use time::{Anim, Ease};
