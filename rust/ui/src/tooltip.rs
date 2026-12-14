//! Tips under the mouse, with WPF's delays and look.

use crate::event::{input, Event};
use crate::gfx::*;
use crate::run::{self, WinId, WindowSpec};
use crate::time::{self, Anim, Ease};
use crate::Place;
use opennote_core::screen_math::{PixelPoint, PixelRect};
use std::cell::{Cell, RefCell};
use std::rc::Rc;
use windows::Win32::Foundation::POINT;
use windows::Win32::Graphics::Gdi::{GetMonitorInfoW, GetSysColor, MonitorFromPoint, COLOR_INFOBK, COLOR_INFOTEXT, MONITORINFO, MONITOR_DEFAULTTONEAREST, SYS_COLOR_INDEX};
use windows::Win32::UI::WindowsAndMessaging::{GetSystemMetrics, SM_CYCURSOR};

/// ToolTipService.InitialShowDelay and BetweenShowDelay in .NET 10.
const FIRST_MS: f64 = 1000.0;
const NEXT_MS: f64 = 100.0;
/// How long after a tip the next one comes quickly.
const QUICK_MS: f64 = 100.0;
const TIMER: &str = "ui tooltip";
const STYLE: TextStyle = TextStyle::new(SYSTEM, 12.0);

#[derive(Clone, PartialEq)]
struct Offer {
    win: WinId,
    area: Rect,
    text: String,
}

/// The one tip there can be, waiting or shown.
#[derive(Default)]
pub(crate) struct Tip {
    /// Said by the views during this MouseMove.
    next: RefCell<Option<(Rect, String)>>,
    /// What the mouse rests on.
    at: RefCell<Option<Offer>>,
    window: Cell<Option<WinId>>,
    closed: Cell<f64>,
}

impl Tip {
    pub fn offer(&self, area: Rect, text: String) {
        if !text.is_empty() {
            *self.next.borrow_mut() = Some((area, text));
        }
    }

    pub fn before(&self, id: WinId, e: &Event) {
        match e {
            Event::MouseMove { .. } => {
                self.next.take();
            }
            // A press, a key, another window: the tip goes, and only comes back for something else.
            Event::MouseDown { .. } | Event::KeyDown { .. } | Event::Wheel { .. } | Event::AppActive(false) => self.close(),
            Event::MouseLeave | Event::Hidden if self.at.borrow().as_ref().is_some_and(|a| a.win == id) => {
                self.close();
                self.at.take();
            }
            _ => {}
        }
    }

    pub fn after(&self, id: WinId) {
        if self.window.get() == Some(id) {
            return;
        }
        let next = self.next.take().map(|(area, text)| Offer { win: id, area, text });
        if *self.at.borrow() == next {
            return;
        }
        self.close();
        let wait = if time::now() - self.closed.get() < QUICK_MS { NEXT_MS } else { FIRST_MS };
        let there = next.is_some();
        *self.at.borrow_mut() = next;
        if there {
            time::timer_raw((id, TIMER), wait, Box::new(|_| run::ui().tip.open()));
        }
    }

    pub fn window_gone(&self, id: WinId) {
        if self.at.borrow().as_ref().is_some_and(|a| a.win == id) {
            self.at.take();
            self.close();
        }
    }

    fn close(&self) {
        if let Some(at) = self.at.borrow().as_ref() {
            time::cancel((at.win, TIMER));
        }
        if let Some(w) = self.window.take() {
            self.closed.set(time::now());
            w.destroy();
        }
    }

    fn open(&self) {
        let Some(offer) = self.at.borrow().clone() else { return };
        if !offer.win.visible() {
            return;
        }
        self.window.set(Some(show(&offer.text, offer.win)));
    }
}

fn system_color(i: SYS_COLOR_INDEX) -> Color {
    let c = unsafe { GetSysColor(i) };
    Color::rgb(c as u8, (c >> 8) as u8, (c >> 16) as u8)
}

fn show(text: &str, owner: WinId) -> WinId {
    let cursor = input::cursor();
    let (area, scale) = screen_at(cursor);
    factories().scale.set(scale);
    let text = Text::single(text, &STYLE);
    let size = Size::new(text.size.w + 14.0, text.size.h + 10.0); // a 1 DIP line and the padding 6,4
    let (w, h) = ((size.w * scale).ceil() as i32, (size.h * scale).ceil() as i32);
    // Under the pointer: the arrow fills about 60% of its box.
    let below = cursor.y + unsafe { GetSystemMetrics(SM_CYCURSOR) } * 6 / 10;
    let y = if below + h > area.bottom() { cursor.y - h } else { below };
    let place = PixelRect::new(cursor.x.min(area.right() - w).max(area.x), y, w, h);
    let shown = Anim::new(0.0, 1.0, 150.0, Ease::Linear);
    let spec = WindowSpec { place: Place::At(place), topmost: true, no_activate: true, click_through: true, owner: Some(owner), ..Default::default() };
    let win = spec.create_own(
        Rc::new(|_, _| false),
        Rc::new(move |c| {
            c.opacity(shown.get(), |c| {
                c.border(Rect::at(Point::default(), c.size()), 0.0, 1.0, Color::hex(0x767676), system_color(COLOR_INFOBK));
                c.text(&text, Point::new(7.0, 5.0), system_color(COLOR_INFOTEXT));
            })
        }),
    );
    win.show();
    win
}

/// The work area and the scale of the monitor at a place.
pub(crate) fn screen_at(p: PixelPoint) -> (PixelRect, f32) {
    use windows::Win32::UI::HiDpi::{GetDpiForMonitor, MDT_EFFECTIVE_DPI};
    unsafe {
        let monitor = MonitorFromPoint(POINT { x: p.x, y: p.y }, MONITOR_DEFAULTTONEAREST);
        let mut info = MONITORINFO { cbSize: size_of::<MONITORINFO>() as u32, ..Default::default() };
        let _ = GetMonitorInfoW(monitor, &mut info);
        let (mut dpi, mut same) = (96, 96);
        let _ = GetDpiForMonitor(monitor, MDT_EFFECTIVE_DPI, &mut dpi, &mut same);
        let r = info.rcWork;
        (PixelRect::new(r.left, r.top, r.right - r.left, r.bottom - r.top), dpi as f32 / 96.0)
    }
}
