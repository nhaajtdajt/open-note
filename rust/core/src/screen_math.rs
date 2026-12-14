//! Keeps notes reachable when monitors are unplugged, rearranged or change resolution.
//! Sums wrap around like C#'s, so absurd numbers in a hand-edited notes.json can't stop the app.

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct PixelPoint {
    pub x: i32,
    pub y: i32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct PixelRect {
    pub x: i32,
    pub y: i32,
    pub width: i32,
    pub height: i32,
}

impl PixelRect {
    pub const fn new(x: i32, y: i32, width: i32, height: i32) -> Self {
        PixelRect { x, y, width, height }
    }

    pub fn right(&self) -> i32 {
        self.x.wrapping_add(self.width)
    }

    pub fn bottom(&self) -> i32 {
        self.y.wrapping_add(self.height)
    }

    pub fn contains(&self, p: PixelPoint) -> bool {
        p.x >= self.x && p.x < self.right() && p.y >= self.y && p.y < self.bottom()
    }

    pub fn intersect(&self, o: &PixelRect) -> PixelRect {
        let (x, y) = (self.x.max(o.x), self.y.max(o.y));
        let (r, b) = (self.right().min(o.right()), self.bottom().min(o.bottom()));
        if r > x && b > y {
            PixelRect::new(x, y, r.wrapping_sub(x), b.wrapping_sub(y))
        } else {
            PixelRect::default()
        }
    }

    pub fn area(&self) -> i64 {
        self.width as i64 * self.height as i64
    }
}

/// Height of the strip at the top of a note used to drag it.
pub const GRIP_HEIGHT: i32 = 24;

/// The usual `min_visible` of [`ensure_visible`].
pub const MIN_VISIBLE: i32 = 48;

/// Returns `note` unchanged when enough of its drag strip is on some monitor to grab it;
/// otherwise moves (and if needed shrinks) it onto the best monitor.
/// `top_inset`: transparent pixels above the visible note (its shadow margin); the strip starts below them.
pub fn ensure_visible(note: PixelRect, work_areas: &[PixelRect], min_visible: i32, top_inset: i32) -> PixelRect {
    if work_areas.is_empty() {
        return note;
    }
    let top_inset = top_inset.clamp(0, note.height.wrapping_sub(1).max(0));
    let grip = PixelRect::new(note.x, note.y.wrapping_add(top_inset), note.width, note.height.wrapping_sub(top_inset).min(GRIP_HEIGHT));
    for area in work_areas {
        let hit = grip.intersect(area);
        if hit.width >= min_visible.min(note.width) && hit.height >= (GRIP_HEIGHT / 2).min(grip.height) {
            return note;
        }
    }
    clamp_into(note, best_area(note, work_areas))
}

/// Moves the rectangle fully inside `area`, shrinking it if it is larger.
pub fn clamp_into(r: PixelRect, area: PixelRect) -> PixelRect {
    let (w, h) = (r.width.min(area.width), r.height.min(area.height));
    PixelRect::new(r.x.max(area.x).min(area.right().wrapping_sub(w)), r.y.max(area.y).min(area.bottom().wrapping_sub(h)), w, h)
}

/// The work area containing the point, else the nearest one. There must be at least one.
pub fn area_for(p: PixelPoint, work_areas: &[PixelRect]) -> PixelRect {
    *work_areas
        .iter()
        .find(|a| a.contains(p))
        .unwrap_or_else(|| work_areas.iter().min_by_key(|a| distance_squared(a, p)).expect("no work area"))
}

fn best_area(note: PixelRect, work_areas: &[PixelRect]) -> PixelRect {
    // The first of the largest, as MaxBy gives (max_by_key would give the last).
    let overlapping = work_areas.iter().rev().max_by_key(|a| note.intersect(a).area()).expect("no work area");
    if note.intersect(overlapping).area() > 0 {
        return *overlapping;
    }
    area_for(PixelPoint { x: note.x.wrapping_add(note.width / 2), y: note.y.wrapping_add(note.height / 2) }, work_areas)
}

fn distance_squared(a: &PixelRect, p: PixelPoint) -> i64 {
    let along = |v: i32, from: i32, to: i32| -> i64 {
        // Subtracted as 32-bit numbers, as in C#.
        if v < from {
            from.wrapping_sub(v) as i64
        } else if v >= to {
            v.wrapping_sub(to).wrapping_add(1) as i64
        } else {
            0
        }
    };
    let (dx, dy) = (along(p.x, a.x, a.right()), along(p.y, a.y, a.bottom()));
    dx.wrapping_mul(dx).wrapping_add(dy.wrapping_mul(dy))
}
