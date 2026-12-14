//! Things to press.

use super::focus_dots;
use crate::event::{self, Cursor, Event, Key, Mods};
use crate::gfx::*;
use crate::run::WinId;

/// The pressing itself, without a look: a part of a window that can be hovered and clicked. Buttons are made
/// of it; use it alone for anything drawn by hand.
#[derive(Clone, Copy, Default, Debug)]
pub struct Press {
    pub rect: Rect,
    /// The mouse is over it.
    pub hot: bool,
    /// Pressed and not let go.
    pub held: bool,
}

impl Press {
    pub fn at(rect: Rect) -> Press {
        Press { rect, ..Default::default() }
    }

    /// True when it was clicked: pressed and let go over it.
    pub fn event(&mut self, win: WinId, e: &Event) -> bool {
        let before = (self.hot, self.held);
        let mut clicked = false;
        match e {
            // While something else holds the mouse nothing lights up.
            Event::MouseMove { at, .. } => self.hot = self.rect.contains(*at) && (self.held || !win.has_mouse()),
            Event::MouseLeave => self.hot = false,
            Event::CaptureLost => self.held = false,
            Event::MouseDown { at, button: event::Button::Left, .. } if self.rect.contains(*at) => {
                (self.hot, self.held) = (true, true);
                win.capture_mouse();
            }
            Event::MouseUp { at, button: event::Button::Left, .. } if self.held => {
                self.held = false;
                win.release_mouse();
                clicked = self.rect.contains(*at);
            }
            _ => {}
        }
        if before != (self.hot, self.held) {
            win.invalidate();
        }
        clicked
    }
}

/// The colors and shape of a button with a label.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Skin {
    pub text: TextStyle,
    pub ink: Color,
    /// Background and line at rest, hovered and held.
    pub rest: (Color, Color),
    pub hot: (Color, Color),
    pub held: (Color, Color),
    pub corner: f32,
    /// Width of the line around it (0: none).
    pub width: f32,
    /// Left, top, right, bottom.
    pub padding: [f32; 4],
    /// The line it gets when the keyboard is on it; otherwise WPF's dots.
    pub focus_line: Option<Color>,
    pub cursor: Cursor,
    /// Label at the left instead of the middle.
    pub left: bool,
}

impl Skin {
    /// The yellow button: 7 round, no line.
    pub const fn yellow(text: TextStyle) -> Skin {
        let hot = (Color::hex(0xFBDB5C), Color::CLEAR);
        Skin {
            text,
            ink: Color::BLACK,
            rest: (Color::hex(0xFFE680), Color::CLEAR),
            hot,
            held: hot,
            corner: 7.0,
            width: 0.0,
            padding: [16.0, 7.0, 16.0, 7.0],
            focus_line: None,
            cursor: Cursor::Hand,
            left: false,
        }
    }

    /// The white one beside it.
    pub const fn white(text: TextStyle) -> Skin {
        let line = Color::hex(0xD0D0D0);
        let hot = (Color::hex(0xF0F0F0), line);
        Skin { rest: (Color::WHITE, line), hot, held: hot, width: 1.0, ..Skin::yellow(text) }
    }

    /// WPF's own button.
    pub const fn classic(text: TextStyle) -> Skin {
        Skin {
            rest: (Color::hex(0xDDDDDD), Color::hex(0x707070)),
            hot: (Color::hex(0xBEE6FD), Color::hex(0x3C7FB1)),
            held: (Color::hex(0xC4E5F6), Color::hex(0x2C628B)),
            corner: 0.0,
            width: 1.0,
            padding: [1.0, 1.0, 1.0, 1.0],
            cursor: Cursor::Arrow,
            ..Skin::yellow(text)
        }
    }
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum ButtonLook {
    /// A character of the icon fonts; hovering washes it with its own color (App.xaml's IconButton).
    Icon { size: f32, ink: Color },
    Label(Skin),
}

#[derive(Clone, Debug)]
pub struct Button {
    pub press: Press,
    pub text: String,
    pub look: ButtonLook,
    pub enabled: bool,
    /// The keyboard is on it: Space and Enter press it.
    pub focused: bool,
    pub tip: String,
}

impl Button {
    pub fn new(text: impl Into<String>, skin: Skin) -> Button {
        Button { press: Press::default(), text: text.into(), look: ButtonLook::Label(skin), enabled: true, focused: false, tip: String::new() }
    }

    pub fn icon(glyph: char, size: f32, ink: Color, tip: impl Into<String>) -> Button {
        let look = ButtonLook::Icon { size, ink };
        Button { press: Press::default(), text: glyph.into(), look, enabled: true, focused: false, tip: tip.into() }
    }

    /// The size of its label with the padding around it.
    pub fn size(&self) -> Size {
        match &self.look {
            ButtonLook::Icon { .. } => Size::new(26.0, 22.0),
            ButtonLook::Label(s) => {
                let t = Text::single(&self.text, &s.text).size;
                Size::new(t.w + s.padding[0] + s.padding[2] + s.width * 2.0, t.h + s.padding[1] + s.padding[3] + s.width * 2.0)
            }
        }
    }

    pub fn set_rect(&mut self, r: Rect) {
        self.press.rect = r;
    }

    /// True when it was clicked or pressed with the keyboard.
    pub fn event(&mut self, win: WinId, e: &Event) -> bool {
        if !self.enabled {
            return false;
        }
        if let Event::KeyDown { key: Key::ENTER | Key::SPACE, mods: Mods::NONE, .. } = e {
            return self.focused;
        }
        let clicked = self.press.event(win, e);
        if self.press.hot && matches!(e, Event::MouseMove { .. }) {
            if let ButtonLook::Label(s) = &self.look {
                win.set_cursor(s.cursor);
            }
            win.tip(self.press.rect, self.tip.clone());
        }
        clicked
    }

    pub fn paint(&self, c: &Canvas) {
        let r = self.press.rect;
        let (hot, held) = (self.press.hot && self.enabled, self.press.held && self.press.hot);
        match &self.look {
            ButtonLook::Icon { size, ink } => {
                if hot {
                    c.fill_round(r.snap(c.scale()), 5.0, ink.fade(if held { 0.22 } else { 0.12 }));
                }
                c.centered(&self.text, &TextStyle::new(ICONS, *size), r.center(), *ink);
            }
            ButtonLook::Label(s) => c.opacity(if self.enabled { 1.0 } else { 0.5 }, |c| {
                let (back, line) = if held { s.held } else if hot { s.hot } else { s.rest };
                match s.focus_line.filter(|_| self.focused) {
                    Some(focus) => c.border(r, s.corner, s.width.max(1.0), focus, back),
                    None => c.border(r, s.corner, s.width, line, back),
                }
                let [left, top, right, bottom] = s.padding;
                // The label has the size it asked for; only a rounding may make the box a hair narrower.
                let inner = r.inset(s.width).pad(left, top, right, bottom);
                let text = Text::single(&self.text, &s.text);
                let x = if s.left { inner.x } else { inner.center().x - text.size.w / 2.0 };
                c.text(&text, Point::new(x, inner.center().y - text.size.h / 2.0), s.ink);
                if self.focused && s.focus_line.is_none() {
                    focus_dots(c, r.inset(2.0));
                }
            }),
        }
    }
}

/// WPF's check box: a 15 DIP square, then its label.
#[derive(Clone, Debug)]
pub struct CheckBox {
    pub press: Press,
    pub text: String,
    pub style: TextStyle,
    pub ink: Color,
    pub checked: bool,
    pub enabled: bool,
    pub focused: bool,
    pub cursor: Cursor,
}

impl CheckBox {
    pub fn new(text: impl Into<String>, style: TextStyle, checked: bool) -> CheckBox {
        CheckBox { press: Press::default(), text: text.into(), style, ink: Color::BLACK, checked, enabled: true, focused: false, cursor: Cursor::Arrow }
    }

    pub fn size(&self) -> Size {
        let t = Text::single(&self.text, &self.style).size;
        Size::new(t.w + 21.0, (t.h - 1.0).max(17.0))
    }

    /// True when it was ticked or unticked just now.
    pub fn event(&mut self, win: WinId, e: &Event) -> bool {
        let by_key = self.focused && matches!(e, Event::KeyDown { key: Key::SPACE, mods: Mods::NONE, .. });
        let toggled = self.enabled && (self.press.event(win, e) || by_key);
        if self.enabled && self.press.hot && matches!(e, Event::MouseMove { .. }) {
            win.set_cursor(self.cursor);
        }
        if toggled {
            self.checked = !self.checked;
            win.invalidate();
        }
        toggled
    }

    pub fn paint(&self, c: &Canvas) {
        let r = self.press.rect;
        let (back, line, tick) = match () {
            _ if !self.enabled => (0xE6E6E6, 0xBCBCBC, 0x707070),
            _ if self.press.held && self.press.hot => (0xD9ECFF, 0x3C77DD, 0x212121),
            _ if self.press.hot => (0xF3F9FF, 0x5593FF, 0x212121),
            _ => (0xFFFFFF, 0x707070, 0x212121),
        };
        let square = Rect::new(r.x + 1.0, r.y + 1.0, 13.8, 13.0).snap(c.scale());
        c.border(square, 0.0, 1.0, Color::hex(line), Color::hex(back));
        if self.checked {
            let mark = Path::parse("F1M9.97498,1.22334L4.6983,9.09834 4.52164,9.09834 0,5.19331 1.27664,3.52165 4.255,6.08833 8.33331,1.52588E-05 9.97498,1.22334z");
            c.translate(square.x + 1.8, square.y + 1.8, |c| c.fill_path(&mark, Color::hex(tick)));
        }
        let text = Text::single(&self.text, &self.style);
        c.text(&text, Point::new(r.x + 19.0, r.y - 1.0), if self.enabled { self.ink } else { Color::hex(0x838383) });
        if self.focused {
            focus_dots(c, Rect::new(r.x + 17.0, r.y - 1.0, text.size.w + 4.0, text.size.h + 2.0));
        }
    }
}
