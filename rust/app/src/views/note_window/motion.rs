//! NoteWindow.Motion.cs: shake, throw, archive bin and absorbing a dragged note into a tab.

use super::{tabs, NoteWindow};
use crate::app::App;
use crate::note_manager::NoteManager;
use crate::views::archive_bin_window::ArchiveBinWindow;
use opennote_core::motion::{release_velocity, Flight, MotionSample, ShakeDetector};
use opennote_core::screen_math::area_for;
use opennote_core::Guid;
use opennote_ui::gfx::{Canvas, Image, Point, Rect};
use opennote_ui::{input, time, Anim, Ease, PixelPoint, PixelRect, WinId};

const FRAME: &str = "note motion";
const OUT: Ease = Ease::QuarticOut;

#[derive(Default)]
pub struct Motion {
    trail: Vec<MotionSample>,
    shake: Option<ShakeDetector>,
    areas: Vec<PixelRect>,
    bin_area: Option<PixelRect>,
    bin_win: WinId,
    bin_hot: bool,
    origin: PixelRect,
    drag_started: f64,
    fade: Option<Fade>,
    travel: Option<Travel>,
    frozen: Option<Frozen>,
    pub(super) drawn_scale: [f32; 2],
}

struct Frozen {
    image: Image,
    scale: [f32; 2],
}

struct Fade {
    down: Anim,
    up: Option<Anim>,
    vanishes: bool,
}

enum Travel {
    Flight { flight: Flight, bounds: PixelRect, start: f64, last: f64 },
    Pull { from: PixelRect, to: PixelPoint, start: f64, into: Option<Guid> },
}

impl Motion {
    pub(super) fn flying(&self) -> bool {
        self.travel.is_some()
    }

    pub(super) fn swallowing(&self) -> bool {
        matches!(self.travel, Some(Travel::Pull { .. }))
    }

    pub(super) fn bin_hot(&self) -> bool {
        self.bin_hot
    }

    pub(super) fn paint_pull(&self, c: &Canvas, x: f32, y: f32) -> bool {
        let Some(frozen) = &self.frozen else { return false };
        let layer = Rect::at(Point::default(), c.size());
        c.scaled(x / frozen.scale[0], y / frozen.scale[1], layer.center(), |c| c.image(&frozen.image, layer));
        true
    }
}

pub(super) fn effects_on(m: &NoteManager) -> bool {
    m.settings.note_effects && time::animations_on()
}

fn frames(win: WinId, id: Guid) {
    time::frames((win, FRAME), move |app: &mut App| frame(&mut app.notes, id));
}

/// The header was grabbed.
pub fn begin_drag(m: &mut NoteManager, id: Guid) {
    stop_motion(m, id);
    let effects = effects_on(m);
    let Some(w) = m.window(id).filter(|w| !w.motion.swallowing()) else { return };
    let (b, now) = (w.win.bounds(), time::now());
    w.motion.origin = b;
    w.motion.drag_started = now;
    if effects {
        w.motion.areas = super::work_areas();
        w.motion.shake = Some(ShakeDetector::new(90.0 * w.win.scale() as f64));
        w.motion.trail.clear();
        w.motion.trail.push(sample(b, now));
    }
    frames(w.win, id);
}

fn sample(b: PixelRect, now: f64) -> MotionSample {
    MotionSample { x: b.x as f64, y: b.y as f64, ms: now as i64 }
}

/// The window has moved (also when it wasn't dragged).
pub fn on_drag_moved(m: &mut NoteManager, id: Guid) {
    if !effects_on(m) {
        return;
    }
    let Some(w) = m.window(id).filter(|w| w.held.is_some() && w.motion.shake.is_some()) else { return };
    let (b, now) = (w.win.bounds(), time::now());
    #[cfg(test)]
    tests::observe("drag", now);
    let current = sample(b, now);
    let trail = &mut w.motion.trail;
    trail.push(current);
    let old = trail.partition_point(|p| current.ms - p.ms > 250).min(trail.len() - 2);
    trail.drain(..old);
    if tabs::hot_target(w).is_none() && w.motion.fade.as_ref().is_none_or(|f| !f.vanishes) {
        if let Some(shake) = &mut w.motion.shake {
            if shake.feed(current.x, current.y, current.ms) {
                let reversals = shake.reversals();
                if reversals >= ShakeDetector::TRIGGER {
                    fade_cycle(w, 0.0, 150.0, 520.0, 260.0, true);
                } else {
                    fade_cycle(w, 1.0 - 0.22 * reversals as f64, 90.0, 500.0, 220.0, false);
                }
            }
        }
    }
    track_bin(m, id, now);
}

/// The header was let go. `moved`: the note actually changed place.
pub fn end_drag(m: &mut NoteManager, id: Guid, moved: bool) {
    let cursor = input::cursor();
    let target = m.window(id).and_then(|w| tabs::hot_target(w));
    if let Some(into) = target.filter(|id| m.window(*id).is_some_and(|w| w.takes_drop_at(cursor))) {
        let Some(to) = m.window(into).map(|w| tabs::tab_point(w)) else { return };
        let animate = effects_on(m);
        let Some(w) = m.window(id) else { return };
        tabs::take_target(w);
        w.motion.shake = None;
        w.motion.fade = None;
        let b = w.win.bounds();
        close_bin(m, id);
        if animate && b.width > 0 {
            start_pull(m, id, b, to, Some(into));
        } else {
            m.merge_notes(id, into);
        }
        return;
    }
    tabs::clear_drop(m, id);
    let animate = effects_on(m);
    let Some(w) = m.window(id) else { return };
    if w.motion.shake.take().is_none() || !animate {
        close_bin(m, id);
        return;
    }
    if w.motion.fade.as_ref().is_none_or(|f| !f.vanishes) && w.win.opacity() < 1.0 {
        fade_to(w, 1.0, true);
    }
    let (hot, bin_win) = (w.motion.bin_hot, w.motion.bin_win);
    let b = w.win.bounds();
    let (vx, vy) = release_velocity(&w.motion.trail, time::now() as i64);
    let scale = w.win.scale() as f64;
    if hot && m.bin.as_ref().is_some_and(|bin| bin.win() == bin_win && bin.zone().contains(cursor)) {
        swallow(m, id);
        return;
    }
    if moved && vx.hypot(vy) >= 1100.0 * scale && start_flight(m, id, b, vx, vy, scale) {
        return;
    }
    close_bin(m, id);
}

/// Stops a flight on a new grab. A note already going into a slot finishes its trip.
pub fn stop_motion(m: &mut NoteManager, id: Guid) {
    let Some(w) = m.window(id).filter(|w| !w.motion.swallowing()) else { return };
    w.motion.travel = None;
    if w.motion.fade.is_none() && w.held.is_none() {
        time::cancel((w.win, FRAME));
    }
    close_bin(m, id);
}

/// The window is going away: nothing may keep running for it.
pub fn end_motion(m: &mut NoteManager, id: Guid) {
    tabs::clear_drop(m, id);
    close_bin(m, id);
    let Some(w) = m.window(id) else { return };
    let into = match w.motion.travel.take() {
        Some(Travel::Pull { into, .. }) => into,
        _ => None,
    };
    w.held = None;
    w.win.release_mouse();
    w.win.set_opacity(1.0);
    w.win.keep_layer(false);
    w.tabs.reset();
    w.squeeze = [Anim::fixed(1.0); 2];
    time::cancel((w.win, FRAME));
    w.motion = Motion::default();
    if let Some(into) = into {
        tabs::swell(m, into, false);
    }
}

fn fade_cycle(w: &mut NoteWindow, level: f64, down: f64, hold: f64, up: f64, vanishes: bool) {
    w.win.keep_layer(true);
    w.motion.fade = Some(Fade {
        down: Anim::new(w.win.opacity() as f64, level, down, OUT),
        up: Some(Anim::new(level, 1.0, up, OUT).after(down + hold)),
        vanishes,
    });
}

pub(super) fn fade_to(w: &mut NoteWindow, opacity: f64, effects: bool) {
    if !effects {
        w.motion.fade = None;
        w.win.set_opacity(1.0);
        w.win.keep_layer(false);
        return;
    }
    w.win.keep_layer(true);
    w.motion.fade = Some(Fade { down: Anim::new(w.win.opacity() as f64, opacity, 160.0, OUT), up: None, vanishes: false });
}

pub(super) fn finish_fade(w: &mut NoteWindow) {
    w.motion.fade = None;
    w.win.keep_layer(false);
}

fn tick_fade(w: &mut NoteWindow) {
    let Some(fade) = &w.motion.fade else { return };
    let step = if fade.down.running() { fade.down } else { fade.up.unwrap_or(fade.down) };
    w.win.set_opacity(step.value() as f32);
    if !step.running() && !fade.down.running() {
        let reset = fade.up.is_some();
        w.motion.fade = None;
        if step.target() == 1.0 || w.held.is_none() {
            w.win.keep_layer(false);
        }
        if reset {
            if let Some(shake) = &mut w.motion.shake {
                shake.reset();
            }
        }
    }
}

fn open_bin(m: &mut NoteManager, id: Guid, area: PixelRect) {
    let Some(w) = m.window(id) else { return };
    let win = w.win;
    w.motion.bin_area = Some(area);
    if let Some(mut old) = m.bin.take() {
        old.slide_out_and_close();
    }
    let mut bin = ArchiveBinWindow::new(true);
    bin.place_on(area, win);
    bin.slide_in();
    if let Some(w) = m.window(id) {
        w.motion.bin_win = bin.win();
    }
    m.bin = Some(bin);
}

fn track_bin(m: &mut NoteManager, id: Guid, now: f64) {
    let cursor = input::cursor();
    let Some(w) = m.window(id) else { return };
    let Some(held) = w.held else { return };
    let expected = w.motion.bin_win;
    let had_bin = m.bin.as_ref().is_some_and(|bin| bin.win() == expected);
    let Some(w) = m.window(id) else { return };
    let old = w.motion.bin_area.filter(|_| had_bin);
    if old.is_none() {
        let moved = (cursor.x - held.from.x).abs().max((cursor.y - held.from.y).abs()) as f32;
        if moved < 28.0 * w.win.scale() || now - w.motion.drag_started < 140.0 {
            return;
        }
    }
    if w.motion.areas.is_empty() {
        return;
    }
    let area = area_for(cursor, &w.motion.areas);
    let win = w.win;
    if old.is_none() {
        open_bin(m, id, area);
    } else if old != Some(area) {
        w.motion.bin_area = Some(area);
        if let Some(bin) = m.bin.as_mut() {
            bin.place_on(area, win);
            bin.slide_in();
        }
    }
    let hot = m.bin.as_ref().is_some_and(|bin| bin.zone().contains(cursor));
    if let Some(w) = m.window(id) {
        if std::mem::replace(&mut w.motion.bin_hot, hot) != hot {
            if let Some(bin) = m.bin.as_mut() {
                bin.set_hot(hot);
            }
        }
    }
}

fn close_bin(m: &mut NoteManager, id: Guid) {
    let Some(w) = m.window(id) else { return };
    w.motion.bin_hot = false;
    let bin_win = w.motion.bin_win;
    if w.motion.bin_area.take().is_some() && m.bin.as_ref().is_some_and(|bin| bin.win() == bin_win) {
        if let Some(mut bin) = m.bin.take() {
            bin.slide_out_and_close();
        }
    }
}

fn start_flight(m: &mut NoteManager, id: Guid, b: PixelRect, vx: f64, vy: f64, scale: f64) -> bool {
    let Some(w) = m.window(id) else { return false };
    if w.motion.areas.is_empty() {
        return false;
    }
    let area = area_for(PixelPoint { x: b.x + b.width / 2, y: b.y + b.height / 2 }, &w.motion.areas);
    let padding = 12.0 * scale;
    let (min_x, min_y) = (area.x as f64 - padding, area.y as f64 - padding);
    let (max_x, max_y) = ((area.right() - b.width) as f64 + padding, (area.bottom() - b.height) as f64 + padding);
    if max_x <= min_x || max_y <= min_y {
        return false;
    }
    let speed = (5200.0 * scale / vx.hypot(vy)).min(1.0);
    let flight = Flight::new(b.x as f64, b.y as f64, vx * speed, vy * speed, min_x, min_y, max_x, max_y);
    let now = time::now();
    w.motion.travel = Some(Travel::Flight { flight, bounds: b, start: now, last: now });
    if w.motion.bin_area.is_none() {
        open_bin(m, id, area);
    }
    true
}

fn swallow(m: &mut NoteManager, id: Guid) {
    let Some(bin) = &mut m.bin else { return };
    let to = bin.center();
    bin.set_hot(true);
    if let Some(from) = m.window(id).map(|w| w.win.bounds()) {
        start_pull(m, id, from, to, None);
    }
}

fn start_pull(m: &mut NoteManager, id: Guid, from: PixelRect, to: PixelPoint, into: Option<Guid>) {
    let Some(w) = m.window(id) else { return };
    if w.motion.drawn_scale.iter().all(|scale| *scale > 0.0) {
        w.motion.frozen = w.win.layer_pixels().and_then(|pixels| Image::new(&pixels).ok())
            .map(|image| Frozen { image, scale: w.motion.drawn_scale });
    }
    w.win.set_opacity(if into.is_some() { 0.8 } else { 1.0 });
    w.motion.fade = None;
    w.win.keep_layer(false);
    w.motion.travel = Some(Travel::Pull { from, to, start: time::now(), into });
}

fn pulled(from: PixelRect, to: PixelPoint, pull: f64, round: bool) -> PixelPoint {
    let x = from.x as f64 + (to.x as f64 - (from.x as f64 + from.width as f64 / 2.0)) * pull;
    let y = from.y as f64 + (to.y as f64 - (from.y as f64 + from.height as f64 / 2.0)) * pull;
    let pixel = |v: f64| if round { v.round_ties_even() as i32 } else { v as i32 };
    PixelPoint { x: pixel(x), y: pixel(y) }
}

fn frame(m: &mut NoteManager, id: Guid) -> bool {
    let effects = effects_on(m);
    let Some(w) = m.window(id) else { return false };
    if !w.win.visible() {
        end_motion(m, id);
        return false;
    }
    let held = w.held.is_some();
    if held && !effects {
        close_bin(m, id);
    }
    if held {
        tabs::track_drop(m, id);
    }
    let Some(w) = m.window(id) else { return false };
    if effects {
        tick_fade(w);
    } else if w.motion.fade.take().is_some() {
        w.win.set_opacity(1.0);
        w.win.keep_layer(false);
    }
    let now = time::now();
    let win = w.win;
    let bin_win = w.motion.bin_win;
    match &mut w.motion.travel {
        Some(Travel::Flight { flight, bounds, start, last }) if effects => {
            #[cfg(test)]
            tests::observe("flight", now);
            let seconds = ((now - *last) / 1000.0).min(0.05);
            if seconds < 0.004 {
                return true;
            }
            *last = now;
            let moving = flight.step(seconds);
            let at = PixelRect { x: flight.x.round_ties_even() as i32, y: flight.y.round_ties_even() as i32, ..*bounds };
            let flying = moving && now - *start <= 3500.0;
            win.move_to(PixelPoint { x: at.x, y: at.y });
            if bin_win != WinId::NONE && m.bin.as_ref().is_some_and(|bin| bin.win() == bin_win && at.contains(bin.center())) {
                swallow(m, id);
            } else if !flying {
                stop_motion(m, id);
            }
        }
        Some(Travel::Flight { .. }) => stop_motion(m, id),
        Some(Travel::Pull { from, to, start, into }) => {
            #[cfg(test)]
            tests::observe("absorb", now);
            let absorb = into.is_some();
            let t = if effects { ((now - *start) / if absorb { 230.0 } else { 240.0 }).min(1.0) } else { 1.0 };
            if t < 1.0 {
                let pull = if absorb { t * t * (2.0 - t) } else { t * t };
                let x = if absorb { 0.9 - 0.82 * pull } else { 1.0 - 0.85 * pull };
                let y = if absorb { x * (1.0 - 0.35 * pull) } else { x };
                let alpha = if absorb { 0.8 - 0.5 * pull } else { 1.0 - pull };
                w.squeeze = [Anim::fixed(x), Anim::fixed(y)];
                win.present_at(pulled(*from, *to, pull, !absorb), alpha as f32);
            } else {
                let into = *into;
                let origin = w.motion.origin;
                w.motion.travel = None;
                w.motion.frozen = None;
                if let Some(into) = into {
                    if m.window(into).is_some_and(|w| w.win.visible()) {
                        m.merge_notes(id, into);
                    } else if let Some(w) = m.window(id) {
                        w.squeeze = [Anim::fixed(1.0); 2];
                        w.win.set_opacity(1.0);
                        w.win.invalidate();
                    }
                } else {
                    archive(m, id, origin);
                }
            }
        }
        None => {}
    }
    m.window(id).is_some_and(|w| held || w.motion.fade.is_some() || w.motion.travel.is_some())
}

fn archive(m: &mut NoteManager, id: Guid, origin: PixelRect) {
    if let Some(w) = m.window(id) {
        w.motion.bin_area = None;
    }
    if let Some(bin) = &mut m.bin {
        bin.swallow();
        let win = bin.win();
        time::timer((WinId::NONE, "swallowed a note"), 380.0, move |a: &mut App| {
            if a.notes.bin.as_ref().is_some_and(|bin| bin.win() == win) {
                if let Some(mut bin) = a.notes.bin.take() {
                    bin.slide_out_and_close();
                }
            }
        });
    }
    let mut tabs = m.tabs(id);
    tabs.sort_by_key(|tab| *tab == id);
    for tab in tabs {
        m.archive_note(tab);
        if let Some(n) = m.note_mut(tab) {
            (n.x, n.y, n.width, n.height) = (origin.x, origin.y, origin.width, origin.height);
        }
    }
    m.note_moved();
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::note_manager::NewNote;
    use opennote_ui::{editor::Pos, run};
    use std::{cell::RefCell, collections::BTreeMap, path::PathBuf, time::{Duration, Instant}};
    use windows::Win32::{Foundation::{LPARAM, WPARAM}, UI::WindowsAndMessaging::*};

    thread_local! {
        static FRAMES: RefCell<BTreeMap<&'static str, Vec<f64>>> = RefCell::default();
    }

    pub(super) fn observe(kind: &'static str, at: f64) {
        FRAMES.with_borrow_mut(|samples| samples.entry(kind).or_default().push(at));
    }

    fn test_directory() -> Option<PathBuf> {
        #[link(name = "kernel32")]
        unsafe extern "system" { fn SetErrorMode(flags: u32) -> u32; }
        unsafe { SetErrorMode(0x8003); }
        assert!(input::testing(), "set OPENNOTE_TEST_INPUT=1");
        std::env::var_os("OPENNOTE_MOTION_CHECK_DIR").map(PathBuf::from)
    }

    pub(super) fn wait(ms: u64) {
        let end = Instant::now() + Duration::from_millis(ms);
        loop {
            run::pump();
            let now = Instant::now();
            if now >= end {
                break;
            }
            let remaining = (end - now).as_micros().div_ceil(1000) as u32;
            unsafe { MsgWaitForMultipleObjectsEx(None, remaining, QS_ALLINPUT, MWMO_INPUTAVAILABLE) };
        }
    }

    fn post_mouse(win: WinId, msg: u32, screen: PixelPoint) {
        let b = win.bounds();
        let x = (screen.x - b.x) as u16 as u32;
        let y = (screen.y - b.y) as u16 as u32;
        unsafe { PostMessageW(Some(win.hwnd()), msg, WPARAM(usize::from(msg != WM_LBUTTONUP)), LPARAM((x | y << 16) as isize)).unwrap(); }
    }

    pub(super) fn mouse(win: WinId, msg: u32, screen: PixelPoint) {
        post_mouse(win, msg, screen);
        run::pump();
    }

    pub(super) fn point(win: WinId, x: i32, y: i32) -> PixelPoint {
        let b = win.bounds();
        PixelPoint { x: b.x + (x as f32 * win.scale()) as i32, y: b.y + (y as f32 * win.scale()) as i32 }
    }

    fn settle() { wait(700); }

    #[test]
    #[ignore = "requires OPENNOTE_TEST_INPUT=1, an isolated test directory and Windows desktop"]
    fn scripted_notes() {
        let dir = test_directory().unwrap().join(format!("script-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        run::install(App::scripted(dir.clone()));
        let area = super::super::work_areas()[0];
        let notes: Vec<_> = run::with(|a: &mut App| {
            a.notes.settings.note_effects = true;
            a.notes.settings.keep_notes_on_top = false;
            (0..6).map(|i| {
                let id = a.notes.create_note(NewNote { heading: format!("Script {i}"), text: "abcd".into(), activate: false, ..Default::default() });
                let w = a.notes.window(id).unwrap();
                let b = w.win.bounds();
                w.win.set_bounds(PixelRect { x: area.x + 35 + (i % 3) * 350, y: area.y + 60 + (i / 3) * 310, ..b });
                (id, w.win)
            }).collect()
        });
        settle();
        assert!(time::animations_on(), "the frame test needs Windows animations enabled");
        let (id, win) = notes[0];
        let (target, target_win) = notes[1];
        win.raise();
        let b = point(win, 105, 28);
        mouse(win, WM_LBUTTONDOWN, b);
        let mut step = 0;
        run::with(|_: &mut App| time::frames((win, "scripted drag input"), move |_: &mut App| {
            step += 1;
            post_mouse(win, WM_MOUSEMOVE, PixelPoint { x: b.x + step * 3, ..b });
            step < 24
        }));
        wait(650);
        FRAMES.with_borrow_mut(|samples| {
            let sample = samples.remove("drag").unwrap();
            samples.insert("sample drag", sample);
        });
        wait(130);
        mouse(win, WM_LBUTTONUP, input::cursor());
        let b = point(win, 105, 28);
        mouse(win, WM_LBUTTONDOWN, b);
        for i in 0..8 {
            let stride = (140.0 * win.scale()) as i32;
            mouse(win, WM_MOUSEMOVE, PixelPoint { x: b.x + if i % 2 == 0 { stride } else { -stride }, ..b });
            wait(130);
            if run::with(|a: &mut App| a.notes.window(id).unwrap().motion.fade.as_ref().is_some_and(|f| f.vanishes)) {
                break;
            }
        }
        wait(180);
        assert!(win.opacity() <= 0.01, "four hand-sized reversals fade the note away");
        mouse(win, WM_LBUTTONUP, input::cursor());
        wait(1000);
        assert_eq!(win.opacity(), 1.0);

        let start = PixelRect { x: area.right() - win.bounds().width - 220, y: area.y + 60, ..win.bounds() };
        run::with(|_: &mut App| win.set_bounds(start));
        let b = point(win, 110, 28);
        mouse(win, WM_LBUTTONDOWN, b);
        wait(20);
        for i in 1..=3 {
            mouse(win, WM_MOUSEMOVE, PixelPoint { x: b.x + 45 * i, ..b });
            wait(17);
        }
        mouse(win, WM_LBUTTONUP, input::cursor());
        wait(490);
        assert!(run::with(|a: &mut App| matches!(&a.notes.window(id).unwrap().motion.travel,
            Some(Travel::Flight { flight, .. }) if flight.bounces > 0)), "throw must reach and bounce off the monitor edge");
        wait(2400);

        run::with(|_: &mut App| {
            win.set_bounds(PixelRect { x: area.x + 35, y: area.y + 60, ..start });
            win.raise();
        });
        let b = point(win, 150, 28);
        let top = point(target_win, 120, 28);
        assert!(run::with(|a: &mut App| a.notes.window(target).unwrap().takes_drop_at(top)));
        assert!(!run::with(|a: &mut App| a.notes.window(target).unwrap().takes_drop_at(point(target_win, 120, 130))));
        assert_eq!(run::with(|a: &mut App| a.notes.note_under(id, top)), Some(target));
        mouse(win, WM_LBUTTONDOWN, b);
        mouse(win, WM_MOUSEMOVE, top);
        wait(320);
        assert_eq!(run::with(|a: &mut App| tabs::hot_target(a.notes.window(id).unwrap())), Some(target));
        assert!(run::with(|a: &mut App| a.notes.window(target).unwrap().squeeze[0].value() > 1.0));
        mouse(win, WM_LBUTTONUP, top);
        assert!(win.visible() && target_win.visible(), "the target stays underneath during the pull");
        wait(400);
        assert!(win.visible() && !target_win.visible());
        assert_eq!(run::with(|a: &mut App| a.notes.tabs(id)), vec![target, id]);

        let far_tab = point(win, 150, 30);
        mouse(win, WM_LBUTTONDOWN, far_tab);
        mouse(win, WM_MOUSEMOVE, point(win, 45, 30));
        mouse(win, WM_LBUTTONUP, point(win, 45, 30));
        assert_eq!(run::with(|a: &mut App| a.notes.tabs(id)), vec![id, target]);
        mouse(win, WM_LBUTTONDOWN, point(win, 48, 30));
        mouse(win, WM_MOUSEMOVE, point(win, 48, 82));
        assert!(run::with(|a: &mut App| a.notes.window(id).unwrap().held.is_some()));
        assert!(win.visible() && target_win.visible());
        mouse(win, WM_LBUTTONUP, input::cursor());

        let file = dir.join("copied.wav");
        std::fs::write(&file, b"scripted attachment").unwrap();
        run::with(|a: &mut App| {
            a.notes.window(id).unwrap().editor.select(Pos::new(0, 1), Pos::new(0, 3));
            super::super::media::insert_files(&mut a.notes, id, vec![file], None);
        });
        wait(150);
        let text = run::with(|a: &mut App| a.notes.note(id).unwrap().text.clone());
        assert!(text.starts_with("a\r\n![voice](voice/") && text.ends_with(")\r\nd"), "{text:?}");
        run::with(|a: &mut App| {
            a.notes.merge_notes(id, target);
            a.notes.close_note(target);
        });
        assert!(win.visible() && !target_win.visible());
        assert_eq!(run::with(|a: &mut App| a.notes.tabs(id)), vec![id]);
        let (other, other_win) = notes[2];
        run::with(|a: &mut App| {
            a.notes.merge_notes(id, other);
            a.notes.close_note(id);
        });
        assert!(!win.visible() && other_win.visible());
        run::with(|a: &mut App| {
            a.notes.show_note(id);
            a.notes.close_all_tabs(id);
        });
        assert!(!other_win.visible());
        run::with(|a: &mut App| a.notes.shutdown());

        FRAMES.with_borrow(|samples| {
            for (key, phase) in [("sample drag", "drag"), ("flight", "flight"), ("absorb", "absorb")] {
                let mut gaps: Vec<_> = samples[key].windows(2).map(|pair| pair[1] - pair[0]).collect();
                gaps.sort_by(f64::total_cmp);
                let p = |n: usize| gaps[((gaps.len() * n).div_ceil(100)).saturating_sub(1)];
                println!("{phase}: {} intervals, p50 {:.2} ms, p95 {:.2} ms, max {:.2} ms", gaps.len(), p(50), p(95), p(100));
            }
        });
    }

    #[test]
    #[ignore = "requires the motion picture fixture"]
    fn pictures_of_tabs_bar_and_cover() {
        let dir = test_directory().unwrap();
        run::install(App::scripted(dir.join("data")));
        run::with(|a: &mut App| a.notes.restore_windows());
        wait(200);
        let cards = run::with(|a: &mut App| {
            let notes: Vec<_> = a.notes.notes().iter().map(|n| (n.id, n.heading.split('|').next().unwrap().to_owned())).collect();
            notes.into_iter().filter_map(|(id, tag)| Some((tag, a.notes.window(id)?.win))).collect::<Vec<_>>()
        });
        for (tag, win) in cards {
            run::with(|a: &mut App| {
                let id = a.notes.notes().iter().find(|n| n.heading.split('|').next() == Some(tag.as_str())).unwrap().id;
                let w = a.notes.window(id).unwrap();
                if tag.starts_with("bar") {
                    w.media.sample_bar(false);
                } else if tag.starts_with("cover") {
                    w.tabs.sample_cover();
                }
            });
            if tag.starts_with("bar") {
                let _ = run::picture(win);
                run::with(|a: &mut App| {
                    let id = a.notes.notes().iter().find(|n| n.heading == tag).unwrap().id;
                    a.notes.window(id).unwrap().media.sample_bar(true);
                });
            }
            let png = run::picture(win).to_png().unwrap();
            std::fs::write(dir.join("rs").join(format!("{tag}.png")), png).unwrap();
        }
        run::with(|a: &mut App| a.notes.shutdown());
    }

    #[test]
    fn the_pull_ends_with_the_note_centered_on_the_slot() {
        let from = PixelRect::new(-100, 20, 201, 249);
        let to = PixelPoint { x: -200, y: 400 };
        assert_eq!(pulled(from, to, 0.0, false), PixelPoint { x: -100, y: 20 });
        assert_eq!(pulled(from, to, 1.0, false), PixelPoint { x: -300, y: 275 });
        assert_eq!(pulled(from, to, 1.0, true), PixelPoint { x: -300, y: 276 });
    }
}

#[cfg(test)]
#[path = "../../../tests/support/churn.rs"]
mod churn;
