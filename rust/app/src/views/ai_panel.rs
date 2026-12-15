//! Views/AiPanel.xaml + .xaml.cs + AiPanelText.cs: the "Check with AI" popup (loading, two suggestions, or an error).

use crate::app::App;
use crate::views::View;
use opennote_core::{ui::t, Correction, Verdict};
use opennote_ui::editor::{Editor, Kind, Look, Reply};
use opennote_ui::gfx::*;
use opennote_ui::widgets::{self, BarLook, Button, ScrollBar, Skin};
use opennote_ui::{outside, time, Event, Key, Mods, PixelRect, Place, WinId, WindowSpec};
use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::{Rc, Weak};

type ChooseSuggestion = dyn Fn(&mut App, &str);

const TEXT: TextStyle = TextStyle::new(UI_TEXT, 13.0).display();
const SMALL: TextStyle = TextStyle::new(UI_TEXT, 11.5).display();
const DETAIL: TextStyle = TextStyle::new(UI_TEXT, 12.0).display();
const INK: Color = Color::hex(0x1F1F1F);
const BODY_TOP: f32 = 51.0;
const FRAME: f32 = 76.0;

thread_local! {
    static PANELS: RefCell<HashMap<WinId, Weak<RefCell<Panel>>>> = RefCell::new(HashMap::new());
}

/// What the popup tells its note. Each is called with the app, outside any other call into the panel.
pub struct Actions {
    /// One of the two versions was picked (the note decides whether the popup closes).
    pub chosen: Box<ChooseSuggestion>,
    pub retry: Box<dyn Fn(&mut App)>,
    /// The popup is gone (a click elsewhere, Esc, the x, or `WinId::destroy`).
    pub closed: Box<dyn Fn(&mut App)>,
}

/// Shows the popup, loading, below `at` (the end of the checked text, in pixels; 10 DIPs to the left, above it when there
/// is no room), as WPF's Popup with Placement=Bottom and StaysOpen=False does. Written in the display language.
pub fn open(app: &mut App, owner: WinId, at: PixelRect, actions: Actions) -> WinId {
    let scale = owner.scale();
    let bounds = popup_bounds(at, (400.0 * scale).round() as i32, (107.0 * scale).ceil() as i32, (10.0 * scale).round() as i32, work_area(owner));
    let win = WindowSpec { title: t("Check with AI"), place: Place::At(bounds), owner: Some(owner), no_activate: true, light_dismiss: true,
        topmost: true, ..Default::default() }.create();
    let panel = Rc::new(RefCell::new(Panel::new(win, owner, at)));
    PANELS.with(|all| all.borrow_mut().insert(win, Rc::downgrade(&panel)));
    panel.borrow_mut().arrange();
    app.add_view(win, Box::new(PanelView { panel, actions: Rc::new(actions) }));
    win.show();
    win
}

pub fn show_loading(_app: &mut App, panel: WinId) {
    with_panel(panel, |p| {
        p.mode = Mode::Loading;
        p.since = time::now();
        p.focus(Focus::None);
        p.arrange();
    });
}

pub fn show_result(_app: &mut App, panel: WinId, c: &Correction, can_replace: bool) {
    with_panel(panel, |p| {
        p.mode = Mode::Result;
        p.result = c.clone();
        for (editor, text) in p.editors.iter_mut().zip([&c.your_meaning, &c.minimal, &c.natural]) {
            editor.set_text(text);
        }
        for button in &mut p.choose {
            button.text = t(if can_replace { "Use this" } else { "Copy" }).into();
        }
        p.focus(Focus::UseMinimal);
        p.arrange();
        p.reveal_focus();
        p.win.focus();
    });
}

pub fn show_error(_app: &mut App, panel: WinId, message: &str) {
    with_panel(panel, |p| {
        p.mode = Mode::Error;
        p.error = message.into();
        p.focus(Focus::None);
        p.arrange();
    });
}

fn with_panel(win: WinId, update: impl FnOnce(&mut Panel)) {
    let panel = PANELS.with(|all| all.borrow().get(&win).and_then(Weak::upgrade));
    if let Some(panel) = panel.filter(|_| win.exists()) {
        update(&mut panel.borrow_mut());
    }
}

#[derive(Clone, Copy, PartialEq)]
enum Mode { Loading, Result, Error }

#[derive(Clone, Copy, PartialEq)]
enum Focus { None, Meaning, Minimal, UseMinimal, Natural, UseNatural, Retry }

enum Action { None, Chosen(String), Retry, Closed }

struct Label { text: Text, at: Point, ink: Color }

struct Panel {
    win: WinId,
    owner: WinId,
    at: PixelRect,
    mode: Mode,
    result: Correction,
    error: String,
    since: f64,
    close: Button,
    choose: [Button; 2],
    retry: Button,
    editors: [Editor; 3],
    focus: Focus,
    space: Focus,
    bar: ScrollBar,
    viewport: Rect,
    height: f32,
    width: f32,
    cards: [Rect; 3],
    badge: Option<(Rect, Color)>,
    labels: Vec<Label>,
    progress: Rect,
}

impl Panel {
    fn new(win: WinId, owner: WinId, at: PixelRect) -> Self {
        let skin = Skin { ink: INK, padding: [12.0, 4.0, 12.0, 4.0], focus_line: Some(Color::hex(0x8A6A00)), ..Skin::yellow(TEXT) };
        let editors = std::array::from_fn(|_| {
            let mut e = Editor::new(win, Kind::Plain, Look { ink: INK, wrap: true, ..Look::plain(TEXT) });
            e.read_only = true;
            e
        });
        Self {
            win, owner, at, mode: Mode::Loading, result: Correction::default(), error: String::new(), since: time::now(),
            close: Button::icon('\u{E8BB}', 10.0, Color::hex(0x555555), t("Close (Esc)")),
            choose: std::array::from_fn(|_| Button::new(t("Use this"), skin)), retry: Button::new(t("Try again"), skin),
            editors, focus: Focus::None, space: Focus::None, bar: ScrollBar::new(BarLook::Classic, false),
            viewport: Rect::default(), height: 0.0, width: 400.0, cards: [Rect::default(); 3], badge: None,
            labels: Vec::new(), progress: Rect::default(),
        }
    }

    fn focus(&mut self, focus: Focus) {
        self.focus = focus;
        self.space = Focus::None;
        for (editor, target) in self.editors.iter_mut().zip([Focus::Meaning, Focus::Minimal, Focus::Natural]) {
            editor.set_focus(focus == target);
        }
        for (button, target) in self.choose.iter_mut().zip([Focus::UseMinimal, Focus::UseNatural]) {
            button.focused = focus == target;
        }
        self.retry.focused = focus == Focus::Retry;
        self.win.invalidate();
    }

    fn label(&mut self, text: &str, style: TextStyle, x: f32, y: f32, width: f32, ink: Color) -> f32 {
        let text = Text::new(text, &style, Fit::Wrap(width.max(0.0)));
        let height = text.size.h;
        self.labels.push(Label { text, at: Point::new(x, y), ink });
        height
    }

    fn suggestion(&mut self, index: usize, x: f32, y: f32, width: f32) -> f32 {
        let editor = &mut self.editors[index];
        editor.set_rect(Rect::new(x - 2.0, y, width + 2.0, 100_000.0));
        let height = editor.content_height().min(160.0);
        editor.set_rect(Rect::new(x - 2.0, y, width + 2.0, height));
        height
    }

    fn result_layout(&mut self, width: f32, top: f32) -> f32 {
        self.labels.clear();
        self.cards = [Rect::default(); 3];
        self.badge = None;
        let c = self.result.clone();
        let [review, natural, meaning, comment, natural_meaning, changes] = result_parts(&c);
        let (x, inner) = (35.0, (width - 20.0).max(0.0));
        let mut y = top;
        if review {
            let start = y;
            y += 8.0;
            let (title, badge) = (t(if c.translated { "Translation note" } else { "Your sentence means" }), verdict(c.verdict));
            let title_height = Text::single(title, &SMALL).size.h;
            let row_height = badge.map_or(title_height, |(label, _, _)| Text::single(t(label), &SMALL.weight(SEMIBOLD)).size.h + 3.0);
            self.label(title, SMALL, x, y + (row_height - title_height) / 2.0, inner, Color::hex(0x6B6B6B));
            if let Some((label, back, ink)) = badge {
                let text = Text::single(t(label), &SMALL.weight(SEMIBOLD));
                let r = Rect::new(x + inner - text.size.w - 18.0, y, text.size.w + 18.0, row_height);
                self.labels.push(Label { text, at: Point::new(r.x + 9.0, r.y + 1.0), ink });
                self.badge = Some((r, back));
            }
            y += row_height;
            if meaning {
                y += 4.0;
                y += self.suggestion(0, x, y, inner) + 2.0;
            }
            if comment {
                y += self.label(&c.comment, TEXT, x, y, inner, Color::hex(0x3A3A3A));
            }
            y += 8.0;
            self.cards[0] = Rect::new(25.0, start, width, y - start);
            y += 8.0;
        }
        for (index, visible) in [true, natural].into_iter().enumerate() {
            if !visible { continue; }
            let start = y;
            y += 8.0;
            let key = match (index, c.translated) {
                (0, false) => "Closest to your wording",
                (0, true) => "Translation, close to your wording",
                (_, false) => "More natural",
                (_, true) => "Translation, as a native would say it",
            };
            y += self.label(t(key), SMALL, x, y, inner, Color::hex(0x6B6B6B)) + 3.0;
            y += self.suggestion(index + 1, x, y, inner) + 8.0;
            if index == 1 && natural_meaning {
                y -= 2.0;
                y += self.label(&format!("{}{}", t("Meaning: "), c.natural_meaning), DETAIL, x, y, inner, Color::hex(0x5E5E5E)) + 8.0;
            }
            let size = pill_size(&self.choose[index]);
            self.choose[index].set_rect(Rect::at(Point::new(x, y), size));
            y += size.h + 8.0;
            self.cards[index + 1] = Rect::new(25.0, start, width, y - start);
            y += 8.0;
        }
        if changes {
            y += self.label(&c.changes, DETAIL, 25.0, y, width, Color::hex(0x5E5E5E));
        }
        y - top
    }

    fn arrange(&mut self) {
        with_scale(self.win.scale(), || self.arrange_at_scale());
    }

    fn arrange_at_scale(&mut self) {
        let (scale, area) = (self.win.scale(), work_area(self.owner));
        let width_px = ((400.0 * scale).round() as i32).min(area.width.max(1));
        self.width = width_px as f32 / scale;
        let width = (self.width - 50.0).max(0.0);
        let max_body = (area.height as f32 / scale - FRAME).max(0.0);
        self.labels.clear();
        self.cards = [Rect::default(); 3];
        self.badge = None;
        let body = match self.mode {
            Mode::Loading => {
                let h = self.label(t("Asking the AI…"), TEXT, 25.0, BODY_TOP, width, Color::hex(0x666666));
                self.progress = Rect::new(25.0, BODY_TOP + h + 8.0, width, 3.0);
                h + 13.0
            }
            Mode::Error => {
                let message = self.error.clone();
                let h = self.label(&message, TEXT, 25.0, BODY_TOP, width, Color::hex(0x9A3412));
                let size = pill_size(&self.retry);
                self.retry.set_rect(Rect::at(Point::new(25.0, BODY_TOP + h + 10.0), size));
                h + 10.0 + size.h
            }
            Mode::Result => {
                let mut extent = self.result_layout(width, BODY_TOP);
                let view = extent.min(520.0).min(max_body);
                let narrow = extent > view;
                if narrow { extent = self.result_layout((width - 17.0).max(0.0), BODY_TOP); }
                (self.bar.extent, self.bar.view) = (extent, view);
                self.bar.set(self.bar.value);
                self.result_layout((width - if narrow { 17.0 } else { 0.0 }).max(0.0), BODY_TOP - self.bar.value);
                self.bar.rect = Rect::new(25.0 + width - 17.0, BODY_TOP, 17.0, view);
                view
            }
        };
        self.viewport = Rect::new(25.0, BODY_TOP, width, body.min(max_body));
        self.height = FRAME + body.min(max_body);
        self.close.set_rect(Rect::new(self.width - 51.0, 21.0, 26.0, 22.0));
        let bounds = popup_bounds(self.at, width_px, (self.height * scale).ceil() as i32, (10.0 * scale).round() as i32, area);
        if bounds != self.win.bounds() { self.win.set_bounds(bounds); }
        self.win.invalidate();
    }

    fn reveal_focus(&mut self) {
        let r = match self.focus {
            Focus::Meaning => self.editors[0].rect(),
            Focus::Minimal => self.editors[1].rect(),
            Focus::Natural => self.editors[2].rect(),
            Focus::UseMinimal => self.choose[0].press.rect,
            Focus::UseNatural => self.choose[1].press.rect,
            _ => return,
        };
        let scroll = if r.y < self.viewport.y { r.y - self.viewport.y } else { (r.bottom() - self.viewport.bottom()).max(0.0) };
        if scroll != 0.0 {
            self.bar.set(self.bar.value + scroll);
            self.arrange();
        }
    }

    fn tab(&mut self, back: bool) {
        let [_, natural, meaning, _, _, _] = result_parts(&self.result);
        let order = match self.mode {
            Mode::Loading => Vec::new(),
            Mode::Error => vec![Focus::Retry],
            Mode::Result => {
                let mut order = Vec::new();
                if meaning { order.push(Focus::Meaning); }
                order.extend([Focus::Minimal, Focus::UseMinimal]);
                if natural { order.extend([Focus::Natural, Focus::UseNatural]); }
                order
            }
        };
        if order.is_empty() { return; }
        let next = order.iter().position(|f| *f == self.focus).map_or(if back { order.len() - 1 } else { 0 }, |i| {
            if back { (i + order.len() - 1) % order.len() } else { (i + 1) % order.len() }
        });
        self.focus(order[next]);
        self.arrange();
        self.reveal_focus();
        self.win.focus();
    }

    fn choose_focused(&self) -> Action {
        match self.focus {
            Focus::UseMinimal => Action::Chosen(self.result.minimal.clone()),
            Focus::UseNatural => Action::Chosen(self.result.natural.clone()),
            Focus::Retry => Action::Retry,
            _ => Action::None,
        }
    }

    fn event(&mut self, e: &Event) -> (bool, Action) {
        match e {
            Event::Destroyed => {
                PANELS.with(|all| all.borrow_mut().remove(&self.win));
                if self.owner.active() && !self.owner.has_focus() { self.owner.focus(); }
                return (true, Action::Closed);
            }
            Event::Dismissed | Event::CloseRequested | Event::KeyDown { key: Key::ESC, .. } => {
                self.win.destroy();
                return (true, Action::None);
            }
            Event::ScaleChanged => self.arrange(),
            Event::KeyDown { key: Key::TAB, mods: Mods::NONE | Mods::SHIFT, .. } => {
                self.tab(matches!(e, Event::KeyDown { mods: Mods::SHIFT, .. }));
                return (true, Action::None);
            }
            Event::KeyDown { key: Key::SPACE, mods: Mods::NONE, .. }
                if matches!(self.focus, Focus::UseMinimal | Focus::UseNatural | Focus::Retry) => {
                self.space = self.focus;
                return (true, Action::None);
            }
            Event::KeyUp { key: Key::SPACE, .. } if self.space != Focus::None => {
                let same = self.space == self.focus;
                self.space = Focus::None;
                return (true, if same { self.choose_focused() } else { Action::None });
            }
            _ => {}
        }
        if self.close.event(self.win, e) {
            self.win.destroy();
            return (true, Action::None);
        }
        let within = e.at().is_none_or(|at| self.viewport.contains(at));
        if self.mode == Mode::Result && self.bar.max() > 0.0 && self.bar.event(self.win, e) {
            self.arrange();
            return (true, Action::None);
        }
        if let Event::MouseDown { at, button: opennote_ui::Button::Left, .. } = e {
            if within {
                let mut focus = Focus::None;
                if self.mode == Mode::Error && self.retry.press.rect.contains(*at) { focus = Focus::Retry; }
                if self.mode == Mode::Result {
                    let [_, natural, meaning, _, _, _] = result_parts(&self.result);
                    for (i, shown, target) in [(0, meaning, Focus::Meaning), (1, true, Focus::Minimal), (2, natural, Focus::Natural)] {
                        if shown && self.editors[i].rect().contains(*at) { focus = target; }
                    }
                    for (i, shown, target) in [(0, true, Focus::UseMinimal), (1, natural, Focus::UseNatural)] {
                        if shown && self.choose[i].press.rect.contains(*at) { focus = target; }
                    }
                }
                if focus != Focus::None {
                    self.focus(focus);
                    self.arrange();
                    self.win.focus();
                }
            }
        }
        if within || self.win.has_mouse() || matches!(e, Event::MouseLeave | Event::CaptureLost) {
            match self.mode {
                Mode::Error if self.retry.event(self.win, e) => return (true, Action::Retry),
                Mode::Result => {
                    let [_, natural, meaning, _, _, _] = result_parts(&self.result);
                    if self.choose[0].event(self.win, e) { return (true, Action::Chosen(self.result.minimal.clone())); }
                    if natural && self.choose[1].event(self.win, e) { return (true, Action::Chosen(self.result.natural.clone())); }
                    for (i, shown) in [meaning, true, natural].into_iter().enumerate() {
                        if !shown { continue; }
                        let reply = self.editors[i].event(e);
                        if let Reply::DragOut(data) = reply {
                            let win = self.win;
                            outside(move || data.drag(), move |_: &mut App, effect| with_panel(win, |p| p.editors[i].drag_finished(effect)));
                            return (true, Action::None);
                        }
                        if reply.handled() { return (true, Action::None); }
                    }
                    if let Event::Wheel { notches, horizontal: false, .. } = e {
                        self.bar.set(self.bar.value - 48.0 * notches);
                        self.arrange();
                        return (true, Action::None);
                    }
                }
                _ => {}
            }
        }
        (false, Action::None)
    }

    fn paint(&mut self, c: &Canvas) {
        let r = Rect::new(10.0, 10.0, self.width - 20.0, self.height - 20.0);
        c.shadow(r.offset(0.0, 4.0), 12.0, 18.0, Color::BLACK.fade(0.22));
        c.border(r, 12.0, 1.0, Color(0x24000000), Color::hex(0xFCFCFA));
        let title = t("Check with AI").replace("AI で", "AIで");
        c.label(&title, &TEXT.weight(SEMIBOLD), Rect::new(25.0, 21.0, self.width - 76.0, 22.0), Align::Start, INK);
        self.close.paint(c);
        c.clip(self.viewport, |c| {
            if self.mode == Mode::Result {
                for card in self.cards { c.fill_round(card, 8.0, Color::hex(0xF2F1EC)); }
                if let Some((r, ink)) = self.badge { c.fill_round(r, 9.0, ink); }
            }
            for label in &self.labels { c.text(&label.text, label.at, label.ink); }
            match self.mode {
                Mode::Loading => widgets::waiting(c, self.progress, self.since, Color::hex(0xD9A400), Color(0x14000000)),
                Mode::Error => self.retry.paint(c),
                Mode::Result => {
                    let [_, natural, meaning, _, _, _] = result_parts(&self.result);
                    for (editor, shown) in self.editors.iter_mut().zip([meaning, true, natural]) {
                        if shown { editor.paint(c); }
                    }
                    self.choose[0].paint(c);
                    if natural { self.choose[1].paint(c); }
                    if self.bar.max() > 0.0 { self.bar.paint(c); }
                }
            }
        });
    }
}

struct PanelView { panel: Rc<RefCell<Panel>>, actions: Rc<Actions> }

impl View for PanelView {
    fn event(&mut self, app: &mut App, e: &Event) -> bool {
        let (handled, action) = self.panel.borrow_mut().event(e);
        match action {
            Action::Chosen(text) => (self.actions.chosen)(app, &text),
            Action::Retry => (self.actions.retry)(app),
            Action::Closed => (self.actions.closed)(app),
            Action::None => {}
        }
        handled
    }

    fn paint(&mut self, c: &Canvas) { self.panel.borrow_mut().paint(c); }
}

fn pill_size(button: &Button) -> Size {
    let size = button.size();
    let border = if button.focused { 2.0 } else { 0.0 };
    Size::new(size.w + border, size.h + border)
}

fn verdict(verdict: Verdict) -> Option<(&'static str, Color, Color)> {
    let (label, back, ink) = match verdict {
        Verdict::Unknown => return None,
        Verdict::Good => ("Correct and natural", 0xDDF3E1, 0x1E6B34),
        Verdict::Unnatural => ("Not natural yet", 0xFFF0C2, 0x7A5B00),
        Verdict::Errors => ("Has mistakes", 0xFFE0D0, 0x9A3412),
        Verdict::WrongMeaning => ("Wrong meaning", 0xFBD5D5, 0x9B1C1C),
    };
    Some((label, Color::hex(back), Color::hex(ink)))
}

fn work_area(owner: WinId) -> PixelRect {
    let note = owner.bounds();
    opennote_platform::displays::work_areas().into_iter().map(|r| PixelRect::new(r.x, r.y, r.width, r.height)).min_by_key(|r| {
        let dx = (r.x as i64 - note.right() as i64).max(note.x as i64 - r.right() as i64).max(0);
        let dy = (r.y as i64 - note.bottom() as i64).max(note.y as i64 - r.bottom() as i64).max(0);
        (-r.intersect(&note).area(), dx.saturating_mul(dx).saturating_add(dy.saturating_mul(dy)))
    }).unwrap_or(PixelRect::new(note.x, note.y, 1920, 1080))
}

fn popup_bounds(at: PixelRect, width: i32, height: i32, offset: i32, area: PixelRect) -> PixelRect {
    let width = width.max(1).min(area.width.max(1));
    let height = height.max(1).min(area.height.max(1));
    let x = at.x.saturating_sub(offset).clamp(area.x, area.x.saturating_add(area.width.max(1) - width));
    let below = at.y.saturating_add(at.height);
    let y = if below.saturating_add(height) <= area.y.saturating_add(area.height) { below } else { at.y.saturating_sub(height) };
    let y = y.clamp(area.y, area.y.saturating_add(area.height.max(1) - height));
    PixelRect::new(x, y, width, height)
}

fn result_parts(c: &Correction) -> [bool; 6] {
    [c.verdict != Verdict::Unknown || !c.your_meaning.is_empty() || !c.comment.is_empty(), c.natural != c.minimal,
        !c.your_meaning.is_empty(), !c.comment.is_empty(), !c.natural_meaning.is_empty(), !c.changes.is_empty() && c.comment.is_empty()]
}

#[cfg(test)]
mod tests {
    use super::*;
    use opennote_core::Verdict;

    #[test]
    fn first_layout_uses_the_popup_dpi_not_the_last_painted_window() {
        std::env::set_var("OPENNOTE_TEST_INPUT", "1");
        let win = WindowSpec { place: Place::At(PixelRect::new(-9000, -9000, 500, 200)), ..Default::default() }.create();
        let mut expected = 0.0;
        draw_pixels(Size::new(1.0, 1.0), win.scale(), |_| expected = Text::single(t("Asking the AI…"), &TEXT).size.h + 89.0);
        draw_pixels(Size::new(1.0, 1.0), win.scale() * 2.0, |_| {});
        let mut panel = Panel::new(win, win, PixelRect::new(100, 100, 2, 20));
        panel.arrange();
        assert!((panel.height - expected).abs() < 0.01, "{} != {expected}", panel.height);
        win.destroy();
    }

    #[test]
    fn result_focus_keeps_the_note_active() {
        use opennote_ui::{Place, WindowSpec};
        std::env::set_var("OPENNOTE_TEST_INPUT", "1");
        let owner = WindowSpec { place: Place::At(PixelRect::new(-9000, -9000, 200, 200)), ..Default::default() }.create();
        owner.activate();
        let panel = WindowSpec { owner: Some(owner), no_activate: true, ..Default::default() }.create();
        assert!(owner.active());
        panel.focus();
        assert!(owner.active(), "loading and results leave the owner active");
        assert!(panel.has_focus() && !panel.active(), "results take only keyboard focus");
        assert!(!owner.has_focus());
        panel.destroy();
        owner.destroy();
    }

    #[test]
    fn popup_flips_and_stays_in_the_notes_work_area() {
        let area = PixelRect::new(1920, -200, 1280, 960);
        assert_eq!(popup_bounds(PixelRect::new(2100, 100, 2, 20), 400, 200, 10, area), PixelRect::new(2090, 120, 400, 200));
        assert_eq!(popup_bounds(PixelRect::new(3100, 650, 2, 20), 500, 300, 13, area), PixelRect::new(2700, 350, 500, 300));
        assert_eq!(popup_bounds(PixelRect::new(1900, -190, 2, 20), 400, 1100, 10, area), PixelRect::new(1920, -200, 400, 960));
    }

    #[test]
    fn duplicate_suggestions_and_empty_review_are_hidden() {
        let mut c = Correction { minimal: "Hello".into(), natural: "Hello".into(), changes: "Fixed greeting".into(), ..Default::default() };
        assert_eq!(result_parts(&c), [false, false, false, false, false, true]);
        c.verdict = Verdict::Good;
        c.natural = "Hello there".into();
        c.your_meaning = "A greeting".into();
        c.comment = "Already correct".into();
        c.natural_meaning = "Another greeting".into();
        assert_eq!(result_parts(&c), [true, true, true, true, true, false]);
        c.verdict = Verdict::Unknown;
        c.your_meaning.clear();
        assert_eq!(result_parts(&c), [true, true, false, true, true, false]);
    }
}
