//! WPF's drop-down list of a few choices.

use super::{focus_dots, Press};
use crate::event::{Button, Event, Key, Mods};
use crate::gfx::*;
use crate::menu::{fade_in, popup_shadow, SHADOW};
use crate::run::{self, Application, WinId, WindowSpec};
use crate::tooltip::screen_at;
use crate::Place;
use opennote_core::screen_math::PixelRect;
use std::any::Any;
use std::cell::Cell;
use std::rc::Rc;

type Pick = Rc<dyn Fn(&mut dyn Any, usize)>;

pub struct ComboBox {
    pub press: Press,
    pub items: Vec<String>,
    pub selected: usize,
    pub style: TextStyle,
    pub focused: bool,
    open: Rc<Cell<Option<WinId>>>,
}

impl ComboBox {
    pub fn new(items: Vec<String>, selected: usize, style: TextStyle) -> ComboBox {
        ComboBox { press: Press::default(), items, selected, style, focused: false, open: Rc::default() }
    }

    pub fn height(&self) -> f32 {
        self.style.height() + 8.0
    }

    /// `pick` gets the choice, soon after: set `selected` there. The arrow keys choose without opening the list.
    pub fn event<A: Application>(&mut self, win: WinId, e: &Event, pick: impl Fn(&mut A, usize) + 'static) {
        self.press.event(win, e);
        let pick: Pick = Rc::new(move |app, i| pick(app.downcast_mut().expect("the app that runs"), i));
        match e {
            // It opens when pressed, not when let go.
            Event::MouseDown { at, button: Button::Left, .. } if self.press.rect.contains(*at) => {
                self.press.held = false;
                win.release_mouse();
                self.focused = true;
                self.drop_down(win, pick);
            }
            Event::KeyDown { key: Key::UP | Key::DOWN, mods: Mods::ALT, .. } if self.focused => self.drop_down(win, pick),
            Event::KeyDown { key: key @ (Key::UP | Key::DOWN), mods: Mods::NONE, .. } if self.focused => {
                let to = if *key == Key::DOWN { self.selected + 1 } else { self.selected.wrapping_sub(1) };
                if to < self.items.len() {
                    run::ui().later_raw(Box::new(move |app| pick(app, to)));
                }
            }
            _ => {}
        }
    }

    fn drop_down(&self, win: WinId, pick: Pick) {
        if self.items.is_empty() {
            return;
        }
        let scale = win.scale();
        let px = |v: f32| (v * scale).round() as i32;
        let r = self.press.rect;
        let row = self.style.height() + 4.0;
        let size = Size::new(r.w, row * self.items.len() as f32 + 2.0);
        let (above, below) = (win.to_screen(r.origin()), win.to_screen(Point::new(r.x, r.bottom())));
        let tall = px(size.h + SHADOW);
        let y = if below.y + tall > screen_at(below).0.bottom() { above.y - tall } else { below.y };
        let list = Rc::new(DropDown {
            items: self.items.clone(),
            style: self.style,
            size,
            row,
            hot: Cell::new(self.selected),
            selected: self.selected,
            open: self.open.clone(),
            pick,
        });
        let spec = WindowSpec {
            place: Place::At(PixelRect::new(below.x, y, px(size.w + SHADOW), tall)),
            topmost: true,
            no_activate: true,
            light_dismiss: true,
            owner: Some(win),
            ..Default::default()
        };
        let (a, b) = (list.clone(), list.clone());
        let popup = spec.create_own(Rc::new(move |_, e| a.event(e)), Rc::new(move |c| b.paint(c)));
        self.open.set(Some(popup));
        run::ui().grab_keys(Some(Rc::new(move |_, e| list.key(e))));
        fade_in(popup);
        popup.show();
    }

    pub fn is_open(&self) -> bool {
        self.open.get().is_some()
    }

    pub fn paint(&self, c: &Canvas) {
        let r = self.press.rect.snap(c.scale());
        let (top, bottom, line, arrow) = if self.is_open() {
            (0xDAECFC, 0xC4E0FC, 0x569DE5, 0x000000)
        } else if self.press.hot {
            (0xECF4FC, 0xDCECFC, 0x7EB4EA, 0x000000)
        } else {
            (0xF0F0F0, 0xE5E5E5, 0xACACAC, 0x606060)
        };
        let shade = [(0.0, Color::hex(top)), (1.0, Color::hex(bottom))];
        c.border(r, 0.0, 1.0, Color::hex(line), Brush::Linear(Point::new(0.0, 0.0), Point::new(0.0, 1.0), &shade));
        if let Some(text) = self.items.get(self.selected) {
            c.label(text, &self.style, r.pad(7.0, 0.0, 17.0, 0.0), Align::Start, Color::BLACK);
        }
        let mark = Path::parse("F1M0,0L2.667,2.66665 5.3334,0 5.3334,-1.78168 2.6667,0.88501 0,-1.78168 0,0z");
        c.translate(r.right() - 8.5 - 2.667, r.center().y - 0.44, |c| c.fill_path(&mark, Color::hex(arrow)));
        if self.focused && !self.is_open() {
            focus_dots(c, r.inset(3.0));
        }
    }
}

/// The open list: a popup of its own.
struct DropDown {
    items: Vec<String>,
    style: TextStyle,
    size: Size,
    row: f32,
    hot: Cell<usize>,
    selected: usize,
    open: Rc<Cell<Option<WinId>>>,
    pick: Pick,
}

impl DropDown {
    fn row_at(&self, p: Point) -> Option<usize> {
        let inside = Rect::new(1.0, 1.0, self.size.w - 2.0, self.size.h - 2.0).contains(p);
        inside.then(|| (((p.y - 1.0) / self.row) as usize).min(self.items.len() - 1))
    }

    fn event(&self, e: &Event) -> bool {
        match e {
            Event::MouseMove { at, .. } => {
                if let Some(row) = self.row_at(*at) {
                    self.light(row);
                }
            }
            Event::MouseUp { at, button: Button::Left, .. } => {
                if let Some(row) = self.row_at(*at) {
                    self.choose(row);
                }
            }
            Event::Dismissed => self.close(),
            _ => {}
        }
        true
    }

    fn light(&self, row: usize) {
        if let Some(w) = self.open.get().filter(|_| self.hot.replace(row) != row) {
            w.invalidate();
        }
    }

    fn key(&self, e: &Event) -> bool {
        if let Event::KeyDown { key, .. } = e {
            let (hot, last) = (self.hot.get(), self.items.len() - 1);
            match *key {
                Key::UP => self.light(hot.saturating_sub(1)),
                Key::DOWN => self.light((hot + 1).min(last)),
                Key::HOME => self.light(0),
                Key::END => self.light(last),
                Key::ENTER | Key::SPACE => self.choose(hot),
                Key::ESC | Key::TAB => self.close(),
                _ => {}
            }
        }
        true
    }

    fn choose(&self, row: usize) {
        self.close();
        let pick = self.pick.clone();
        run::ui().later_raw(Box::new(move |app| pick(app, row)));
    }

    fn close(&self) {
        run::ui().grab_keys(None);
        if let Some(w) = self.open.take() {
            w.destroy();
        }
    }

    fn paint(&self, c: &Canvas) {
        let r = Rect::at(Point::default(), self.size);
        popup_shadow(c, r);
        c.border(r, 0.0, 1.0, Color::hex(0x646464), Color::WHITE);
        for (i, text) in self.items.iter().enumerate() {
            let b = Rect::new(1.0, 1.0 + i as f32 * self.row, r.w - 2.0, self.row);
            if i == self.hot.get() {
                let (back, line) = if i == self.selected { (Color(0x3D26A0DA), Color(0xFF26A0DA)) } else { (Color(0x1F26A0DA), Color(0xA826A0DA)) };
                c.border(b, 0.0, 1.0, line, back);
            }
            c.label(text, &self.style, b.pad(5.0, 0.0, 5.0, 0.0), Align::Start, Color::BLACK);
        }
    }
}
