use opennote_core::motion::*;

fn path(points: &[(f64, f64, i64)]) -> Vec<MotionSample> {
    points.iter().map(|&(x, y, ms)| MotionSample { x, y, ms }).collect()
}

fn near(expected: f64, value: f64) {
    assert!((expected - value).abs() < 0.05, "{expected} / {value}");
}

// ---------- Throw ----------

#[test]
fn release_velocity_is_the_speed_over_the_last_moments() {
    // 16 ms per step, 24 px per step = 1500 px/s to the right and 750 px/s down
    let samples = path(&[(0.0, 0.0, 0), (24.0, 12.0, 16), (48.0, 24.0, 32), (72.0, 36.0, 48), (96.0, 48.0, 64)]);
    let (vx, vy) = release_velocity(&samples, 70);
    near(1500.0, vx);
    near(750.0, vy);
}

#[test]
fn release_velocity_ignores_an_earlier_fast_part() {
    // fast at first, then slowed to a crawl right before letting go
    let samples =
        path(&[(0.0, 0.0, 0), (100.0, 0.0, 16), (200.0, 0.0, 32), (202.0, 0.0, 80), (203.0, 0.0, 100), (204.0, 0.0, 120)]);
    assert!(release_velocity(&samples, 125).0.abs() < 100.0);
}

#[test]
fn release_velocity_uses_the_last_two_updates_when_the_computer_was_busy_and_updates_are_sparse() {
    // only one update inside the last 90 ms: the one before it, 120 ms earlier, still tells the speed
    let samples = path(&[(0.0, 0.0, 0), (300.0, 0.0, 120), (420.0, 0.0, 240)]);
    near(1000.0, release_velocity(&samples, 250).0);
    // but an update that old says nothing about how it was let go
    assert_eq!(release_velocity(&path(&[(0.0, 0.0, 0), (300.0, 0.0, 400)]), 410), (0.0, 0.0));
}

#[test]
fn release_velocity_is_zero_when_the_note_was_held_still_before_letting_go() {
    let samples = path(&[(0.0, 0.0, 0), (200.0, 0.0, 16), (400.0, 0.0, 32)]);
    assert_eq!(release_velocity(&samples, 400), (0.0, 0.0));
    assert_eq!(release_velocity(&path(&[(0.0, 0.0, 0)]), 10), (0.0, 0.0));
}

// ---------- Shake ----------

/// Back-and-forth strokes of `width` px, one every `stroke_ms` ms; how many turns were counted.
fn shake(strokes: i32, width: f64, stroke_ms: i64) -> usize {
    let mut d = ShakeDetector::new(90.0);
    let mut ms = 0;
    for s in 0..strokes {
        for step in 1..=8 {
            ms += stroke_ms / 8;
            let x = if s % 2 == 0 { step } else { 8 - step } as f64 * width / 8.0;
            d.feed(x, 0.0, ms);
        }
    }
    d.reversals()
}

/// A detector and its clock.
fn along(d: &mut ShakeDetector, ms: &mut i64, xs: impl Iterator<Item = i32>, pace: i64) {
    for x in xs {
        *ms += pace;
        d.feed(x as f64, 0.0, *ms);
    }
}

#[test]
fn fast_long_strokes_are_a_shake() {
    assert!(shake(7, 140.0, 160) >= ShakeDetector::TRIGGER);
}

#[test]
fn slow_strokes_are_not_a_shake() {
    assert!(shake(10, 140.0, 900) < ShakeDetector::TRIGGER);
}

#[test]
fn short_wiggles_are_not_a_shake() {
    assert_eq!(shake(12, 40.0, 120), 0);
}

#[test]
fn one_long_move_plus_a_correction_is_not_a_shake() {
    let (mut d, mut ms) = (ShakeDetector::new(90.0), 0);
    along(&mut d, &mut ms, (0..=600).step_by(25), 16); // across the screen
    along(&mut d, &mut ms, (520..=600).rev().step_by(10), 16); // back a little
    along(&mut d, &mut ms, (520..=560).step_by(10), 16); // settle
    assert!(d.reversals() < ShakeDetector::TRIGGER);
}

#[test]
fn strokes_far_apart_in_time_do_not_add_up() {
    let (mut d, mut ms) = (ShakeDetector::new(90.0), 0);
    for _ in 0..6 {
        ms += 2000; // a pause longer than the shake window between each pair of strokes
        along(&mut d, &mut ms, (0..=140).step_by(20), 20);
        along(&mut d, &mut ms, (0..=140).rev().step_by(20), 20);
    }
    assert!(d.reversals() < ShakeDetector::TRIGGER);
}

#[test]
fn a_diagonal_turn_counts_once() {
    let mut d = ShakeDetector::new(90.0);
    // down-right, then back up-left
    for (n, i) in (0..=8).chain((0..=8).rev()).enumerate() {
        d.feed(i as f64 * 20.0, i as f64 * 20.0, (n as i64 + 1) * 20);
    }
    assert_eq!(d.reversals(), 1);
}

// ---------- Flight ----------

const FRAME: f64 = 1.0 / 60.0;

#[test]
fn a_thrown_note_slows_down_and_comes_to_rest() {
    let mut f = Flight::new(500.0, 300.0, 900.0, 0.0, 0.0, 0.0, 5000.0, 3000.0);
    let frames = (0..1000).take_while(|_| f.step(FRAME)).count();
    assert!(frames < 600, "should stop within a few seconds");
    assert!(f.x > 500.0 && f.x < 5000.0);
    assert_eq!(f.bounces, 0);
}

#[test]
fn a_note_thrown_hard_bounces_off_the_edges_and_stays_inside() {
    let mut f = Flight::new(400.0, 300.0, 3200.0, -2600.0, 0.0, 0.0, 900.0, 600.0);
    for _ in 0..600 {
        let moving = f.step(FRAME);
        assert!((0.0..=900.0).contains(&f.x) && (0.0..=600.0).contains(&f.y));
        if !moving {
            break;
        }
    }
    assert!(f.bounces >= 2);
}

#[test]
fn bouncing_turns_the_speed_around_and_loses_some() {
    let mut f = Flight::new(895.0, 300.0, 1200.0, 0.0, 0.0, 0.0, 900.0, 600.0); // 19 px in this frame: 14 px past the wall
    assert!(f.step(FRAME));
    assert_eq!(f.bounces, 1);
    assert!(f.vx < 0.0);
    assert!(f.vx.abs() < 1200.0 * Flight::BOUNCE);
    assert!((880.0..=900.0).contains(&f.x)); // reflected back inside, not left past the wall
}

#[test]
fn a_large_frame_gap_does_not_throw_the_note_through_a_wall() {
    let mut f = Flight::new(100.0, 100.0, 5000.0, 5000.0, 0.0, 0.0, 300.0, 300.0);
    f.step(0.05);
    assert!((0.0..=300.0).contains(&f.x) && (0.0..=300.0).contains(&f.y));
}

#[test]
fn a_box_smaller_than_the_note_just_pins_it_in_place() {
    let mut f = Flight::new(50.0, 50.0, 800.0, 800.0, 10.0, 10.0, 5.0, 5.0); // inverted: no room to travel
    f.step(FRAME);
    assert_eq!((f.x, f.y), (10.0, 10.0));
}
