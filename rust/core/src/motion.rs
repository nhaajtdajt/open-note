/// Where a dragged note was, and when (milliseconds on a steady clock).
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct MotionSample {
    pub x: f64,
    pub y: f64,
    pub ms: i64,
}

const LOOK_BACK_MS: i64 = 90; // speed is measured over the last moments of the drag only
const MAX_IDLE_MS: i64 = 110; // holding still before letting go means "put it down", not "throw it"
const SPARSE_MS: i64 = 180; // window updates can be sparse while the PC is busy: still use the last two

/// How fast a note was moving when the mouse button was let go (`Throw.ReleaseVelocity`):
/// pixels per second, or (0, 0) when the note was set down gently.
pub fn release_velocity(samples: &[MotionSample], release_ms: i64) -> (f64, f64) {
    let [.., before_last, last] = samples else { return (0.0, 0.0) };
    if release_ms - last.ms > MAX_IDLE_MS {
        return (0.0, 0.0);
    }
    let mut first = samples.len() - 1;
    while first > 0 && last.ms - samples[first - 1].ms <= LOOK_BACK_MS {
        first -= 1;
    }
    if first == samples.len() - 1 && last.ms - before_last.ms <= SPARSE_MS {
        first -= 1;
    }
    let from = samples[first];
    let seconds = (last.ms - from.ms) as f64 / 1000.0;
    if seconds < 0.015 {
        (0.0, 0.0)
    } else {
        ((last.x - from.x) / seconds, (last.y - from.y) / seconds)
    }
}

const MAX_STROKE_MS: i64 = 320; // each stroke must be quick…
const WINDOW_MS: i64 = 1500; // …and the strokes must follow each other
const SAME_SHAKE_MS: i64 = 120; // a diagonal shake turns both axes at once: one turn, not two
const TURN_DISTANCE: f64 = 14.0; // moving back this far means the direction changed

/// Recognises a note being shaken: several quick, long strokes back and forth. Ordinary
/// repositioning (one long move, a small correction) never counts.
#[derive(Debug, Clone)]
pub struct ShakeDetector {
    min_stroke: f64,
    x: Stroke,
    y: Stroke,
    turns: Vec<i64>,
}

impl ShakeDetector {
    /// Direction changes that make a shake.
    pub const TRIGGER: usize = 4;

    pub fn new(min_stroke: f64) -> Self {
        ShakeDetector { min_stroke, x: Stroke::default(), y: Stroke::default(), turns: vec![] }
    }

    /// Direction changes in the last moments.
    pub fn reversals(&self) -> usize {
        self.turns.len()
    }

    pub fn reset(&mut self) {
        self.turns.clear();
    }

    /// True when this position completed another direction change.
    pub fn feed(&mut self, x: f64, y: f64, ms: i64) -> bool {
        self.turns.retain(|t| ms - t <= WINDOW_MS);
        let turned = self.x.feed(x, ms, self.min_stroke) | self.y.feed(y, ms, self.min_stroke);
        if !turned || self.turns.last().is_some_and(|t| ms - t < SAME_SHAKE_MS) {
            return false;
        }
        self.turns.push(ms);
        true
    }
}

/// Follows one axis: its current stroke and when the direction last flipped.
#[derive(Debug, Clone, Default)]
struct Stroke {
    started: bool,
    direction: i32,
    start: f64,
    far: f64,
    start_ms: i64,
    far_ms: i64,
}

impl Stroke {
    fn feed(&mut self, v: f64, ms: i64, min_stroke: f64) -> bool {
        if !self.started {
            *self = Stroke { started: true, direction: 0, start: v, far: v, start_ms: ms, far_ms: ms };
            return false;
        }
        if self.direction == 0 {
            if (v - self.start).abs() >= TURN_DISTANCE {
                (self.direction, self.far, self.far_ms) = (if v > self.start { 1 } else { -1 }, v, ms);
            }
            return false;
        }
        let direction = self.direction as f64;
        if (v - self.far) * direction >= 0.0 {
            if v != self.far {
                (self.far, self.far_ms) = (v, ms); // still going the same way
            }
            return false;
        }
        if (self.far - v) * direction < TURN_DISTANCE {
            return false; // a small wobble
        }
        let strong = (self.far - self.start).abs() >= min_stroke && self.far_ms - self.start_ms <= MAX_STROKE_MS;
        *self = Stroke { started: true, direction: -self.direction, start: self.far, start_ms: self.far_ms, far: v, far_ms: ms };
        strong
    }
}

/// A note sliding after being thrown: it slows down, and bounces off the four edges of its
/// area. Positions are the window's top-left corner, in pixels.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Flight {
    min_x: f64,
    min_y: f64,
    max_x: f64,
    max_y: f64,
    pub x: f64,
    pub y: f64,
    pub vx: f64,
    pub vy: f64,
    pub bounces: i32,
}

impl Flight {
    /// Speed fades by this factor of e per second (a higher number stops sooner).
    pub const DRAG: f64 = 3.0;
    /// Share of its speed a note keeps after hitting an edge.
    pub const BOUNCE: f64 = 0.72;
    pub const REST_SPEED: f64 = 40.0;

    /// The window's top-left corner may travel inside the box from (min_x, min_y) to (max_x, max_y).
    #[allow(clippy::too_many_arguments)]
    pub fn new(x: f64, y: f64, vx: f64, vy: f64, min_x: f64, min_y: f64, max_x: f64, max_y: f64) -> Self {
        let (max_x, max_y) = (min_x.max(max_x), min_y.max(max_y));
        Flight { min_x, min_y, max_x, max_y, x: x.clamp(min_x, max_x), y: y.clamp(min_y, max_y), vx, vy, bounces: 0 }
    }

    /// Moves on by `seconds`. Returns false once it has come to rest.
    pub fn step(&mut self, seconds: f64) -> bool {
        let slow = (-Self::DRAG * seconds).exp();
        self.vx *= slow;
        self.vy *= slow;
        (self.x, self.vx) = self.reflect(self.x + self.vx * seconds, self.vx, self.min_x, self.max_x);
        (self.y, self.vy) = self.reflect(self.y + self.vy * seconds, self.vy, self.min_y, self.max_y);
        (self.vx * self.vx + self.vy * self.vy).sqrt() >= Self::REST_SPEED
    }

    fn reflect(&mut self, p: f64, v: f64, min: f64, max: f64) -> (f64, f64) {
        if p < min {
            self.bounces += 1;
            return (max.min(min + (min - p)), -v * Self::BOUNCE);
        }
        if p > max {
            self.bounces += 1;
            return (min.max(max - (p - max)), -v * Self::BOUNCE);
        }
        (p, v)
    }
}
