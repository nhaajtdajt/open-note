use opennote_core::size_toggle::*;

const NORMAL: PixelSize = PixelSize { width: 355, height: 330 };
const BIG: PixelSize = PixelSize { width: 900, height: 700 };

#[test]
fn big_note_shrinks_to_normal_and_remembers_its_size() {
    assert_eq!(next(BIG, None, NORMAL), (NORMAL, Some(BIG)));
}

#[test]
fn second_double_click_restores_the_last_size_and_forgets_it() {
    assert_eq!(next(NORMAL, Some(BIG), NORMAL), (BIG, None));
}

#[test]
fn then_another_drag_and_double_click_remembers_the_newest_size() {
    let newer = PixelSize { width: 600, height: 500 };
    let (shrunk, remembered) = next(newer, None, NORMAL);
    assert_eq!((shrunk, remembered), (NORMAL, Some(newer)));
    assert_eq!(next(shrunk, remembered, NORMAL).0, newer);
}

#[test]
fn note_already_normal_changes_nothing() {
    // within a few pixels of normal counts as normal
    for current in [NORMAL, PixelSize { width: 357, height: 328 }] {
        assert_eq!(next(current, None, NORMAL), (current, None));
    }
}

#[test]
fn smaller_than_normal_also_goes_to_normal() {
    let small = PixelSize { width: 200, height: 150 };
    assert_eq!(next(small, None, NORMAL), (NORMAL, Some(small)));
}
