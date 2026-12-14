//! What happens to a window, and the input state views may ask for.

use crate::data::Data;
use crate::gfx::Point;
use std::cell::Cell;
use std::rc::Rc;
use windows::Win32::UI::Input::KeyboardAndMouse::*;

/// A key, by its Windows virtual key code.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub struct Key(pub u16);

impl Key {
    pub const BACK: Key = Key(VK_BACK.0);
    pub const TAB: Key = Key(VK_TAB.0);
    pub const ENTER: Key = Key(VK_RETURN.0);
    pub const SHIFT: Key = Key(VK_SHIFT.0);
    pub const CTRL: Key = Key(VK_CONTROL.0);
    pub const ALT: Key = Key(VK_MENU.0);
    pub const ESC: Key = Key(VK_ESCAPE.0);
    pub const SPACE: Key = Key(VK_SPACE.0);
    pub const PAGE_UP: Key = Key(VK_PRIOR.0);
    pub const PAGE_DOWN: Key = Key(VK_NEXT.0);
    pub const END: Key = Key(VK_END.0);
    pub const HOME: Key = Key(VK_HOME.0);
    pub const LEFT: Key = Key(VK_LEFT.0);
    pub const UP: Key = Key(VK_UP.0);
    pub const RIGHT: Key = Key(VK_RIGHT.0);
    pub const DOWN: Key = Key(VK_DOWN.0);
    pub const INSERT: Key = Key(VK_INSERT.0);
    pub const DELETE: Key = Key(VK_DELETE.0);
    pub const APPS: Key = Key(VK_APPS.0);
    pub const F2: Key = Key(VK_F2.0);
    pub const F10: Key = Key(VK_F10.0);
    /// The number pad's + - 0.
    pub const ADD: Key = Key(VK_ADD.0);
    pub const SUBTRACT: Key = Key(VK_SUBTRACT.0);
    pub const NUMPAD0: Key = Key(VK_NUMPAD0.0);
    /// "=+", "-_", "[{" and "]}" on a US keyboard.
    pub const PLUS: Key = Key(VK_OEM_PLUS.0);
    pub const MINUS: Key = Key(VK_OEM_MINUS.0);
    pub const OPEN_BRACKET: Key = Key(VK_OEM_4.0);
    pub const CLOSE_BRACKET: Key = Key(VK_OEM_6.0);

    /// A letter or digit key: `Key::of('G')`.
    pub const fn of(c: char) -> Key {
        Key(c.to_ascii_uppercase() as u16)
    }
}

/// The modifier keys held down. Compare the whole value, as WPF code does: `mods == Mods::CTRL`.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub struct Mods {
    pub ctrl: bool,
    pub shift: bool,
    pub alt: bool,
    pub win: bool,
}

impl Mods {
    pub const NONE: Mods = Mods { ctrl: false, shift: false, alt: false, win: false };
    pub const CTRL: Mods = Mods { ctrl: true, ..Mods::NONE };
    pub const SHIFT: Mods = Mods { shift: true, ..Mods::NONE };
    pub const ALT: Mods = Mods { alt: true, ..Mods::NONE };
    pub const CTRL_SHIFT: Mods = Mods { ctrl: true, shift: true, ..Mods::NONE };
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Button {
    Left,
    Right,
    Middle,
}

/// An input method (Windows' Vietnamese, Japanese, Chinese… keyboards) at work.
#[derive(Clone, PartialEq, Debug)]
pub enum Ime {
    /// Text being composed, not final yet (empty: given up), with the caret inside it (UTF-16).
    Compose { text: String, caret: usize },
    /// The finished text.
    Commit(String),
    End,
}

#[derive(Clone, Debug)]
pub enum Event {
    MouseMove { at: Point, mods: Mods },
    MouseLeave,
    /// `clicks` counts quick presses in one place: 1, 2, 3…
    MouseDown { at: Point, button: Button, clicks: u32, mods: Mods },
    MouseUp { at: Point, button: Button, mods: Mods },
    /// `notches`: 1 is one click of the wheel away from the user. `horizontal`: the tilt wheel.
    Wheel { at: Point, notches: f32, horizontal: bool, mods: Mods },
    /// The mouse capture ended without [`crate::WinId::release_mouse`].
    CaptureLost,
    KeyDown { key: Key, mods: Mods, repeat: bool },
    KeyUp { key: Key, mods: Mods },
    /// Typed text. Follows a KeyDown nobody handled; also what UniKey and the emoji panel send.
    Char(char),
    Ime(Ime),
    /// The menu key or Shift+F10 (a right click arrives as MouseUp).
    ContextMenu,

    Activated,
    Deactivated,
    Shown,
    Hidden,
    Moved,
    Resized,
    /// It is on a monitor with another scaling now.
    ScaleChanged,
    /// Alt+F4, the X, the taskbar: the app decides (nothing closes by itself).
    CloseRequested,
    Destroyed,
    /// A click elsewhere or another app in front: for a window made with `light_dismiss`.
    Dismissed,

    /// Files or text dragged over the window. Say yes with [`Data::accept`], every time.
    DragOver { data: Rc<Data>, at: Point, mods: Mods },
    DragLeave,
    Drop { data: Rc<Data>, at: Point, mods: Mods },

    /// For the whole app, with [`crate::WinId::NONE`]: one of its windows came to the front, or none is any more.
    AppActive(bool),
    /// Monitors or work areas changed.
    DisplaysChanged,
    SettingsChanged,
    /// Windows is shutting down or signing out: save now.
    SessionEnding,
}

impl Event {
    pub fn at(&self) -> Option<Point> {
        match self {
            Event::MouseMove { at, .. }
            | Event::MouseDown { at, .. }
            | Event::MouseUp { at, .. }
            | Event::Wheel { at, .. }
            | Event::DragOver { at, .. }
            | Event::Drop { at, .. } => Some(*at),
            _ => None,
        }
    }
}

/// Where the mouse is and which modifiers are down. Nothing else in the app may ask Windows for these:
/// under OPENNOTE_TEST_INPUT=1 they follow the messages received, so scripts can drive the app.
pub mod input {
    use super::*;
    use opennote_core::screen_math::PixelPoint;
    use std::sync::OnceLock;
    use windows::Win32::Foundation::POINT;
    use windows::Win32::UI::WindowsAndMessaging::GetCursorPos;

    thread_local! {
        static LAST: Cell<PixelPoint> = const { Cell::new(PixelPoint { x: 0, y: 0 }) };
        static HELD: Cell<Mods> = const { Cell::new(Mods::NONE) };
    }

    /// True when a script plays the user (OPENNOTE_TEST_INPUT=1).
    pub fn testing() -> bool {
        static TESTING: OnceLock<bool> = OnceLock::new();
        *TESTING.get_or_init(|| std::env::var_os("OPENNOTE_TEST_INPUT").is_some_and(|v| v == "1"))
    }

    /// Where the mouse is on the desktop.
    pub fn cursor() -> PixelPoint {
        let mut p = POINT::default();
        if !testing() && unsafe { GetCursorPos(&mut p) }.is_ok() {
            return PixelPoint { x: p.x, y: p.y };
        }
        LAST.get()
    }

    pub(crate) fn moved(p: PixelPoint) {
        LAST.set(p);
    }

    pub fn mods() -> Mods {
        if testing() {
            return HELD.get();
        }
        let down = |k: VIRTUAL_KEY| unsafe { GetKeyState(k.0 as i32) } < 0;
        Mods { ctrl: down(VK_CONTROL), shift: down(VK_SHIFT), alt: down(VK_MENU), win: down(VK_LWIN) || down(VK_RWIN) }
    }

    pub(crate) fn key(key: Key, down: bool) {
        let mut m = HELD.get();
        match VIRTUAL_KEY(key.0) {
            VK_CONTROL | VK_LCONTROL | VK_RCONTROL => m.ctrl = down,
            VK_SHIFT | VK_LSHIFT | VK_RSHIFT => m.shift = down,
            VK_MENU | VK_LMENU | VK_RMENU => m.alt = down,
            VK_LWIN | VK_RWIN => m.win = down,
            _ => return,
        }
        HELD.set(m);
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum Cursor {
    #[default]
    Arrow,
    Hand,
    Text,
    SizeWestEast,
    SizeNorthSouth,
    No,
}
