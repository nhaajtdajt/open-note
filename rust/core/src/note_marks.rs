//! What an important note wears in its top-left corner: the star, or one of the flowers picked
//! from the star's menu. Stored in `Note::mark` by id; anything else is the star.

/// The navy star (and what notes marked before the flowers existed keep).
pub const STAR: &str = "";

/// The flowers (id, name), in the order the picker shows them; each has a picture in Assets/marks/{id}.png.
pub const FLOWERS: [(&str, &str); 6] = [
    ("pink", "Pink flower"),
    ("yellow", "Yellow flower"),
    ("blue", "Blue flower"),
    ("red", "Red flower"),
    ("daisy", "Daisy"),
    ("clover", "Four-leaf clover"),
];

pub fn is_flower(mark: &str) -> bool {
    FLOWERS.iter().any(|f| f.0 == mark)
}
