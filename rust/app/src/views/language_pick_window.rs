//! Views/LanguagePickWindow.cs: the first start's language choice.

use crate::app::App;
use crate::views::View;
use opennote_core::{ui::t, AppIdentity, Language};
use opennote_ui::gfx::*;
use opennote_ui::widgets::{Button, Skin};
use opennote_ui::{Cursor, Event, Key, Mods, Place, WinId, WindowSpec};
use windows::Win32::Foundation::RECT;
use windows::Win32::UI::WindowsAndMessaging::WS_OVERLAPPEDWINDOW;

const HEADING: &str = "Language · Ngôn ngữ · 语言 · Idioma · 言語 · 언어 · Langue";
const TEXT: TextStyle = TextStyle::new(UI_TEXT, 14.0);

struct Picker {
    win: WinId,
    chosen: Option<&'static Language>,
    buttons: Vec<Button>,
    focus: usize,
    heading: Text,
}

pub(super) fn set_wpf_client_width(win: WinId, outer_width: f32) {
    // WPF measures its SizeToContent view with the sizing frame before applying NoResize.
    #[link(name = "user32")]
    extern "system" { fn AdjustWindowRectExForDpi(rect: *mut RECT, style: u32, menu: i32, ex: u32, dpi: u32) -> i32; }
    let scale = win.scale();
    let mut frame = RECT::default();
    if unsafe { AdjustWindowRectExForDpi(&mut frame, WS_OVERLAPPEDWINDOW.0, 0, 0, (96.0 * scale).round() as u32) } == 0 {
        return;
    }
    let desired = (outer_width * scale).round() as i32 - (frame.right - frame.left);
    let delta = desired - (win.size().w * scale).round() as i32;
    let mut bounds = win.bounds();
    bounds.x -= delta / 2;
    bounds.width += delta;
    win.set_bounds(bounds);
}

/// Shows the window. However it closes, it calls `App::language_picked` once, with the language chosen so far.
pub fn open(app: &mut App, suggested: &'static Language) -> WinId {
    let picker = Picker::new(suggested);
    let win = picker.win;
    app.add_view(win, Box::new(picker));
    win.show();
    win.activate();
    win
}

impl Picker {
    fn new(suggested: &'static Language) -> Self {
        let win = WindowSpec { title: AppIdentity::NAME, place: Place::Center(Size::new(360.0, 100.0)), framed: true,
            tool: false, topmost: true, back: Color::hex(0xF3F3F3), ..Default::default() }.create();
        set_wpf_client_width(win, 360.0);
        let width = win.size().w - 40.0;
        let heading = Text::new(t(HEADING), &TextStyle::new(UI_TEXT, 13.0), Fit::Wrap(width));
        let mut y = 16.0 + heading.size.h + 12.0;
        let buttons = Language::all().iter().map(|language| {
            let selected = language == suggested;
            let skin = Skin { text: TEXT.weight(if selected { SEMIBOLD } else { REGULAR }),
                padding: [12.0, 8.0, 12.0, 8.0], left: true, cursor: Cursor::Hand,
                rest: (Color::hex(if selected { 0xFFE680 } else { 0xFFFFFF }), Color::hex(0xD8D8D8)), ..Skin::classic(TEXT) };
            let mut button = Button::new(language.native_name, skin);
            button.focused = selected;
            let height = button.size().h;
            button.set_rect(Rect::new(20.0, y, width, height));
            y += height + 6.0;
            button
        }).collect();
        let mut bounds = win.bounds();
        let height = ((y + 20.0) * win.scale()).ceil() as i32 + bounds.height - (win.size().h * win.scale()).round() as i32;
        bounds.y -= (height - bounds.height) / 2;
        bounds.height = height;
        win.set_bounds(bounds);
        Self { win, chosen: Some(suggested), buttons, focus: Language::all().iter().position(|l| l == suggested).unwrap_or(0), heading }
    }

    fn input(&mut self, e: &Event) -> Option<&'static Language> {
        self.chosen?;
        if matches!(e, Event::CloseRequested | Event::Destroyed) {
            let chosen = self.chosen.take();
            self.win.destroy();
            return chosen;
        }
        if let Event::KeyDown { key: Key::TAB, mods, .. } = e {
            let count = self.buttons.len();
            self.focus = (self.focus + if mods.shift { count - 1 } else { 1 }) % count;
            for (i, button) in self.buttons.iter_mut().enumerate() { button.focused = i == self.focus; }
            self.win.invalidate();
            return None;
        }
        for (i, button) in self.buttons.iter_mut().enumerate() {
            if button.event(self.win, e) {
                self.chosen = None;
                self.win.destroy();
                return Language::all().get(i);
            }
        }
        None
    }
}

impl View for Picker {
    fn event(&mut self, app: &mut App, e: &Event) -> bool {
        if let Some(chosen) = self.input(e) { app.language_picked(chosen); }
        !matches!(e, Event::KeyDown { key: Key::ESC, mods: Mods::NONE, .. })
    }

    fn paint(&mut self, c: &Canvas) {
        c.fill_rect(Rect::at(Point::default(), c.size()), Color::hex(0xF3F3F3));
        c.text(&self.heading, Point::new(20.0, 16.0), Color::hex(0x696969));
        for button in &self.buttons { button.paint(c); }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use opennote_ui::{Event, Key, Mods};

    #[test]
    fn closing_or_picking_delivers_one_language() {
        let _pictures = super::super::help_window::picture_test();
        let vi = Language::find("vi").unwrap();
        let mut pick = Picker::new(vi);
        assert_eq!(pick.input(&Event::CloseRequested), Some(vi));
        assert_eq!(pick.input(&Event::Destroyed), None);
        let mut pick = Picker::new(vi);
        pick.input(&Event::KeyDown { key: Key::TAB, mods: Mods::NONE, repeat: false });
        assert_eq!(pick.input(&Event::KeyDown { key: Key::ENTER, mods: Mods::NONE, repeat: false }), Language::find("zh"));
        assert_eq!(pick.input(&Event::Destroyed), None);
    }

    #[test]
    fn all_languages_fit_and_keep_the_suggestion_on_close() {
        let _pictures = super::super::help_window::picture_test();
        for language in Language::all() {
            let mut pick = Picker::new(language);
            assert!(pick.buttons.iter().all(|b| b.press.rect.bottom() < pick.win.size().h));
            let pixels = draw_pixels(pick.win.size(), pick.win.scale(), |c| pick.paint(c));
            super::super::help_window::save_picture(&pixels, &format!("rust-picker-{}", language.code));
            assert_eq!(pick.input(&Event::CloseRequested), Some(language));
        }
    }
}
