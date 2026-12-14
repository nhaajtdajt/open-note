use opennote_core::screen_math::*;

const PRIMARY: PixelRect = PixelRect::new(0, 0, 1920, 1040);
const LEFT_MONITOR: PixelRect = PixelRect::new(-2560, -200, 2560, 1400);

fn on(note: PixelRect, areas: &[PixelRect]) -> PixelRect {
    ensure_visible(note, areas, MIN_VISIBLE, 0)
}

#[test]
fn note_on_screen_is_unchanged() {
    let note = PixelRect::new(100, 100, 260, 240);
    assert_eq!(on(note, &[PRIMARY]), note);
}

#[test]
fn only_the_shadow_margin_on_screen_is_brought_back() {
    // The window's top 12 px are its transparent shadow margin; those alone don't make the header reachable.
    let note = PixelRect::new(100, PRIMARY.bottom() - 12, 260, 240);
    assert_eq!(on(note, &[PRIMARY]), note);
    assert_eq!(ensure_visible(note, &[PRIMARY], MIN_VISIBLE, 12), PixelRect::new(100, PRIMARY.bottom() - 240, 260, 240));
}

#[test]
fn note_on_second_monitor_is_unchanged_while_that_monitor_exists() {
    let note = PixelRect::new(-1200, 300, 260, 240);
    assert_eq!(on(note, &[PRIMARY, LEFT_MONITOR]), note);
}

#[test]
fn note_on_unplugged_monitor_moves_onto_remaining_monitor() {
    assert_eq!(on(PixelRect::new(-1200, 300, 260, 240), &[PRIMARY]), PixelRect::new(0, 300, 260, 240));
}

#[test]
fn note_with_drag_strip_above_screen_is_pulled_down() {
    // body visible, strip not grabbable
    assert_eq!(on(PixelRect::new(400, -150, 260, 240), &[PRIMARY]), PixelRect::new(400, 0, 260, 240));
}

#[test]
fn mostly_off_right_edge_but_strip_grabbable_is_left_alone() {
    let note = PixelRect::new(1850, 500, 260, 240); // 70px of the strip still visible
    assert_eq!(on(note, &[PRIMARY]), note);
}

#[test]
fn note_larger_than_screen_is_shrunk_to_fit() {
    assert_eq!(on(PixelRect::new(5000, 5000, 4000, 3000), &[PRIMARY]), PRIMARY);
}

#[test]
fn resolution_drop_pulls_note_back_inside() {
    let smaller = PixelRect::new(0, 0, 1280, 680);
    assert_eq!(on(PixelRect::new(1700, 900, 260, 240), &[smaller]), PixelRect::new(1020, 440, 260, 240));
}

#[test]
fn area_for_picks_containing_monitor_else_nearest() {
    assert_eq!(area_for(PixelPoint { x: -10, y: 10 }, &[PRIMARY, LEFT_MONITOR]), LEFT_MONITOR);
    assert_eq!(area_for(PixelPoint { x: 3000, y: 500 }, &[PRIMARY, LEFT_MONITOR]), PRIMARY);
}
