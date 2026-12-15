//! Views/ApiKeysWindow.xaml + .xaml.cs: AI languages and Gemini keys.
use crate::ai_client::AiClient;
use crate::app::App;
use crate::views::View;
use opennote_core::gemini_key_checker::{self as checker, KeyCheckResult, KeyStatus};
use opennote_core::ui::{t, t_with};
use opennote_core::{AppSettings, HttpClient, HttpError, HttpRequest, HttpResponse, Language};
use opennote_ui::data::DataOut;
use opennote_ui::editor::{Kind, Look};
use opennote_ui::gfx::*;
use opennote_ui::widgets::{self, Button, ComboBox, Skin, TextBox};
use opennote_ui::{outside, post, time, Event, Key, Place, WinId, WindowSpec};
use std::cell::Cell;
use std::rc::Rc;
use std::sync::{Arc, Mutex};
use std::time::Duration;
use windows::Win32::Graphics::DirectWrite::DWRITE_TEXT_METRICS;

const STUDIO: &str = "https://aistudio.google.com/apikey";
const TEXT: TextStyle = TextStyle::new(UI_TEXT, 13.0).display();
const SMALL: TextStyle = TextStyle::new(UI_TEXT, 11.5).display();
const GREEN: Color = Color::hex(0x1E6B34);
const RED: Color = Color::hex(0xB22222);
const INTRO: &str = "Check with AI (Ctrl+G) needs a free Gemini key. Your keys and choices stay on this PC.";
const TIP: &str = "The free quota belongs to a Google Cloud project, so keys in the same project share it. Create keys in several projects (choose \"Create API key in new project\" each time) and paste them all. Open Note uses them in turn and skips one that has run out for the day.";
const PRIVACY: &str = "Privacy: when you use Check with AI, only the text you selected (with the note's title and the few words before it, for context) is sent to Google. On the free tier Google may use it to improve its products, so don't check private or sensitive text.";

struct KeyClient(AiClient);
impl HttpClient for KeyClient {
    fn send(&self, r: &HttpRequest) -> Result<HttpResponse, HttpError> { self.0.send_with_timeout(r, Duration::from_secs(15)) }
}

struct Checked {
    results: Vec<KeyCheckResult>,
    kept: Option<Vec<String>>,
    summary: (String, bool),
}

#[derive(Default)]
struct Inbox {
    checked: Option<Checked>,
    browser_failed: bool,
}

struct KeysWindow {
    win: WinId,
    native: ComboBox,
    learning: ComboBox,
    selected: Rc<Cell<(usize, usize)>>,
    keys: TextBox,
    studio: Button,
    close: Button,
    save: Button,
    focus: usize,
    checking: Option<AiClient>,
    since: f64,
    count: usize,
    inbox: Arc<Mutex<Inbox>>,
    results: Vec<KeyCheckResult>,
    summary: Option<(String, bool)>,
    labels: Vec<(Text, Point, Color)>,
    cards: Vec<(Rect, bool)>,
    progress: Rect,
    dirty: bool,
}

/// Makes the window (hidden; the app shows it) and gives it to the app.
pub fn open(app: &mut App) -> WinId {
    let view = KeysWindow::new(&app.notes.settings);
    let win = view.win;
    app.add_view(win, Box::new(view));
    win
}

fn language_hint(native: &'static Language, learning: &'static Language) -> String {
    let (n, l) = (t(native.english_name), t(learning.english_name));
    if native == learning {
        t_with("Your {0} is checked and made more natural. Explanations are in {1}.", &[l, n])
    } else {
        t_with("{0} text is translated into {1}, and {1} text is checked. Explanations are in {0}. Spell check and read aloud follow these two languages.", &[n, l])
    }
}

fn checked(results: Vec<KeyCheckResult>, save: impl FnOnce(&[String]) -> Option<String>) -> Checked {
    let keep: Vec<_> = results.iter().filter(|r| r.keep()).map(|r| r.key.clone()).collect();
    let working = results.iter().filter(|r| r.status == KeyStatus::Works).count();
    let (kept, summary) = if keep.is_empty() {
        (None, (t("None of these keys can be used, so nothing was saved. Check that you copied the whole key.").into(), true))
    } else if let Some(error) = save(&keep) {
        (None, (error, true))
    } else {
        let message = if working == keep.len() {
            if keep.len() == 1 { t("Saved 1 working key. Check with AI (Ctrl+G) is ready.").into() }
            else { t_with("Saved {0} working keys. Check with AI (Ctrl+G) is ready.", &[&keep.len().to_string()]) }
        } else {
            t_with("Saved {0} keys ({1} working right now). Keys that were rejected were left out.", &[&keep.len().to_string(), &working.to_string()])
        };
        (Some(keep), (message, working == 0))
    };
    Checked { results, kept, summary }
}

impl KeysWindow {
    fn new(settings: &AppSettings) -> Self {
        let win = WindowSpec { title: t("Open Note – Check with AI"), framed: true, tool: false,
            place: Place::Center(Size::new(560.0, 600.0)), back: Color::hex(0xF3F3F3), ..Default::default() }.create();
        super::language_pick_window::set_wpf_client_width(win, 560.0);
        let all = Language::all();
        let index = |language| all.iter().position(|l| l == language).unwrap_or(0);
        let selected = (index(settings.native()), index(settings.learning()));
        let combo = |i| ComboBox::new(all.iter().map(|l| l.native_name.into()).collect(), i, TEXT);
        let mut keys = TextBox::new(win, Kind::Plain, Look { padding: [6.0, 5.0, 6.0, 5.0], ..Look::plain(TextStyle::new("Consolas", 12.5).display()) });
        keys.line = Color::hex(0xD0D0D0);
        keys.editor.set_text(&settings.gemini_api_keys.join("\r\n"));
        let mut view = Self { win, native: combo(selected.0), learning: combo(selected.1), selected: Rc::new(Cell::new(selected)), keys,
            studio: Button::new(t("Open aistudio.google.com/apikey"), Skin::white(TEXT)), close: Button::new(t("Close"), Skin::white(TEXT)),
            save: Button::new(t("Check and save"), Skin::yellow(TEXT)), focus: 3, checking: None, since: 0.0, count: 0,
            inbox: Arc::default(), results: vec![], summary: None, labels: vec![], cards: vec![], progress: Rect::default(), dirty: true };
        draw_pixels(Size::new(1.0, 1.0), win.scale(), |_| view.layout());
        view
    }

    fn label(&mut self, text: &str, style: TextStyle, x: f32, y: f32, width: f32, color: Color) -> f32 {
        let text = Text::new(text, &style, Fit::Wrap(width.max(1.0)));
        let s = self.win.scale();
        let natural = font(style.fonts).natural(style.size);
        let mut metrics = DWRITE_TEXT_METRICS::default();
        let _ = unsafe { text.layout.GetMetrics(&mut metrics) };
        // WPF uses the base font's line height even when DirectWrite chooses a shorter fallback font.
        let advance = if style.line_height > 0.0 { style.line_height } else { (natural * s).ceil() / s };
        let leading = (style.line_height - natural).max(0.0);
        self.labels.push((text, Point::new(snap(x, s), snap(y - leading * 0.75, s)), color));
        snap(advance * metrics.lineCount as f32, s)
    }

    fn layout(&mut self) {
        self.labels.clear(); self.cards.clear();
        let s = self.win.scale();
        let q = |v| snap(v, s);
        let width = self.win.size().w - q(18.0) * 2.0;
        let (left, inner, iw) = (q(18.0), q(18.0) + q(14.0), width - q(14.0) - q(15.0));
        let gray = Color::hex(0x555555);
        let mut y = q(16.0);
        y += self.label(t("Check with AI: languages and keys"), TextStyle::new(UI_TEXT, 18.0).weight(SEMIBOLD).display(), left, y, width, Color::hex(0x1F1F1F));
        y += q(4.0);
        y += self.label(t(INTRO), TEXT, left, y, width, gray) + (14.0 * s - 0.5).ceil() / s;
        let top = y; y += q(13.0);
        y += self.label(t("Languages"), TEXT.weight(SEMIBOLD), inner, y, iw, Color::BLACK) + q(8.0);
        let cw = (iw - q(16.0)) / 2.0;
        let height = self.label(t("Your language"), TEXT, inner, y, cw, gray);
        let other = self.label(t("Language you're learning"), TEXT, inner + cw + q(16.0), y, cw, gray);
        y += height.max(other) + q(4.0);
        let combo_height = q(TEXT.height()) + q(3.0) * 2.0;
        self.native.press.rect = Rect::new(inner, y, cw, combo_height);
        self.learning.press.rect = Rect::new(inner + cw + q(16.0), y, cw, combo_height);
        y += combo_height + q(8.0);
        let (n, l) = self.selected.get();
        y += self.label(&language_hint(&Language::all()[n], &Language::all()[l]), SMALL, inner, y, iw, Color::hex(0x777777)) + q(13.0);
        self.cards.push((Rect::new(left, top, width, y - top), false));
        y += q(10.0);
        let top = y; y += q(13.0);
        y += self.label(t("How to get a key"), TEXT.weight(SEMIBOLD), inner, y, iw, Color::BLACK) + q(6.0);
        for key in ["1. Open Google AI Studio and sign in with your Google account.",
            "2. Click \"Create API key\", choose a project (or create one), then copy the key.",
            "3. Paste it below (one key per line) and click \"Check and save\"."] {
            y += self.label(t(key), TEXT.line_height(21.0), inner, y, iw, Color::BLACK);
        }
        y += q(10.0);
        let size = self.studio.size();
        let button_height = q(TEXT.height()) + (q(7.0) + q(1.0)) * 2.0;
        self.studio.set_rect(Rect::new(inner, y, q(size.w), button_height));
        y += button_height + q(13.0);
        self.cards.push((Rect::new(left, top, width, y - top), false));
        y += q(10.0);
        let top = y; y += q(13.0);
        y += self.label(t("Tip: more free requests."), TEXT.weight(BOLD), inner, y, iw, Color::BLACK);
        y += self.label(t(TIP), TEXT.line_height(20.0), inner, y, iw, Color::BLACK) + q(13.0);
        self.cards.push((Rect::new(left, top, width, y - top), true));
        y += q(14.0);
        y += self.label(t("Your keys (one per line)"), TEXT.weight(SEMIBOLD), left + q(2.0), y, width - q(2.0), Color::BLACK) + q(6.0);
        self.keys.set_rect(Rect::new(left, y, width, q(96.0))); y += q(96.0);
        if self.checking.is_some() {
            y += q(10.0);
            let message = if self.count == 1 { t("Checking your key with Google…").into() }
                else { t_with("Checking {0} keys with Google…", &[&self.count.to_string()]) };
            y += self.label(&message, TEXT, left, y, width, gray) + q(6.0);
            self.progress = Rect::new(left, y, width, q(3.0)); y += q(3.0);
        }
        y += q(10.0);
        let rows: Vec<_> = self.results.iter().map(|r| (checker::mask(&r.key), t(r.message()).to_owned(), r.status)).collect();
        for (masked, message, status) in rows {
            let (icon, color) = match status { KeyStatus::Works => ("✔", GREEN), KeyStatus::Invalid | KeyStatus::NoAccess => ("✖", RED), _ => ("⚠", Color::hex(0x8A6A00)) };
            y += q(2.0);
            let a = self.label(icon, TextStyle::new("Segoe UI Symbol", 13.0).display(), left, y, 20.0, color);
            let b = self.label(&masked, TextStyle::new("Consolas", 13.0).display(), left + q(20.0), y, 140.0, Color::hex(0x333333));
            let h = self.label(&message, TEXT, left + q(160.0), y, 340.0, color);
            y += a.max(b).max(h) + q(2.0);
        }
        if let Some((message, warn)) = self.summary.clone() {
            y += q(8.0);
            y += self.label(&message, TEXT.weight(SEMIBOLD), left, y, width, if warn { RED } else { GREEN });
        }
        y += q(12.0);
        y += self.label(t(PRIVACY), SMALL, left, y, width, Color::hex(0x777777)) + q(14.0);
        let (close, save) = (self.close.size(), self.save.size());
        let height = button_height;
        self.save.set_rect(Rect::new(left + width - q(save.w), y, q(save.w), height));
        self.close.set_rect(Rect::new(self.save.press.rect.x - q(8.0) - q(close.w), y, q(close.w), height));
        y += height + q(16.0);
        let mut bounds = self.win.bounds();
        let new_height = (y * s).round() as i32 + bounds.height - (self.win.size().h * s).round() as i32;
        if bounds.height != new_height {
            if !self.win.visible() { bounds.y -= (new_height - bounds.height) / 2; }
            bounds.height = new_height;
            self.win.set_bounds(bounds);
        }
        self.dirty = false;
    }

    fn focus(&mut self, focus: usize) {
        self.focus = focus;
        self.native.focused = focus == 0; self.learning.focused = focus == 1;
        self.studio.focused = focus == 2; self.keys.editor.set_focus(focus == 3);
        self.close.focused = focus == 4; self.save.focused = focus == 5;
        self.win.invalidate();
    }

    fn save(&mut self, app: &mut App) {
        let keys = checker::parse_keys(&self.keys.editor.text());
        self.results.clear();
        self.dirty = true;
        if keys.is_empty() {
            let error = app.save_gemini_keys(&[]);
            let warn = error.is_some();
            self.summary = Some((error.unwrap_or_else(|| t("No keys saved. Check with AI stays off until you add one.").into()), warn));
            self.win.invalidate(); return;
        }
        self.cancel();
        let client = AiClient::default();
        self.checking = Some(client.clone());
        self.save.enabled = false; self.summary = None; self.count = keys.len(); self.since = time::now();
        let (win, inbox) = (self.win, self.inbox.clone());
        std::thread::spawn(move || {
            let results = checker::check_all(&keys, &KeyClient(client.clone()));
            post(move |app: &mut App| {
                if client.0.is_cancelled() || !win.exists() { return; }
                if let Some(results) = results {
                    let done = checked(results, |keep| app.save_gemini_keys(keep));
                    inbox.lock().unwrap_or_else(|e| e.into_inner()).checked = Some(done);
                    win.invalidate();
                }
            });
        });
        self.win.invalidate();
    }

    fn cancel(&mut self) { if let Some(client) = self.checking.take() { client.0.cancel(); } }

    fn receive(&mut self) {
        let (reply, failed) = {
            let mut inbox = self.inbox.lock().unwrap_or_else(|e| e.into_inner());
            (inbox.checked.take(), std::mem::take(&mut inbox.browser_failed))
        };
        if failed {
            self.summary = Some((t("No browser could be opened. The address was copied: paste it into your browser.").into(), true));
            self.dirty = true;
        }
        if let Some(reply) = reply {
            self.checking = None; self.save.enabled = true; self.results = reply.results; self.summary = Some(reply.summary);
            if let Some(keys) = reply.kept { self.keys.editor.set_text(&keys.join("\r\n")); }
            self.dirty = true;
        }
        let (n, l) = self.selected.get();
        if (n, l) != (self.native.selected, self.learning.selected) {
            self.native.selected = n; self.learning.selected = l; self.dirty = true;
        }
    }
}

impl Drop for KeysWindow { fn drop(&mut self) { self.cancel(); } }

impl View for KeysWindow {
    fn event(&mut self, app: &mut App, e: &Event) -> bool {
        self.receive();
        if self.dirty { self.layout(); }
        match e {
            Event::CloseRequested | Event::Destroyed | Event::KeyDown { key: Key::ESC, .. } => { self.cancel(); self.win.destroy(); return true; }
            Event::Shown => self.focus(3),
            Event::Activated => self.keys.editor.set_focus(self.focus == 3),
            Event::Deactivated => self.keys.editor.set_focus(false),
            Event::ScaleChanged => self.dirty = true,
            Event::KeyDown { key: Key::TAB, mods, .. } => {
                let mut next = (self.focus + if mods.shift { 5 } else { 1 }) % 6;
                if next == 5 && !self.save.enabled { next = if mods.shift { 4 } else { 0 }; }
                self.focus(next); return true;
            }
            Event::MouseDown { at, button: opennote_ui::Button::Left, .. } => {
                let controls = [self.native.press.rect, self.learning.press.rect, self.studio.press.rect, self.keys.rect(), self.close.press.rect, self.save.press.rect];
                if let Some(i) = controls.iter().position(|r| r.contains(*at)) { self.focus(i); }
            }
            _ => {}
        }
        if self.close.event(self.win, e) { self.cancel(); self.win.destroy(); return true; }
        if self.save.event(self.win, e) { self.save(app); return true; }
        if self.studio.event(self.win, e) {
            let (win, inbox) = (self.win, self.inbox.clone());
            outside(move || opennote_platform::system::open(STUDIO).is_ok(), move |_: &mut App, opened| {
                if !opened && win.exists() && DataOut::text(STUDIO).copy() {
                    inbox.lock().unwrap_or_else(|e| e.into_inner()).browser_failed = true;
                    win.invalidate();
                }
            });
            return true;
        }
        for (native, combo) in [(true, &mut self.native), (false, &mut self.learning)] {
            let (selected, win) = (self.selected.clone(), self.win);
            combo.event(win, e, move |app: &mut App, i| {
                if i >= Language::all().len() || !win.exists() { return; }
                let (n, l) = selected.get();
                let pair = if native { (i, l) } else { (n, i) };
                if pair != (n, l) {
                    selected.set(pair);
                    app.save_languages(&Language::all()[pair.0], &Language::all()[pair.1]);
                    win.invalidate();
                }
            });
        }
        self.keys.event(e).handled()
    }

    fn paint(&mut self, c: &Canvas) {
        self.receive();
        if self.dirty { self.layout(); }
        c.fill_rect(Rect::at(Point::default(), c.size()), Color::hex(0xF3F3F3));
        for (r, tip) in &self.cards {
            c.border(*r, 8.0, 1.0, Color::hex(if *tip { 0xF0DE8C } else { 0xE2E2E2 }), Color::hex(if *tip { 0xFFF8D6 } else { 0xFFFFFF }));
        }
        for (text, at, ink) in &self.labels { c.text(text, *at, *ink); }
        self.native.paint(c); self.learning.paint(c); self.keys.paint(c);
        self.studio.paint(c); self.close.paint(c); self.save.paint(c);
        if self.checking.is_some() { widgets::waiting(c, self.progress, self.since, Color::hex(0xD9A400), Color(0x14000000)); }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn translated_layout_and_cancellation() {
        let _pictures = super::super::help_window::picture_test();
        for language in Language::all() {
            opennote_core::ui::use_language(language);
            let settings = AppSettings { native_language: "vi".into(), learning_language: "en".into(), ..Default::default() };
            let mut view = KeysWindow::new(&settings);
            assert!(view.save.press.rect.bottom() <= view.win.size().h);
            assert!(view.keys.rect().bottom() < view.close.press.rect.y);
            view.focus(3);
            let pixels = draw_pixels(view.win.size(), view.win.scale(), |c| view.paint(c));
            super::super::help_window::save_picture(&pixels, &format!("rust-keys-{}", language.code));
            let client = AiClient::default();
            view.checking = Some(client.clone());
            view.win.destroy();
            drop(view);
            assert!(client.0.is_cancelled());
        }
        opennote_core::ui::use_language(Language::english());
    }

    #[test]
    fn rejected_keys_do_not_replace_saved_keys_and_recoverable_failures_are_kept() {
        let row = |status| KeyCheckResult { key: "made-up-key-for-offline-tests".into(), status };
        let rejected = checked(vec![row(KeyStatus::Invalid), row(KeyStatus::NoAccess)], |_| panic!("must not save"));
        assert!(rejected.kept.is_none() && rejected.summary.1);
        for status in [KeyStatus::Works, KeyStatus::Offline, KeyStatus::QuotaUsedUp, KeyStatus::ServiceProblem] {
            let done = checked(vec![row(status), row(KeyStatus::Invalid)], |keep| { assert_eq!(keep.len(), 1); None });
            assert_eq!(done.kept.as_ref().map(Vec::len), Some(1));
            assert_eq!(done.summary.1, status != KeyStatus::Works);
        }
        let failed = checked(vec![row(KeyStatus::Works)], |_| Some("test write failure".into()));
        assert!(failed.kept.is_none());
        assert_eq!(failed.summary, ("test write failure".into(), true));
    }
}
