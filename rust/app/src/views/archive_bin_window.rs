//! Views/ArchiveBinWindow.xaml + .xaml.cs: the bin in the corner while a note is dragged or thrown.
// Kept by NoteManager (`bin`), not a `View`: the note being dragged drives it.

use opennote_core::ui::t;
use opennote_platform::win32;
use opennote_ui::gfx::{Brush, Canvas, Color, Path, Pen, Point, Rect, Size, Text, TextStyle, UI_TEXT};
use opennote_ui::{time, Ease, PixelPoint, PixelRect, Place, WinId, WindowSpec};
use std::cell::RefCell;
use std::rc::Rc;

const WIDTH: f64 = 176.0;
const HEIGHT: f64 = 196.0;

pub struct ArchiveBinWindow {
    win: WinId,
    scene: Rc<RefCell<Scene>>,
    zone: PixelRect,
    center: PixelPoint,
    closing: bool,
}

impl ArchiveBinWindow {
    /// `animate`: false when effects are off, the bin just appears and disappears.
    pub fn new(animate: bool) -> ArchiveBinWindow {
        let win = WindowSpec {
            title: &format!("Open Note {}", t("Archive")),
            place: Place::Center(Size::new(WIDTH as f32, HEIGHT as f32)),
            no_activate: true,
            click_through: true,
            ..Default::default()
        }.create();
        ArchiveBinWindow { win, scene: Rc::new(RefCell::new(Scene::new(animate))), zone: PixelRect::default(), center: PixelPoint::default(), closing: false }
    }

    pub fn win(&self) -> WinId {
        self.win
    }

    /// Everything at and beyond the bin, towards the screen corner.
    pub fn zone(&self) -> PixelRect {
        self.zone
    }

    /// The middle of the bin in screen pixels: where a note gets drawn into.
    pub fn center(&self) -> PixelPoint {
        self.center
    }

    /// Flush in the bottom-right corner of `area`, right behind the note being dragged.
    pub fn place_on(&mut self, area: PixelRect, behind: WinId) {
        // Enter the monitor before reading the size: WM_DPICHANGED resizes for its scale.
        win32::move_behind(self.win.hwnd(), behind.hwnd(), area.right().wrapping_sub(200), area.bottom().wrapping_sub(200), None);
        let Some(size) = win32::get_bounds(self.win.hwnd()) else { return };
        let (window, zone, center) = placement(area, size.width, size.height);
        win32::move_behind(self.win.hwnd(), behind.hwnd(), window.x, window.y, None);
        (self.zone, self.center) = (zone, center);
    }

    pub fn slide_in(&mut self) {
        let mut s = self.scene.borrow_mut();
        let (now, ms) = (time::now(), if s.animate { 1.0 } else { 0.0 });
        s.slide = Motion::fixed(WIDTH + 20.0);
        s.slide.go(0.0, now, 340.0 * ms, Ease::BackOut(0.4));
        s.opacity = Motion::fixed(0.0);
        s.opacity.go(1.0, now, 120.0 * ms, Ease::QuarticOut);
        drop(s);
        // Created hidden: without this the bin was there (notes were drawn into it) but nobody could see it.
        self.win.show();
        self.win.invalidate();
    }

    pub fn set_hot(&mut self, hot: bool) {
        let mut s = self.scene.borrow_mut();
        let now = time::now();
        let ms = if !s.animate { 0.0 } else if hot { 170.0 } else { 140.0 };
        s.paper.go(if hot { -9.0 } else { 0.0 }, now, ms, Ease::QuarticOut);
        s.scale.go(if hot { 1.08 } else { 1.0 }, now, ms, Ease::QuarticOut);
        s.warm.go(if hot { 0.32 } else { 0.0 }, now, ms, Ease::QuarticOut);
        s.glow.go(if hot { 1.0 } else { 0.0 }, now, ms, Ease::QuarticOut);
        s.label.go(if hot { 1.0 } else { 0.0 }, now, ms, Ease::QuarticOut);
        s.label_shift.go(if hot { 0.0 } else { 6.0 }, now, ms, Ease::QuarticOut);
        self.win.invalidate();
    }

    pub fn swallow(&mut self) {
        let mut s = self.scene.borrow_mut();
        let (now, ms) = (time::now(), if s.animate { 1.0 } else { 0.0 });
        s.glow.go(0.0, now, 260.0 * ms, Ease::QuarticOut);
        s.label.go(0.0, now, 200.0 * ms, Ease::QuarticOut);
        s.warm.go(0.0, now, 260.0 * ms, Ease::QuarticOut);
        if s.animate {
            s.paper.go(0.0, now, 360.0, Ease::BackOut(0.9));
            s.paper.via = Some((80.0, 5.0));
            s.scale.go(1.0, now, 320.0, Ease::BackOut(0.8));
            s.scale.via = Some((80.0, 0.92));
        } else {
            s.paper = Motion::fixed(0.0);
        }
        self.win.invalidate();
    }

    /// Slides away and destroys its window, also when this value is dropped meanwhile.
    pub fn slide_out_and_close(&mut self) {
        if self.closing {
            return;
        }
        self.closing = true;
        if !self.scene.borrow().animate || !self.win.visible() {
            self.win.destroy();
            return;
        }
        let now = time::now();
        {
            let mut s = self.scene.borrow_mut();
            s.opacity.go(0.0, now, 170.0, Ease::QuadIn);
            s.slide.go(WIDTH + 20.0, now, 170.0, Ease::QuadIn);
        }
        // NoteManager may drop its bin now; the window keeps only the departing drawing alive.
        let scene = self.scene.clone();
        self.win.set_painter(move |c| scene.borrow().paint(c));
        let win = self.win;
        time::timer::<crate::app::App>((win, "bin-close"), 170.0, move |_| win.destroy());
        win.invalidate();
    }

    pub fn paint(&mut self, c: &Canvas) {
        self.scene.borrow().paint(c);
    }
}

impl Drop for ArchiveBinWindow {
    fn drop(&mut self) {
        if !self.closing {
            self.win.destroy();
        }
    }
}

fn placement(area: PixelRect, width: i32, height: i32) -> (PixelRect, PixelRect, PixelPoint) {
    let (x, y) = (area.right().wrapping_sub(width), area.bottom().wrapping_sub(height));
    let scale = width as f64 / WIDTH;
    let (zone_x, zone_y) = (x.wrapping_add((10.0 * scale) as i32), y.wrapping_add((20.0 * scale) as i32));
    let zone = PixelRect::new(zone_x, zone_y, area.right().wrapping_add(400).wrapping_sub(zone_x), area.bottom().wrapping_add(400).wrapping_sub(zone_y));
    let center = PixelPoint { x: x.wrapping_add((106.0 * scale) as i32), y: y.wrapping_add((122.0 * scale) as i32) };
    (PixelRect::new(x, y, width, height), zone, center)
}

#[derive(Clone, Copy)]
struct Motion {
    from: f64,
    to: f64,
    start: f64,
    ms: f64,
    ease: Ease,
    via: Option<(f64, f64)>,
}

impl Motion {
    fn fixed(value: f64) -> Self {
        Self { from: value, to: value, start: 0.0, ms: 0.0, ease: Ease::Linear, via: None }
    }

    fn go(&mut self, to: f64, now: f64, ms: f64, ease: Ease) {
        *self = Self { from: self.value(now), to, start: now, ms, ease, via: None };
    }

    fn value(&self, now: f64) -> f64 {
        if self.ms <= 0.0 || now >= self.start + self.ms {
            return self.to;
        }
        let elapsed = (now - self.start).max(0.0);
        let (from, time, duration) = match self.via {
            Some((ms, value)) if elapsed < ms => return self.from + (value - self.from) * elapsed / ms,
            Some((ms, value)) => (value, elapsed - ms, self.ms - ms),
            None => (self.from, elapsed, self.ms),
        };
        from + (self.to - from) * self.ease.at(time / duration)
    }

    fn running(&self, now: f64) -> bool {
        self.ms > 0.0 && now < self.start + self.ms
    }
}

struct Scene {
    animate: bool,
    slide: Motion,
    opacity: Motion,
    paper: Motion,
    scale: Motion,
    warm: Motion,
    glow: Motion,
    label: Motion,
    label_shift: Motion,
    title: String,
    body: Path,
    light: Path,
    rings: Path,
    ribs: Path,
    opening: Path,
    inside: Path,
    papers: [(Path, Color); 7],
    creases: Path,
    tint: Path,
    lip: Path,
    edge: Path,
    speckles: Path,
}

impl Scene {
    fn new(animate: bool) -> Self {
        Self {
            animate,
            slide: Motion::fixed(200.0),
            opacity: Motion::fixed(0.0),
            paper: Motion::fixed(0.0),
            scale: Motion::fixed(1.0),
            warm: Motion::fixed(0.0),
            glow: Motion::fixed(0.0),
            label: Motion::fixed(0.0),
            label_shift: Motion::fixed(6.0),
            title: t("Archive").into(),
            body: Path::parse("M 8,34 L 22,108 C 30,121 82,121 90,108 L 104,34 Z"),
            light: Path::parse("M 12,40 L 20,40 L 31,108 C 29,107 27,106 26,104 Z"),
            rings: Path::parse("M 10.4,46.6 Q 56,78.5 101.6,46.6 M 12.9,59.9 Q 56,89.7 99.1,59.9 M 15.4,73.2 Q 56,100.9 96.6,73.2 M 17.8,85.8 Q 56,111.4 94.2,85.8 M 20,97.6 Q 56,121.3 92,97.6"),
            ribs: Path::parse("M 14,35 L 26.2,107 M 28,52 L 36.2,118 M 42,52 L 46.1,118 M 56,52 L 56,118 M 70,52 L 65.9,118 M 84,52 L 75.8,118 M 98,35 L 85.8,107"),
            opening: Path::parse("M 8,34 A 48,17 0 1 1 104,34 A 48,17 0 1 1 8,34 Z"),
            inside: Path::parse("M 14,34 A 42,14 0 1 1 98,34 A 42,14 0 1 1 14,34 Z"),
            papers: [
                ("M 22,36 L 26,27 34,25 38,31 36,39 28,41 Z", 0xFFE6E9F0),
                ("M 72,31 L 79,21 89,23 93,31 89,39 77,41 Z", 0xFFD9DCE5),
                ("M 24,40 L 36,35 46,41 44,47 30,47 Z", 0xFFCFD3DD),
                ("M 62,41 L 74,37 88,41 83,47 66,48 Z", 0xFFC7CCD8),
                ("M 34,29 L 40,17 50,12 59,18 57,28 47,34 38,35 Z", 0xFFFFFFFF),
                ("M 52,27 L 60,12 72,9 80,18 78,29 66,35 Z", 0xFFF2F4F8),
                ("M 44,35 L 54,29 66,33 70,41 58,47 46,43 Z", 0xFFF8F9FC),
            ].map(|(path, color)| (Path::parse(path), Color(color))),
            creases: Path::parse("M 40,18 L 46,25 L 44,33 M 62,13 L 67,22 L 62,31 M 74,22 L 80,29 L 78,36 M 29,29 L 33,35 M 52,37 L 58,41 M 70,39 L 76,43 M 50,15 L 53,22"),
            tint: Path::parse("M 20,36 L 26,25 38,14 58,8 80,9 91,20 94,36 86,46 56,50 28,47 Z"),
            lip: Path::parse("M 8,34 A 48,17 0 0 0 104,34"),
            edge: Path::parse("M 12,37 A 44,15 0 0 0 100,37"),
            speckles: Path::parse("M 30,50 h 1.6 v 1.6 h -1.6 Z M 44,53 h 1.6 v 1.6 h -1.6 Z M 62,53 h 1.6 v 1.6 h -1.6 Z M 78,50 h 1.6 v 1.6 h -1.6 Z M 52,54 h 1.4 v 1.4 h -1.4 Z"),
        }
    }

    fn paint(&self, c: &Canvas) {
        let now = time::now();
        if [self.slide, self.opacity, self.paper, self.scale, self.warm, self.glow, self.label, self.label_shift].iter().any(|m| m.running(now)) {
            time::keep_painting();
        }
        let (width, height) = (c.size().w, c.size().h);
        c.opacity(self.opacity.value(now) as f32, |c| c.translate(self.slide.value(now) as f32, 0.0, |c| {
            c.opacity(self.glow.value(now) as f32, |c| {
                let glow = [(0.0, Color(0x99FFD64A)), (0.55, Color(0x33FFD64A)), (1.0, Color(0x00FFD64A))];
                c.fill_ellipse(Point::new(c.snap(width + 5.0 - 75.0), c.snap(height + 1.0 - 75.0)), 75.0, 75.0, Brush::Radial(&glow));
            });
            c.opacity(self.label.value(now) as f32, |c| c.translate(0.0, self.label_shift.value(now) as f32, |c| {
                let text = Text::single(&self.title, &TextStyle::new(UI_TEXT, 13.0));
                let (w, h) = (c.snap(text.size.w + 22.0), c.snap(text.size.h + 9.0));
                let r = Rect::new(c.snap(width - 34.0 - w), c.snap(height - 160.0 - h), w, h);
                c.fill_round(r, 11.0, Color(0xEB1F2733));
                c.text(&text, Point::new(r.x + c.snap(11.0), r.y + c.snap(4.0)), Color::WHITE);
            }));
            c.translate(c.snap(width - 14.0 - 112.0), c.snap(height - 12.0 - 124.0), |c| {
                let scale = self.scale.value(now) as f32;
                c.scaled(scale, scale, Point::new(56.0, 124.0), |c| self.paint_bin(c, now));
            });
        }));
    }

    fn paint_bin(&self, c: &Canvas, now: f64) {
        let shadow = [(0.0, Color(0x66000000)), (0.55, Color(0x33000000)), (1.0, Color(0x00000000))];
        c.fill_ellipse(Point::new(56.0, 116.0), 44.0, 8.0, Brush::Radial(&shadow));
        let body = [(0.0, Color(0xFF48E2CF)), (0.45, Color(0xFF1FBFB6)), (1.0, Color(0xFF0F96A6))];
        c.fill_path(&self.body, Brush::Linear(Point::new(0.0, 0.0), Point::new(1.0, 0.0), &body));
        c.stroke_path(&self.body, Color(0xFFEEF2FA), Pen { joins: true, ..Pen::new(1.2) });
        c.fill_path(&self.light, Color(0x33FFFFFF));
        for path in [&self.rings, &self.ribs] {
            c.stroke_path(path, Color(0xF2FFFFFF), Pen { caps: true, ..Pen::new(2.4) });
        }
        c.fill_path(&self.opening, Color(0xFF0A6677));
        c.stroke_path(&self.opening, Color::WHITE, 1.2);
        c.fill_path(&self.inside, Color(0xFF0D7F91));
        c.translate(0.0, self.paper.value(now) as f32, |c| {
            for (path, color) in &self.papers {
                c.fill_path(path, *color);
                c.stroke_path(path, Color(0xFF8F97A6), Pen { joins: true, ..Pen::new(0.8) });
            }
            c.stroke_path(&self.creases, Color(0xFF9AA2B2), Pen::round(0.8));
            c.opacity(self.warm.value(now) as f32, |c| c.fill_path(&self.tint, Color(0xFFFFD64A)));
        });
        c.stroke_path(&self.lip, Color(0x4D1F2638), Pen { caps: true, ..Pen::new(10.0) });
        c.stroke_path(&self.lip, Color(0xFFF7F9FD), Pen { caps: true, ..Pen::new(7.5) });
        c.stroke_path(&self.edge, Color(0x33203050), Pen { caps: true, ..Pen::new(1.2) });
        c.fill_path(&self.speckles, Color(0xFFC3C9D6));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn placement_uses_physical_width_and_truncates_offsets_like_wpf() {
        let area = PixelRect::new(-1920, -120, 1920, 1080);
        for (w, h, window, zone, center) in [
            (176, 196, PixelRect::new(-176, 764, 176, 196), PixelRect::new(-166, 784, 566, 576), PixelPoint { x: -70, y: 886 }),
            (220, 245, PixelRect::new(-220, 715, 220, 245), PixelRect::new(-208, 740, 608, 620), PixelPoint { x: -88, y: 867 }),
            (264, 294, PixelRect::new(-264, 666, 264, 294), PixelRect::new(-249, 696, 649, 664), PixelPoint { x: -105, y: 849 }),
            (308, 343, PixelRect::new(-308, 617, 308, 343), PixelRect::new(-291, 652, 691, 708), PixelPoint { x: -123, y: 830 }),
            (352, 392, PixelRect::new(-352, 568, 352, 392), PixelRect::new(-332, 608, 732, 752), PixelPoint { x: -140, y: 812 }),
            (243, 271, PixelRect::new(-243, 689, 243, 271), PixelRect::new(-230, 716, 630, 644), PixelPoint { x: -97, y: 857 }),
        ] {
            assert_eq!(placement(area, w, h), (window, zone, center));
        }
    }

    #[test]
    fn the_bin_is_shown_when_it_slides_in() {
        std::env::set_var("OPENNOTE_TEST_INPUT", "1");
        let mut bin = ArchiveBinWindow::new(true);
        assert!(!bin.win().visible());
        bin.slide_in();
        assert!(bin.win().visible(), "the bin has to be shown, not only made");
        bin.win().destroy();
    }

    #[test]
    fn swallow_passes_through_both_keyframes_then_stops() {
        let paper = Motion { from: -9.0, to: 0.0, start: 1000.0, ms: 360.0, ease: opennote_ui::Ease::BackOut(0.9), via: Some((80.0, 5.0)) };
        let scale = Motion { from: 1.08, to: 1.0, start: 1000.0, ms: 320.0, ease: opennote_ui::Ease::BackOut(0.8), via: Some((80.0, 0.92)) };
        for (elapsed, want) in [(0.0, -9.0), (40.0, -2.0), (80.0, 5.0), (220.0, -1.625), (360.0, 0.0), (1000.0, 0.0)] {
            assert!((paper.value(1000.0 + elapsed) - want).abs() < 1e-9);
        }
        for (elapsed, want) in [(0.0, 1.08), (40.0, 1.0), (80.0, 0.92), (200.0, 1.022), (320.0, 1.0)] {
            assert!((scale.value(1000.0 + elapsed) - want).abs() < 1e-9);
        }
        assert!(paper.running(1359.0));
        assert!(!paper.running(1360.0));
        assert!(!scale.running(1320.0));
    }

    #[test]
    fn slide_has_the_wpf_overshoot_and_exit_deadline() {
        let enter = Motion { from: 196.0, to: 0.0, start: 0.0, ms: 340.0, ease: opennote_ui::Ease::BackOut(0.4), via: None };
        assert!((enter.value(170.0) + 14.7).abs() < 1e-9);
        let leave = Motion { from: enter.value(170.0), to: 196.0, start: 170.0, ms: 170.0, ease: opennote_ui::Ease::QuadIn, via: None };
        assert!((leave.value(255.0) - 37.975).abs() < 1e-9);
        assert!(leave.running(339.0));
        assert_eq!(leave.value(340.0), 196.0);
        assert!(!leave.running(340.0));
    }

    #[test]
    fn hidden_and_unanimated_bins_close_without_waiting() {
        for animate in [false, true] {
            let mut bin = ArchiveBinWindow::new(animate);
            let win = bin.win();
            assert_ne!(win, WinId::NONE);
            assert!(win.exists());
            bin.slide_out_and_close();
            assert!(!win.exists());
            bin.slide_out_and_close();
        }
        let bin = ArchiveBinWindow::new(true);
        let win = bin.win();
        drop(bin);
        assert!(!win.exists(), "dropping a bin without a closing animation releases its window");
    }
}
