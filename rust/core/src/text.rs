//! Text is `str` (UTF-8) everywhere in this crate. Offsets that C# counts in UTF-16 code units stay
//! UTF-16 offsets in every public function (Checklist, QuickInsert, `TextEdit`), because the editor
//! and the saved files' limits use them; these helpers convert. The one thing `str` can't hold is
//! half an emoji (a lone surrogate): no keyboard, clipboard or file gives one, and the JSON reader
//! refuses it exactly as the C# app does.

/// `text.Length` in C#.
pub fn len16(text: &str) -> usize {
    if text.is_ascii() {
        text.len()
    } else {
        text.chars().map(char::len_utf16).sum()
    }
}

/// The byte offset of a UTF-16 offset, clamped to the text; inside an emoji, the one before it.
pub fn byte_at(text: &str, offset: usize) -> usize {
    let mut left = offset;
    for (i, c) in text.char_indices() {
        if left < c.len_utf16() {
            return i;
        }
        left -= c.len_utf16();
    }
    text.len()
}

/// The text of a file (`File.ReadAllText`): UTF-8 unless it starts with another byte order mark.
pub(crate) fn decode(bytes: &[u8]) -> String {
    let units16 = |read: fn([u8; 2]) -> u16| -> String {
        let units: Vec<u16> = bytes[2..].chunks(2).map(|b| b.try_into().map_or(0xFFFD, read)).collect();
        String::from_utf16_lossy(&units)
    };
    let units32 = |read: fn([u8; 4]) -> u32| -> String {
        bytes[4..].chunks(4).map(|b| b.try_into().ok().and_then(|b| char::from_u32(read(b))).unwrap_or('\u{FFFD}')).collect()
    };
    match bytes {
        [0xEF, 0xBB, 0xBF, rest @ ..] => String::from_utf8_lossy(rest).into_owned(),
        [0xFF, 0xFE, 0, 0, ..] => units32(u32::from_le_bytes),
        [0, 0, 0xFE, 0xFF, ..] => units32(u32::from_be_bytes),
        [0xFF, 0xFE, ..] => units16(u16::from_le_bytes),
        [0xFE, 0xFF, ..] => units16(u16::from_be_bytes),
        _ => String::from_utf8_lossy(bytes).into_owned(),
    }
}
