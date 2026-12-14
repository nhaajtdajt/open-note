//! An [`Editor`] with WPF's frame around it.

use crate::editor::{Editor, Kind, Look, Reply};
use crate::event::Event;
use crate::gfx::*;
use crate::run::WinId;

pub struct TextBox {
    pub editor: Editor,
    /// Its line at rest (hovered and in use it is blue, as in WPF) and what is behind the text.
    pub line: Color,
    pub back: Color,
    rect: Rect,
    win: WinId,
    hot: bool,
}

impl TextBox {
    pub fn new(win: WinId, kind: Kind, look: Look) -> TextBox {
        TextBox { editor: Editor::new(win, kind, look), line: Color::hex(0xABADB3), back: Color::WHITE, rect: Rect::default(), win, hot: false }
    }

    pub fn set_rect(&mut self, r: Rect) {
        self.rect = r;
        self.editor.set_rect(r.inset(snap(1.0, self.win.scale())));
    }

    pub fn rect(&self) -> Rect {
        self.rect
    }

    pub fn event(&mut self, e: &Event) -> Reply {
        let hot = match e {
            Event::MouseMove { at, .. } => self.rect.contains(*at),
            Event::MouseLeave => false,
            _ => self.hot,
        };
        if std::mem::replace(&mut self.hot, hot) != hot {
            self.win.invalidate();
        }
        self.editor.event(e)
    }

    pub fn paint(&mut self, c: &Canvas) {
        let line = match (self.editor.focused(), self.hot) {
            (true, _) => Color::hex(0x569DE5),
            (false, true) => Color::hex(0x7EB4EA),
            _ => self.line,
        };
        c.border(self.rect, 0.0, 1.0, line, self.back);
        self.editor.paint(c);
    }
}
