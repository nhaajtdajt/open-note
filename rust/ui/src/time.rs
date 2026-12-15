//! Timers and animations. Nothing ticks while nothing runs: idle CPU is zero.

use crate::run::{self, erase, erase_mut, AppFn, AppFnMut, Application, WinId};
use std::cell::{Cell, RefCell};
use std::f64::consts::PI;
use std::sync::OnceLock;
use std::time::Instant;
use windows::Win32::UI::WindowsAndMessaging::{KillTimer, SetTimer, SystemParametersInfoW, SPI_GETCLIENTAREAANIMATION, SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS};

/// Milliseconds since the app started.
pub fn now() -> f64 {
    static START: OnceLock<Instant> = OnceLock::new();
    START.get_or_init(Instant::now).elapsed().as_secs_f64() * 1000.0
}

// ---------- Easing: WPF's functions, with its names and defaults ----------

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Ease {
    Linear,
    QuadIn,
    QuadOut,
    QuadInOut,
    QuarticIn,
    QuarticOut,
    SineIn,
    SineOut,
    SineInOut,
    /// BackEase with its Amplitude (WPF's default is 1).
    BackOut(f64),
    /// ElasticEase with its Oscillations and Springiness (WPF's defaults are 3 and 3).
    ElasticOut(u32, f64),
}

impl Ease {
    pub fn at(self, t: f64) -> f64 {
        let t = t.clamp(0.0, 1.0);
        let out = |f: &dyn Fn(f64) -> f64| 1.0 - f(1.0 - t);
        let both = |f: &dyn Fn(f64) -> f64| if t < 0.5 { f(t * 2.0) / 2.0 } else { (1.0 - f((1.0 - t) * 2.0)) / 2.0 + 0.5 };
        let quad = |t: f64| t * t;
        let quartic = |t: f64| t.powi(4);
        let sine = |t: f64| 1.0 - (PI / 2.0 * (1.0 - t)).sin();
        match self {
            Ease::Linear => t,
            Ease::QuadIn => quad(t),
            Ease::QuadOut => out(&quad),
            Ease::QuadInOut => both(&quad),
            Ease::QuarticIn => quartic(t),
            Ease::QuarticOut => out(&quartic),
            Ease::SineIn => sine(t),
            Ease::SineOut => out(&sine),
            Ease::SineInOut => both(&sine),
            Ease::BackOut(amplitude) => out(&|t| t.powi(3) - t * amplitude.max(0.0) * (PI * t).sin()),
            Ease::ElasticOut(swings, spring) => out(&|t| {
                let grown = if spring.abs() < 1e-9 { t } else { ((spring * t).exp() - 1.0) / (spring.exp() - 1.0) };
                grown * ((PI * 2.0 * swings as f64 + PI / 2.0) * t).sin()
            }),
        }
    }
}

/// "Show animations in Windows" (Settings > Accessibility > Visual effects).
pub fn animations_on() -> bool {
    ANIMATIONS.with(|on| match on.get() {
        Some(on) => on,
        None => {
            let mut value = windows::core::BOOL(1);
            let _ = unsafe { SystemParametersInfoW(SPI_GETCLIENTAREAANIMATION, 0, Some((&raw mut value).cast()), SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS(0)) };
            on.set(Some(value.as_bool()));
            value.as_bool()
        }
    })
}

pub(crate) fn settings_changed() {
    ANIMATIONS.with(|on| on.set(None));
}

thread_local! {
    static ANIMATIONS: Cell<Option<bool>> = const { Cell::new(None) };
    /// Set when a running animation was read: the window being painted needs another frame.
    static RUNNING: Cell<bool> = const { Cell::new(false) };
}

/// A value on its way. Read it in `paint` ([`Anim::get`]): while it moves, the window keeps being
/// painted; once it has arrived nothing runs any more.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Anim {
    from: f64,
    to: f64,
    start: f64,
    ms: f64,
    ease: Ease,
}

impl Anim {
    /// Not moving.
    pub const fn fixed(value: f64) -> Self {
        Self { from: value, to: value, start: 0.0, ms: 0.0, ease: Ease::Linear }
    }

    /// Starts now; already there when Windows' animations are off.
    pub fn new(from: f64, to: f64, ms: f64, ease: Ease) -> Self {
        Self { from, to, start: now(), ms: if animations_on() { ms } else { 0.0 }, ease }
    }

    /// The same, after a wait.
    pub fn after(mut self, wait_ms: f64) -> Self {
        if self.ms > 0.0 {
            self.start += wait_ms;
        }
        self
    }

    /// Goes to another value from wherever it is now (what WPF does when an animation has no From).
    pub fn go(&mut self, to: f64, ms: f64, ease: Ease) {
        *self = Self::new(self.value(), to, ms, ease);
    }

    pub fn set(&mut self, value: f64) {
        *self = Self::fixed(value);
    }

    pub fn target(&self) -> f64 {
        self.to
    }

    pub fn running(&self) -> bool {
        self.ms > 0.0 && now() < self.start + self.ms
    }

    /// The value now, without asking for another frame.
    pub fn value(&self) -> f64 {
        if self.ms <= 0.0 {
            return self.to;
        }
        let t = (now() - self.start) / self.ms;
        if t >= 1.0 { self.to } else { self.from + (self.to - self.from) * self.ease.at(t) }
    }

    /// The value now, for `paint`.
    pub fn get(&self) -> f32 {
        if self.running() {
            RUNNING.set(true);
        }
        self.value() as f32
    }
}

/// Asks for another frame of the window being painted (for something that moves without an [`Anim`]).
pub fn keep_painting() {
    RUNNING.set(true);
}

// ---------- Timers ----------

/// Who a timer belongs to: one window has one timer of a name, and starting it again restarts it.
/// They end with their window.
pub type TimerKey = (WinId, &'static str);

struct Timer {
    key: TimerKey,
    due: f64,
    call: AppFn,
}

struct Frames {
    key: (WinId, FrameName),
    call: AppFnMut,
}

#[derive(PartialEq)]
enum FrameName {
    Name(&'static str),
    Instance(u64),
}

#[derive(Default)]
pub(crate) struct Scheduler {
    timers: RefCell<Vec<Timer>>,
    frames: RefCell<Vec<Frames>>,
    repaint: RefCell<Vec<WinId>>,
    ticking: Cell<bool>,
}

const TIMER: usize = 1;
const FRAME: usize = 2;
/// Windows rounds it up to its own tick, about 64 times a second.
const FRAME_MS: u32 = 10;

/// Runs `call` once, `ms` from now, unless the timer is started again or cancelled before.
pub fn timer<A: Application>(key: TimerKey, ms: f64, call: impl FnOnce(&mut A) + 'static) {
    timer_raw(key, ms, erase(call));
}

pub(crate) fn timer_raw(key: TimerKey, ms: f64, call: AppFn) {
    let s = &run::ui().time;
    let mut timers = s.timers.borrow_mut();
    timers.retain(|t| t.key != key);
    timers.push(Timer { key, due: now() + ms, call });
    drop(timers);
    arm();
}

/// Stops a timer, or the calls of [`frames`] of that name.
pub fn cancel(key: TimerKey) {
    let s = &run::ui().time;
    s.timers.borrow_mut().retain(|t| t.key != key);
    s.frames.borrow_mut().retain(|f| f.key != (key.0, FrameName::Name(key.1)));
    arm();
}

/// Calls `call` on every frame until it says false (for what isn't drawn: a window that flies, its opacity).
pub fn frames<A: Application>(key: TimerKey, call: impl FnMut(&mut A) -> bool + 'static) {
    frames_raw(key, erase_mut(call));
}

pub(crate) fn frames_raw(key: TimerKey, call: AppFnMut) {
    add_frames((key.0, FrameName::Name(key.1)), call);
}

/// Each attachment has its own callback, even when they share a window.
pub fn attachment_frames<A: Application>(win: WinId, id: u64, call: impl FnMut(&mut A) -> bool + 'static) {
    add_frames((win, FrameName::Instance(id)), erase_mut(call));
}

pub fn cancel_attachment_frames(win: WinId, id: u64) {
    run::ui().time.frames.borrow_mut().retain(|f| f.key != (win, FrameName::Instance(id)));
}

fn add_frames(key: (WinId, FrameName), call: AppFnMut) {
    let s = &run::ui().time;
    let mut frames = s.frames.borrow_mut();
    frames.retain(|f| f.key != key);
    frames.push(Frames { key, call });
    drop(frames);
    tick(s);
}

fn tick(s: &Scheduler) {
    if !s.ticking.replace(true) {
        unsafe { SetTimer(Some(run::ui().hub()), FRAME, FRAME_MS, None) };
    }
}

fn arm() {
    let ui = run::ui();
    let next = ui.time.timers.borrow().iter().map(|t| t.due).min_by(f64::total_cmp);
    unsafe {
        match next {
            Some(due) => {
                SetTimer(Some(ui.hub()), TIMER, (due - now()).clamp(1.0, 1e9).ceil() as u32, None);
            }
            None => {
                let _ = KillTimer(Some(ui.hub()), TIMER);
            }
        }
    }
}

/// Runs a paint and notices whether it needs another frame.
pub(crate) fn painting(win: WinId, paint: impl FnOnce()) {
    RUNNING.set(false);
    paint();
    if RUNNING.replace(false) {
        let s = &run::ui().time;
        let mut repaint = s.repaint.borrow_mut();
        if !repaint.contains(&win) {
            repaint.push(win);
        }
        drop(repaint);
        tick(s);
    }
}

pub(crate) fn window_gone(win: WinId) {
    let s = &run::ui().time;
    s.timers.borrow_mut().retain(|t| t.key.0 != win);
    s.frames.borrow_mut().retain(|f| f.key.0 != win);
    s.repaint.borrow_mut().retain(|w| *w != win);
}

/// WM_TIMER of the hub window.
pub(crate) fn on_timer(id: usize) {
    let ui = run::ui();
    let s = &ui.time;
    if id == TIMER {
        let mut due = vec![];
        let mut timers = s.timers.borrow_mut();
        let time = now();
        let mut i = 0;
        while i < timers.len() {
            if timers[i].due <= time + 1.0 { due.push(timers.remove(i)) } else { i += 1 }
        }
        drop(timers);
        due.sort_by(|a, b| a.due.total_cmp(&b.due));
        for t in due {
            ui.later_raw(t.call);
        }
        arm();
        ui.drain();
        return;
    }
    let windows = std::mem::take(&mut *s.repaint.borrow_mut());
    let calls = std::mem::take(&mut *s.frames.borrow_mut());
    for win in windows {
        win.invalidate();
    }
    for mut f in calls {
        let goes_on = ui.guard(|| ui.with_app(|app| (f.call)(app))).unwrap_or(Some(false));
        let mut frames = s.frames.borrow_mut();
        // It may have been started again from its own call: that one counts.
        if goes_on != Some(false) && (f.key.0 == WinId::NONE || f.key.0.exists()) && !frames.iter().any(|o| o.key == f.key) {
            frames.push(f);
        }
    }
    if s.frames.borrow().is_empty() && s.repaint.borrow().is_empty() {
        s.ticking.set(false);
        let _ = unsafe { KillTimer(Some(ui.hub()), FRAME) };
    }
    ui.drain();
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Values computed by WPF's own classes (.NET 10).
    #[test]
    fn easings_match_wpf() {
        let cases = [
            (Ease::QuadOut, [0.4375, 0.75, 0.9375]),
            (Ease::QuadIn, [0.0625, 0.25, 0.5625]),
            (Ease::QuarticOut, [0.68359375, 0.9375, 0.99609375]),
            (Ease::SineInOut, [0.146446609406726, 0.5, 0.853553390593274]),
            (Ease::BackOut(0.8), [1.0023890687119286, 1.275, 1.1257963562373094]),
            (Ease::ElasticOut(2, 5.0), [1.2602242436232431, 0.9463601664985088, 1.006464911250322]),
        ];
        for (ease, want) in cases {
            for (t, want) in [0.25, 0.5, 0.75].into_iter().zip(want) {
                assert!((ease.at(t) - want).abs() < 1e-9, "{ease:?} at {t}: {} instead of {want}", ease.at(t));
            }
            assert!(ease.at(0.0).abs() < 1e-9 && (ease.at(1.0) - 1.0).abs() < 1e-9);
        }
    }
}
