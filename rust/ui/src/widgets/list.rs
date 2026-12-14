//! A list that draws only the rows that show, however many there are. It scrolls by whole rows, as WPF's ListBox.

use super::{BarLook, ScrollBar};
use crate::event::{Button, Event, Key, Mods};
use crate::gfx::*;
use crate::run::WinId;
use std::collections::BTreeSet;
use std::ops::Range;

/// What a row looks like right now.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct RowState {
    pub hot: bool,
    pub selected: bool,
    /// The keyboard is on it.
    pub focused: bool,
}

pub struct List {
    pub rect: Rect,
    pub selected: BTreeSet<usize>,
    /// The row the keyboard is on.
    pub current: usize,
    pub focused: bool,
    /// Every click and Space select or unselect a row, beside the others (the notes picker).
    pub multiple: bool,
    heights: Vec<f32>,
    top: usize,
    hot: Option<usize>,
    bar: ScrollBar,
}

impl List {
    pub fn new(bar: BarLook) -> List {
        List {
            rect: Rect::default(),
            selected: BTreeSet::new(),
            current: 0,
            focused: false,
            multiple: false,
            heights: vec![],
            top: 0,
            hot: None,
            bar: ScrollBar::new(bar, false),
        }
    }

    /// The rows, by their heights. What was selected stays selected as far as it is still there.
    pub fn set_rows(&mut self, heights: Vec<f32>) {
        self.heights = heights;
        self.selected.retain(|i| *i < self.heights.len());
        self.current = self.current.min(self.heights.len().saturating_sub(1));
        self.hot = None;
        self.arrange();
    }

    pub fn len(&self) -> usize {
        self.heights.len()
    }

    pub fn is_empty(&self) -> bool {
        self.heights.is_empty()
    }

    /// How tall all rows are (a window that fits its list).
    pub fn content_height(&self) -> f32 {
        self.heights.iter().sum()
    }

    pub fn select(&mut self, row: usize) {
        if row < self.len() {
            self.selected = BTreeSet::from([row]);
            self.current = row;
        }
    }

    /// The first selected row.
    pub fn selection(&self) -> Option<usize> {
        self.selected.first().copied()
    }

    /// The last row that can be at the top: from there on everything fits.
    fn last_top(&self) -> usize {
        let mut room = self.rect.h;
        let fit = self.heights.iter().rev().take_while(|h| {
            room -= **h;
            room >= -0.01
        });
        self.len() - fit.count().max(1).min(self.len())
    }

    /// Call it after changing `rect`.
    pub fn arrange(&mut self) {
        let last = self.last_top();
        self.top = self.top.min(last);
        let wide = self.bar.look.width();
        self.bar.rect = Rect::new(self.rect.right() - wide, self.rect.y, wide, self.rect.h);
        (self.bar.extent, self.bar.view) = if last > 0 { (self.len() as f32, (self.len() - last) as f32) } else { (0.0, 0.0) };
        self.bar.value = self.top as f32;
    }

    /// The rows that show, the last one perhaps in part.
    fn visible(&self) -> Range<usize> {
        let mut room = self.rect.h;
        let shown = self.heights[self.top.min(self.len())..].iter().take_while(|h| {
            let fits = room > 0.0;
            room -= **h;
            fits
        });
        self.top..self.top + shown.count()
    }

    /// Where a row is now (None: scrolled away), beside the scroll bar.
    pub fn row_rect(&self, row: usize) -> Option<Rect> {
        if !self.visible().contains(&row) {
            return None;
        }
        let y = self.rect.y + self.heights[self.top..row].iter().sum::<f32>();
        let bar = if self.bar.view > 0.0 { self.bar.look.width() } else { 0.0 };
        Some(Rect::new(self.rect.x, y, self.rect.w - bar, self.heights[row]))
    }

    pub fn row_at(&self, p: Point) -> Option<usize> {
        self.visible().find(|i| self.rect.contains(p) && self.row_rect(*i).is_some_and(|r| r.contains(p)))
    }

    /// Scrolls until a row shows whole.
    pub fn show(&mut self, row: usize) {
        self.top = self.top.min(row);
        while self.top < row && self.row_rect(row).is_none_or(|r| r.bottom() > self.rect.bottom() + 0.01) {
            self.top += 1;
        }
        self.arrange();
    }

    /// True when the selection changed.
    pub fn event(&mut self, win: WinId, e: &Event) -> bool {
        if self.bar.event(win, e) {
            self.top = self.bar.value.round() as usize;
            return false;
        }
        let before = self.selected.clone();
        match e {
            Event::MouseMove { at, .. } => self.set_hot(win, self.row_at(*at)),
            Event::MouseLeave => self.set_hot(win, None),
            Event::MouseDown { at, button: Button::Left, .. } => {
                if let Some(row) = self.row_at(*at) {
                    self.focused = true;
                    self.choose(win, row);
                }
            }
            Event::Wheel { at, notches, horizontal: false, .. } if self.rect.contains(*at) => {
                self.top = (self.top as f32 - notches * 3.0).round().max(0.0) as usize;
                self.arrange();
                self.set_hot(win, self.row_at(*at));
                win.invalidate();
            }
            Event::KeyDown { key, mods: Mods::NONE, .. } if self.focused && !self.is_empty() => self.key(win, *key),
            _ => {}
        }
        self.selected != before
    }

    fn key(&mut self, win: WinId, key: Key) {
        let (page, last) = (self.visible().len().saturating_sub(1).max(1), self.len() - 1);
        let to = match key {
            Key::UP => self.current.saturating_sub(1),
            Key::DOWN => (self.current + 1).min(last),
            Key::PAGE_UP => self.current.saturating_sub(page),
            Key::PAGE_DOWN => (self.current + page).min(last),
            Key::HOME => 0,
            Key::END => last,
            Key::SPACE => return self.choose(win, self.current),
            _ => return,
        };
        if self.multiple {
            self.current = to;
        } else {
            self.select(to);
        }
        self.show(to);
        win.invalidate();
    }

    fn choose(&mut self, win: WinId, row: usize) {
        if !self.multiple {
            self.select(row);
        } else if !self.selected.remove(&row) {
            self.selected.insert(row);
        }
        self.current = row;
        self.show(row);
        win.invalidate();
    }

    fn set_hot(&mut self, win: WinId, row: Option<usize>) {
        if std::mem::replace(&mut self.hot, row) != row {
            win.invalidate();
        }
    }

    /// `row` draws one of the rows that show, in its box.
    pub fn paint(&self, c: &Canvas, mut row: impl FnMut(&Canvas, usize, Rect, RowState)) {
        c.clip(self.rect, |c| {
            for i in self.visible() {
                if let Some(r) = self.row_rect(i) {
                    let focused = self.focused && self.current == i;
                    row(c, i, r, RowState { hot: self.hot == Some(i), selected: self.selected.contains(&i), focused });
                }
            }
        });
        if self.bar.view > 0.0 {
            self.bar.paint(c);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn press(l: &mut List, key: Key) -> bool {
        l.event(WinId::NONE, &Event::KeyDown { key, mods: Mods::NONE, repeat: false })
    }

    #[test]
    fn rows_scroll_whole_and_the_keyboard_keeps_its_row_in_sight() {
        let mut l = List::new(BarLook::Thin(Color::BLACK));
        (l.rect, l.focused) = (Rect::new(0.0, 0.0, 100.0, 95.0), true);
        l.set_rows(vec![20.0; 100]);
        assert_eq!((l.visible(), l.last_top()), (0..5, 96));
        l.select(0);
        (0..4).for_each(|_| assert!(press(&mut l, Key::DOWN)));
        assert_eq!((l.selection(), l.top), (Some(4), 1));
        press(&mut l, Key::END);
        assert_eq!((l.selection(), l.top), (Some(99), 96));
        assert!(!press(&mut l, Key::DOWN));
        l.event(WinId::NONE, &Event::Wheel { at: Point::new(5.0, 5.0), notches: 1.0, horizontal: false, mods: Mods::NONE });
        assert_eq!((l.top, l.row_at(Point::new(5.0, 25.0))), (93, Some(94)));
        l.set_rows(vec![20.0; 3]);
        assert_eq!((l.top, l.row_rect(2)), (0, Some(Rect::new(0.0, 40.0, 100.0, 20.0))));
        l.set_rows(vec![]);
        assert!(!press(&mut l, Key::DOWN) && l.row_at(Point::new(5.0, 5.0)).is_none());
    }

    #[test]
    fn several_rows_can_be_picked() {
        let mut l = List::new(BarLook::Classic);
        (l.rect, l.focused, l.multiple) = (Rect::new(0.0, 0.0, 100.0, 95.0), true, true);
        l.set_rows(vec![20.0; 4]);
        press(&mut l, Key::SPACE);
        press(&mut l, Key::DOWN);
        press(&mut l, Key::DOWN);
        assert!(press(&mut l, Key::SPACE));
        assert_eq!(l.selected, BTreeSet::from([0, 2]));
        l.event(WinId::NONE, &Event::MouseDown { at: Point::new(5.0, 5.0), button: Button::Left, clicks: 1, mods: Mods::NONE });
        assert_eq!(l.selected, BTreeSet::from([2]));
    }
}
