//! Drawing the editor: text, attachments, wrong words, the selection and the caret.

use super::*;
use crate::gfx::{Canvas, Color, Path, Pen};
use std::rc::Rc;
use windows::Win32::UI::WindowsAndMessaging::GetCaretBlinkTime;

impl Editor {
    pub fn paint(&mut self, c: &Canvas) {
        self.refresh();
        let shown = self.layout.lines_between(self.scroll.y, self.scroll.y + self.view.h);
        let gone = self.shown.clone().filter(|i| !shown.contains(i)).filter_map(|i| self.doc.lines().get(i)?.embed());
        for embed in gone {
            embed.borrow().scrolled_away();
        }
        self.shown = shown.clone();
        c.clip(self.view, |c| self.paint_text(c, shown.clone()));
        self.layout.trim(&mut self.doc, shown);
        for bar in [&self.bar, &self.across] {
            if bar.view > 0.0 {
                bar.paint(c);
            }
        }
    }

    fn paint_text(&mut self, c: &Canvas, shown: Range<usize>) {
        let look = self.layout.look;
        let active = self.focused && self.win.has_focus();
        let sel = self.doc.sel;
        for i in shown.clone() {
            if let Some(r) = self.layout.embed_box(&self.doc, i) {
                let Some(embed) = self.doc.line(i).embed() else { continue };
                let chosen = !sel.is_empty() && self.doc.embeds_in(sel.start(), sel.end()).any(|e| Rc::ptr_eq(e, embed));
                embed.borrow().paint(c, self.on_window(r).snap(c.scale()), chosen, look.ink);
                continue;
            }
            let at = Rect::at(self.layout.origin(&self.doc, i), Default::default());
            let at = self.on_window(at).origin();
            if let Some(laid) = self.layout.laid(&mut self.doc, i) {
                c.text(&laid.text, at, look.ink);
            }
            for (r, color) in self.layout.strikes(&mut self.doc, i) {
                let r = self.on_window(r);
                let up = gfx::font(look.text.fonts).strike.0 * look.text.size + r.h / 2.0;
                c.fill_rect(Rect::new(r.x, c.snap(c.snap(r.y) - up), r.w, r.h.max(1.0 / c.scale())), color);
            }
        }
        if self.spelling {
            shown.clone().for_each(|i| self.paint_spelling(c, i));
        }
        if let Some(&(p, len, _)) = self.composing.as_ref() {
            for r in self.layout.boxes(&mut self.doc, p.line, p.at..p.at + len, false) {
                let r = self.on_window(r);
                let y = c.snap(r.y + self.layout.baseline(r.h) + 2.0);
                c.fill_rect(Rect::new(r.x, y, r.w, c.line_width(1.0)), look.ink);
            }
        }
        // Over the text, see-through, as WPF does it; only while the box has the keyboard.
        if active && !sel.is_empty() {
            for i in shown {
                for r in self.selected_boxes(i) {
                    c.fill_rect(self.on_window(r), look.selection);
                }
            }
        }
        if let Some(p) = self.drop_at {
            let r = self.layout.caret(&mut self.doc, p, false);
            self.paint_caret(c, r, false);
        } else if active && sel.is_empty() && !self.read_only {
            self.blink(c);
        }
    }

    fn paint_caret(&self, c: &Canvas, r: Rect, slanted: bool) {
        let r = self.on_window(r);
        let (x, width, ink) = (c.snap(r.x), c.line_width(1.0), self.layout.look.ink);
        if !slanted {
            return c.fill_rect(Rect::new(x, r.y, width, r.h), ink);
        }
        // Along italic letters, as in WPF.
        let (up, down) = (x + r.h * 0.23, x - r.h * 0.08);
        let corners = [Point::new(up, r.y), Point::new(up + width, r.y), Point::new(down + width, r.bottom()), Point::new(down, r.bottom())];
        c.fill_path(&Path::polygon(&corners), ink);
    }

    /// Draws the caret while it is lit and comes back when that changes.
    fn blink(&mut self, c: &Canvas) {
        let r = self.caret();
        self.win.set_ime_rect(self.on_window(r));
        let half = unsafe { GetCaretBlinkTime() };
        if half == 0 || half == u32::MAX {
            return self.paint_caret(c, r, self.typing_style().italic);
        }
        let phase = (time::now() - self.caret_since) / half as f64;
        if (phase as u64).is_multiple_of(2) {
            self.paint_caret(c, r, self.typing_style().italic);
        }
        let (win, part) = (self.win, self.on_window(r).inset(-6.0));
        let wait = (1.0 - phase.fract()) * half as f64 + 1.0;
        time::timer_raw((win, "ui caret"), wait, Box::new(move |_| win.invalidate_part(part)));
    }

    fn paint_spelling(&mut self, c: &Canvas, line: usize) {
        let caret = self.doc.sel.caret;
        let typing = self.doc.is_typing();
        for r in self.doc.line(line).wrong.clone() {
            if typing && caret.line == line && (r.start..=r.end).contains(&caret.at) {
                continue; // a word still being typed isn't wrong yet
            }
            for b in self.layout.boxes(&mut self.doc, line, r, false) {
                let b = self.on_window(b);
                let y = b.y + self.layout.baseline(b.h) + 0.9;
                let zigzag: Vec<_> = (0..=(b.w / 1.5) as usize).map(|i| Point::new(b.x + i as f32 * 1.5, y + if i % 2 == 0 { 1.8 } else { 0.0 })).collect();
                for p in zigzag.windows(2) {
                    c.line(p[0], p[1], Color::hex(0xFF0000).fade(0.8), Pen::new(0.9));
                }
            }
        }
    }
}
