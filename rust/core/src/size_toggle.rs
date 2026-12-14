//! Double-clicking a note's header toggles its size: a big note shrinks to the normal size (and
//! remembers how big it was); the next double-click brings back the size it had just before.

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct PixelSize {
    pub width: i32,
    pub height: i32,
}

/// How close to the normal size counts as normal.
pub const TOLERANCE: i32 = 4;

/// The size to apply and the size to remember (None = nothing to restore), from the note's size now,
/// the size to go back to if it was shrunk by a double-click, and the default note size.
pub fn next(current: PixelSize, restore: Option<PixelSize>, normal: PixelSize) -> (PixelSize, Option<PixelSize>) {
    let near = |a: i32, b: i32| a.abs_diff(b) <= TOLERANCE as u32;
    if let Some(back) = restore {
        (back, None) // second double-click: back to the last size
    } else if near(current.width, normal.width) && near(current.height, normal.height) {
        (current, None) // already normal: nothing to shrink or remember
    } else {
        (normal, Some(current)) // shrink to normal and remember the size it had
    }
}
