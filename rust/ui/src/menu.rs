//! Popup menus that look and behave like WPF's context menus (.NET 10's default theme).

use crate::event::{Button, Cursor, Event, Key};
use crate::gfx::*;
use crate::run::{self, erase, AppFn, Application, WinId, WindowSpec};
use crate::time::{self, Anim, Ease};
use crate::tooltip::screen_at;
use crate::Place;
use opennote_core::screen_math::{PixelPoint, PixelRect};
use std::any::Any;
use std::cell::{Cell, RefCell};
use std::rc::Rc;
use windows::Win32::UI::WindowsAndMessaging::{
    SystemParametersInfoW, SPI_GETMENUDROPALIGNMENT, SPI_GETMENUSHOWDELAY, SYSTEM_PARAMETERS_INFO_ACTION, SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS,
};

const STYLE: TextStyle = TextStyle::new(SYSTEM, 12.0);
const ROW: f32 = 22.0;
const TIMER: &str = "ui menu";
const FADE: &str = "ui menu fade";
/// Room at the right and the bottom for the shadow of a menu or a drop-down list.
pub(crate) const SHADOW: f32 = 5.0;

const INK: Color = Color::BLACK;
const PALE_INK: Color = Color::hex(0x707070);
const GLYPH: Color = Color::hex(0x212121);
const HOT: (Color, Color) = (Color(0x3D26A0DA), Color(0xFF26A0DA));
const HOT_DISABLED: (Color, Color) = (Color(0x0A000000), Color(0x21000000));

/// What stands left of an item.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Icon {
    /// A character of the icon fonts and its size.
    Glyph(char, f32),
    /// A small rounded square of a color.
    Swatch(Color),
}

type PaintButton = Box<dyn Fn(&Canvas, Rect)>;
type SetSlider = Box<dyn FnMut(&mut dyn Any, f64)>;

/// One button of a row of them (the note colors).
pub struct MenuButton {
    paint: PaintButton,
    tip: String,
    action: Option<AppFn>,
}

struct Slider {
    min: f64,
    max: f64,
    value: Cell<f64>,
    label: Box<dyn Fn(f64) -> String>,
    tip: String,
    set: RefCell<SetSlider>,
}

enum Kind {
    Command,
    Separator,
    Submenu(Menu),
    /// Buttons of one size in rows, inside this width.
    Buttons(Size, f32, Vec<MenuButton>),
    Slider(Rc<Slider>),
}

/// An item of a [`Menu`].
pub struct Item {
    label: String,
    keys: String,
    kind: Kind,
    icon: Option<Icon>,
    checked: bool,
    enabled: bool,
    weight: u16,
    action: Option<AppFn>,
}

impl Item {
    fn of(label: String, kind: Kind) -> Item {
        Item { label, keys: String::new(), kind, icon: None, checked: false, enabled: true, weight: REGULAR, action: None }
    }

    /// A command: the menu closes, then `action` runs.
    pub fn new<A: Application>(label: impl Into<String>, action: impl FnOnce(&mut A) + 'static) -> Item {
        Item { action: Some(erase(action)), ..Item::of(label.into(), Kind::Command) }
    }

    /// Something to read, not to choose.
    pub fn note(label: impl Into<String>) -> Item {
        Item { enabled: false, ..Item::of(label.into(), Kind::Command) }
    }

    pub fn separator() -> Item {
        Item::of(String::new(), Kind::Separator)
    }

    pub fn submenu(label: impl Into<String>, menu: Menu) -> Item {
        Item::of(label.into(), Kind::Submenu(menu))
    }

    /// A row of buttons of one size, wrapped at `width`; a button's size includes the room around it.
    pub fn buttons(size: Size, width: f32, buttons: Vec<MenuButton>) -> Item {
        Item::of(String::new(), Kind::Buttons(size, width, buttons))
    }

    /// A slider with its label above it; `set` runs on every change and the menu stays open.
    pub fn slider<A: Application>(
        range: std::ops::RangeInclusive<f64>,
        value: f64,
        tip: impl Into<String>,
        label: impl Fn(f64) -> String + 'static,
        mut set: impl FnMut(&mut A, f64) + 'static,
    ) -> Item {
        let set: SetSlider = Box::new(move |app, v| set(app.downcast_mut().expect("the app that runs"), v));
        let slider = Slider { min: *range.start(), max: *range.end(), value: Cell::new(value), label: Box::new(label), tip: tip.into(), set: RefCell::new(set) };
        Item::of(String::new(), Kind::Slider(Rc::new(slider)))
    }

    /// The shortcut written at the right.
    pub fn keys(mut self, keys: impl Into<String>) -> Item {
        self.keys = keys.into();
        self
    }

    pub fn checked(mut self, on: bool) -> Item {
        self.checked = on;
        self
    }

    pub fn enabled(mut self, on: bool) -> Item {
        self.enabled = on;
        self
    }

    pub fn icon(mut self, icon: Icon) -> Item {
        self.icon = Some(icon);
        self
    }

    pub fn weight(mut self, weight: u16) -> Item {
        self.weight = weight;
        self
    }
}

impl MenuButton {
    /// `paint` gets the button's box; `action` runs after the menu has closed.
    pub fn new<A: Application>(tip: impl Into<String>, paint: impl Fn(&Canvas, Rect) + 'static, action: impl FnOnce(&mut A) + 'static) -> MenuButton {
        MenuButton { paint: Box::new(paint), tip: tip.into(), action: Some(erase(action)) }
    }
}

/// Where a menu opens.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum At {
    /// At the mouse.
    Mouse,
    /// At a point of the desktop (the caret, for the menu key).
    Point(PixelPoint),
    /// Below a part of the owner, or above it when there is no room.
    Below(Rect),
}

#[derive(Default)]
pub struct Menu {
    items: Vec<Item>,
}

impl Menu {
    pub fn new() -> Menu {
        Menu::default()
    }

    pub fn item(mut self, item: Item) -> Menu {
        self.items.push(item);
        self
    }

    pub fn separator(self) -> Menu {
        self.item(Item::separator())
    }

    pub fn push(&mut self, item: Item) {
        self.items.push(item);
    }

    /// Shows it. `owner` is the window it belongs to; with [`WinId::NONE`] (the tray) the menu takes the
    /// keyboard itself, so that it closes when another app is used.
    pub fn open(self, owner: WinId, at: At) {
        close();
        let (target, below) = match at {
            At::Mouse => (input_point(), true),
            At::Point(p) => (PixelRect::new(p.x, p.y, 0, 0), true),
            At::Below(r) => {
                let (a, b) = (owner.to_screen(r.origin()), owner.to_screen(Point::new(r.right(), r.bottom())));
                (PixelRect::new(a.x, a.y, b.x - a.x, b.y - a.y), false)
            }
        };
        let level = Level::make(self, owner, target, if below { Side::Corner } else { Side::Below }, true);
        LEVELS.with_borrow_mut(|l| l.push(level.clone()));
        run::ui().grab_keys(Some(Rc::new(|_, e| key(e))));
        level.win.get().show();
        if owner == WinId::NONE {
            level.win.get().activate();
        }
    }
}

fn input_point() -> PixelRect {
    let p = crate::input::cursor();
    PixelRect::new(p.x, p.y, 0, 0)
}

/// Is a menu open?
pub fn is_open() -> bool {
    LEVELS.with_borrow(|l| !l.is_empty())
}

/// Closes the open menu, if any.
pub fn close() {
    close_from(0);
}

#[derive(Clone, Copy, PartialEq)]
enum Side {
    /// A corner at the point, whichever fits.
    Corner,
    Below,
    Right,
}

/// An open menu: the first level or a submenu.
struct Level {
    win: Cell<WinId>,
    items: RefCell<Vec<Item>>,
    rows: Vec<Rect>,
    /// Widest label and widest shortcut.
    keys_width: f32,
    size: Size,
    first: bool,
    hot: Cell<Option<usize>>,
    /// The button of a row under the mouse.
    hot_cell: Cell<usize>,
    /// The item whose submenu is open.
    opened: Cell<Option<usize>>,
    sliding: Cell<Option<usize>>,
}

thread_local! {
    static LEVELS: RefCell<Vec<Rc<Level>>> = const { RefCell::new(vec![]) };
}

fn system(what: SYSTEM_PARAMETERS_INFO_ACTION) -> u32 {
    let mut v = 0u32;
    let _ = unsafe { SystemParametersInfoW(what, 0, Some((&raw mut v).cast()), SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS(0)) };
    v
}

impl Level {
    /// Sizes, places and makes it, hidden.
    fn make(menu: Menu, owner: WinId, target: PixelRect, side: Side, first: bool) -> Rc<Level> {
        let (area, scale) = screen_at(PixelPoint { x: target.x, y: target.y });
        factories().scale.set(scale);
        let width = |t: &str, w: u16| if t.is_empty() { 0.0 } else { Text::single(t, &STYLE.weight(w)).size.w };
        let round = |v| snap(v, scale);
        let line = STYLE.height();
        let content = |i: &Item| match &i.kind {
            Kind::Separator => Size::new(0.0, round(5.0)),
            Kind::Command | Kind::Submenu(_) => Size::new(width(&i.label, i.weight), round(ROW)),
            Kind::Buttons(size, w, all) => {
                let in_row = (w / size.w).max(1.0) as usize;
                Size::new(*w, all.len().div_ceil(in_row) as f32 * round(size.h) + 2.0 * round(4.0))
            }
            Kind::Slider(s) => Size::new(width(&(s.label)(s.value.get()), REGULAR).max(170.0), round(line + 26.0)),
        };
        let sizes: Vec<Size> = menu.items.iter().map(content).collect();
        let label = sizes.iter().map(|s| s.w).fold(0.0, f32::max);
        let keys_width = menu.items.iter().map(|i| width(&i.keys, REGULAR)).fold(0.0, f32::max);
        // Icon 22, gap 13, label, gap 30, shortcut, arrow 20.
        let (left, top) = (round(3.0), round(2.0) + round(1.0));
        let wide = label + keys_width + 85.0;
        let mut y = top;
        let rows: Vec<Rect> = sizes
            .iter()
            .map(|s| {
                let r = Rect::new(left, y, wide, s.h);
                y += s.h;
                r
            })
            .collect();
        let size = Size::new(wide + left * 2.0, y + top);
        let shadow = if first { SHADOW } else { 0.0 };
        let (w, h) = (((size.w + shadow) * scale).ceil() as i32, ((size.h + shadow) * scale).ceil() as i32);

        let to_left = side != Side::Right && system(SPI_GETMENUDROPALIGNMENT) != 0;
        let px = |v: f32| (v * scale).round() as i32;
        let (mut x, mut y) = match side {
            Side::Corner => (if to_left { target.x - w } else { target.x }, target.y),
            Side::Below => (if to_left { target.right() - w } else { target.x }, target.bottom()),
            Side::Right => (target.right() - px(2.0), target.y - px(3.0)),
        };
        if side == Side::Corner && x + w > area.right() {
            x = target.x - w;
        }
        if side == Side::Right && x + w > area.right() {
            x = target.x - w + px(2.0);
        }
        if side != Side::Right && y + h > area.bottom() {
            y = target.y - h;
        }
        // shortcut: a menu taller than the screen is cut at the bottom; add scrolling if one ever is.
        x = x.min(area.right() - w).max(area.x);
        y = y.min(area.bottom() - h).max(area.y);

        let level = Rc::new(Level {
            win: Cell::default(),
            items: RefCell::new(menu.items),
            rows,
            keys_width,
            size,
            first,
            hot: Cell::default(),
            hot_cell: Cell::new(usize::MAX),
            opened: Cell::default(),
            sliding: Cell::default(),
        });
        let (a, b) = (Rc::downgrade(&level), Rc::downgrade(&level));
        let spec = WindowSpec {
            title: "Open Note menu",
            place: Place::At(PixelRect::new(x, y, w, h)),
            topmost: true,
            no_activate: owner != WinId::NONE,
            light_dismiss: first,
            owner: Some(owner).filter(|o| *o != WinId::NONE),
            ..Default::default()
        };
        let win = spec.create_own(
            Rc::new(move |_, e| a.upgrade().is_some_and(|l| l.event(e))),
            Rc::new(move |c| {
                if let Some(l) = b.upgrade() {
                    l.paint(c)
                }
            }),
        );
        level.win.set(win);
        fade_in(win);
        level
    }

    fn depth(&self) -> usize {
        LEVELS.with_borrow(|l| l.iter().position(|o| std::ptr::eq(&**o, self)).unwrap_or(0))
    }

    fn at(&self, p: Point) -> Option<usize> {
        self.rows.iter().position(|r| r.contains(p)).filter(|i| !matches!(self.items.borrow()[*i].kind, Kind::Separator))
    }

    fn cell_box(&self, row: usize, cell: usize) -> Rect {
        match &self.items.borrow()[row].kind {
            Kind::Buttons(size, width, _) => {
                let in_row = (width / size.w).max(1.0) as usize;
                let r = self.rows[row];
                Rect::new(r.x + 35.0 + (cell % in_row) as f32 * size.w, r.y + 4.0 + (cell / in_row) as f32 * size.h, size.w, size.h)
            }
            _ => Rect::default(),
        }
    }

    /// The slider's box under its label.
    fn track(&self, row: usize) -> Rect {
        let r = self.rows[row];
        Rect::new(r.x + 35.0, r.bottom() - 22.0, 170.0, 18.0)
    }

    fn event(self: &Rc<Self>, e: &Event) -> bool {
        match e {
            Event::MouseMove { at, .. } => {
                if let Some(row) = self.sliding.get() {
                    self.slide(row, *at);
                    return true;
                }
                let over = self.at(*at);
                if over != self.hot.get() {
                    self.set_hot(over);
                }
                self.over_content(over, *at);
            }
            // The item of an open submenu stays lit.
            Event::MouseLeave if self.sliding.get().is_none() => self.set_hot(self.opened.get()),
            Event::MouseDown { at, button: Button::Left, .. } => {
                if let Some(row) = self.at(*at) {
                    let slider = matches!(self.items.borrow()[row].kind, Kind::Slider(_));
                    if slider && self.track(row).contains(*at) {
                        self.sliding.set(Some(row));
                        self.win.get().capture_mouse();
                        self.slide(row, *at);
                    } else if self.is_submenu(row) {
                        self.open_submenu(row, false);
                    }
                }
            }
            Event::MouseUp { at, button, .. } => {
                if self.sliding.take().is_some() {
                    self.win.get().release_mouse();
                } else if let (Some(row), Button::Left | Button::Right) = (self.at(*at), button) {
                    self.choose(row);
                }
            }
            Event::CaptureLost => self.sliding.set(None),
            Event::Dismissed => close(),
            _ => return false,
        }
        true
    }

    fn over_content(&self, row: Option<usize>, at: Point) {
        let win = self.win.get();
        let mut cell = usize::MAX;
        if let Some(row) = row {
            match &self.items.borrow()[row].kind {
                Kind::Buttons(.., all) => {
                    if let Some(i) = (0..all.len()).find(|i| self.cell_box(row, *i).contains(at)) {
                        cell = i;
                        win.set_cursor(Cursor::Hand);
                        win.tip(self.cell_box(row, i), all[i].tip.clone());
                    }
                }
                Kind::Slider(s) if self.track(row).contains(at) => win.tip(self.track(row), s.tip.clone()),
                _ => {}
            }
        }
        self.hot_cell.set(cell);
    }

    fn is_submenu(&self, row: usize) -> bool {
        let item = &self.items.borrow()[row];
        item.enabled && matches!(item.kind, Kind::Submenu(_))
    }

    fn set_hot(self: &Rc<Self>, row: Option<usize>) {
        self.hot.set(row);
        let win = self.win.get();
        win.invalidate();
        // After a moment the submenu of what is lit opens, and one of another item closes.
        let level = Rc::downgrade(self);
        let wait = system(SPI_GETMENUSHOWDELAY) as f64;
        let settle = move |_: &mut dyn Any| {
            let Some(level) = level.upgrade() else { return };
            let hot = level.hot.get();
            if hot == level.opened.get() || hot.is_none() {
                return;
            }
            close_from(level.depth() + 1);
            level.opened.set(None);
            if let Some(row) = hot.filter(|r| level.is_submenu(*r)) {
                level.open_submenu(row, false);
            }
        };
        time::timer_raw((win, TIMER), wait, Box::new(settle));
    }

    fn open_submenu(self: &Rc<Self>, row: usize, by_key: bool) {
        if self.opened.get() == Some(row) {
            return;
        }
        close_from(self.depth() + 1);
        // Lent to the submenu while it is open, and given back when it closes.
        let menu = match &mut self.items.borrow_mut()[row].kind {
            Kind::Submenu(m) => std::mem::take(m),
            _ => return,
        };
        let (win, r) = (self.win.get(), self.rows[row]);
        let (a, b) = (win.to_screen(r.origin()), win.to_screen(Point::new(r.right(), r.bottom())));
        let level = Level::make(menu, win, PixelRect::new(a.x, a.y, b.x - a.x, b.y - a.y), Side::Right, false);
        if by_key {
            level.hot.set(level.next(None, 1));
        }
        self.opened.set(Some(row));
        self.hot.set(Some(row));
        win.invalidate();
        LEVELS.with_borrow_mut(|l| l.push(level.clone()));
        level.win.get().show();
    }

    /// The next item that can be chosen, round and round.
    fn next(&self, from: Option<usize>, step: isize) -> Option<usize> {
        let items = self.items.borrow();
        let n = items.len() as isize;
        let start = from.map_or(if step > 0 { -1 } else { n }, |i| i as isize);
        (1..=n)
            .map(|k| (start + k * step).rem_euclid(n) as usize)
            .find(|i| items[*i].enabled && matches!(items[*i].kind, Kind::Command | Kind::Submenu(_)))
    }

    fn choose(self: &Rc<Self>, row: usize) {
        let action = {
            let cell = self.hot_cell.get();
            let item = &mut self.items.borrow_mut()[row];
            match &mut item.kind {
                Kind::Command if item.enabled => item.action.take(),
                Kind::Buttons(.., all) => all.get_mut(cell).and_then(|c| c.action.take()),
                _ => None,
            }
        };
        if self.is_submenu(row) {
            self.open_submenu(row, false);
        } else if let Some(action) = action {
            close();
            run::ui().later_raw(action);
        }
    }

    fn slide(&self, row: usize, at: Point) {
        let slider = match &self.items.borrow()[row].kind {
            Kind::Slider(s) => s.clone(),
            _ => return,
        };
        // The thumb is 11 wide: its middle goes to the mouse.
        let t = ((at.x - self.track(row).x - 5.5) / (170.0 - 11.0)).clamp(0.0, 1.0) as f64;
        let value = slider.min + (slider.max - slider.min) * t;
        if slider.value.replace(value) != value {
            self.win.get().invalidate();
            run::ui().later_raw(Box::new(move |app| (slider.set.borrow_mut())(app, value)));
        }
    }

    // ---------- Drawing: the parts of WPF's templates ----------

    fn paint(&self, c: &Canvas) {
        let r = Rect::at(Point::default(), self.size);
        let line = c.line_width(1.0);
        if self.first {
            popup_shadow(c, r);
            c.border(r, 0.0, 1.0, Color::hex(0x959595), Color::hex(0xF5F5F5));
            c.fill_round(Rect::new(3.0, 3.0, 28.0, r.h - 6.0), 2.0, Color::hex(0xF1F1F1));
            c.fill_rect(Rect::new(c.snap(31.0), 3.0, line, r.h - 6.0), Color::hex(0xE2E3E3));
            c.fill_rect(Rect::new(c.snap(32.0), 3.0, line, r.h - 6.0), Color::WHITE);
        } else {
            c.border(r, 0.0, 1.0, Color::hex(0x999999), Color::hex(0xF0F0F0));
            c.fill_rect(Rect::new(c.snap(32.0), 5.0, line, r.h - 10.0), Color::hex(0xA0A0A0));
        }
        for (i, item) in self.items.borrow().iter().enumerate() {
            self.paint_item(c, i, item);
        }
    }

    fn paint_item(&self, c: &Canvas, i: usize, item: &Item) {
        let r = self.rows[i];
        if let Kind::Separator = item.kind {
            return c.fill_rect(Rect::new(r.x + 30.0, r.y + 2.0, r.w - 30.0, 1.0), Color::hex(0xD7D7D7));
        }
        if self.hot.get() == Some(i) {
            let (back, line) = if item.enabled { HOT } else { HOT_DISABLED };
            c.border(r, 0.0, 1.0, line, back);
        }
        let ink = if item.enabled { INK } else { PALE_INK };
        let middle = r.center().y;
        if item.checked {
            let panel = Rect::new(r.x - 0.5, middle - 11.0, 22.0, 22.0);
            c.border(panel, 0.0, 1.0, HOT.1, HOT.0);
            let tick = Path::parse("F1M10,1.2L4.7,9.1 4.5,9.1 0,5.2 1.3,3.5 4.3,6.1 8.3,0 10,1.2z");
            c.translate(r.x + 5.5, middle - 5.5, |c| c.fill_path(&tick, if item.enabled { GLYPH } else { PALE_INK }));
        } else if let Some(icon) = item.icon {
            let b = Rect::new(r.x + 3.0, middle - 8.0, 16.0, 16.0);
            match icon {
                Icon::Glyph(g, size) => c.text(&Text::single(&g.to_string(), &TextStyle::new(ICONS, size)), b.origin(), ink),
                Icon::Swatch(color) => c.fill_round(Rect::around(b.center(), 12.0, 12.0), 3.0, color),
            }
        }
        let x = r.x + 35.0;
        let write = |text: &str, x: f32, color: Color, weight: u16| {
            let t = Text::single(text, &STYLE.weight(weight));
            c.text(&t, Point::new(x, middle - t.size.h / 2.0), color);
        };
        match &item.kind {
            Kind::Buttons(.., all) => all.iter().enumerate().for_each(|(k, cell)| (cell.paint)(c, self.cell_box(i, k))),
            Kind::Slider(s) => {
                c.text(&Text::single(&(s.label)(s.value.get()), &STYLE), Point::new(x, r.y + 2.0), ink);
                self.paint_slider(c, i, s);
            }
            _ => {
                write(&item.label, x, ink, item.weight);
                if !item.keys.is_empty() {
                    write(&item.keys, r.right() - 20.0 - self.keys_width, ink.fade(0.7), REGULAR);
                }
                if let Kind::Submenu(_) = item.kind {
                    let arrow = Path::polygon(&[Point::new(0.0, 0.0), Point::new(4.0, 3.5), Point::new(0.0, 7.0)]);
                    c.translate(r.right() - 10.0, middle - 3.5, |c| c.fill_path(&arrow, if item.enabled { GLYPH } else { PALE_INK }));
                }
            }
        }
    }

    fn paint_slider(&self, c: &Canvas, row: usize, s: &Slider) {
        let t = self.track(row);
        let y = t.center().y;
        c.border(Rect::new(t.x + 5.0, y - 2.0, 160.0, 4.0), 0.0, 1.0, Color::hex(0xD6D6D6), Color::hex(0xE7EAEA));
        let x = t.x + 159.0 * ((s.value.get() - s.min) / (s.max - s.min)) as f32;
        let held = self.sliding.get() == Some(row);
        let (back, line) = if held { (0xDAECFC, 0x569DE5) } else { (0xF0F0F0, 0xACACAC) };
        c.border(Rect::new(x, t.y, 11.0, 18.0), 0.0, 1.0, Color::hex(line), Color::hex(back));
    }
}

/// The shadow at the right and the bottom of a popup (WPF's SystemDropShadowChrome).
pub(crate) fn popup_shadow(c: &Canvas, r: Rect) {
    c.shadow(r.offset(SHADOW, SHADOW).inset(2.4), 2.0, 4.6, Color(0x71000000));
}

/// Popups fade in, as WPF's do.
pub(crate) fn fade_in(win: WinId) {
    if !time::animations_on() {
        return;
    }
    win.set_opacity(0.0);
    let shown = Anim::new(0.0, 1.0, 150.0, Ease::Linear);
    time::frames_raw(
        (win, FADE),
        Box::new(move |_| {
            win.set_opacity(shown.value() as f32);
            shown.running()
        }),
    );
}

fn close_from(depth: usize) {
    let gone: Vec<_> = LEVELS.with_borrow_mut(|l| if l.len() > depth { l.drain(depth..).collect() } else { vec![] });
    if depth == 0 && !gone.is_empty() {
        run::ui().grab_keys(None);
    }
    for level in gone.iter().rev() {
        level.win.get().destroy();
    }
    if let (Some(closed), Some(parent)) = (gone.first(), depth.checked_sub(1).and_then(|d| LEVELS.with_borrow(|l| l.get(d).cloned()))) {
        if let Some(row) = parent.opened.take() {
            parent.items.borrow_mut()[row].kind = Kind::Submenu(Menu { items: closed.items.take() });
        }
        parent.win.get().invalidate();
    }
}

/// Keys while a menu is open: all of them are the menu's.
fn key(e: &Event) -> bool {
    let Event::KeyDown { key, .. } = e else { return true };
    let Some(level) = LEVELS.with_borrow(|l| l.last().cloned()) else { return false };
    let hot = level.hot.get();
    let depth = level.depth();
    match *key {
        Key::UP | Key::DOWN => level.hot.set(level.next(hot, if *key == Key::DOWN { 1 } else { -1 })),
        Key::HOME => level.hot.set(level.next(None, 1)),
        Key::END => level.hot.set(level.next(None, -1)),
        Key::ENTER | Key::SPACE | Key::RIGHT => match hot {
            Some(row) if level.is_submenu(row) => level.open_submenu(row, true),
            Some(row) if *key != Key::RIGHT => level.choose(row),
            _ => {}
        },
        Key::LEFT if depth > 0 => close_from(depth),
        Key::ESC => close_from(depth),
        Key::ALT | Key::F10 => close(),
        _ => {}
    }
    if level.win.get().exists() {
        level.win.get().invalidate();
    }
    true
}
