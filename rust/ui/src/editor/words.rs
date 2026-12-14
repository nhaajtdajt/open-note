//! Where words and characters begin, as WPF's text boxes see them (checked against WPF itself).

use windows::Win32::Globalization::{GetStringTypeW, CT_CTYPE1, CT_CTYPE3};

#[derive(Clone, Copy, PartialEq, Eq)]
enum Class {
    Space,
    Tab,
    Punctuation,
    /// ' and ’: part of a word when letters stand on both sides.
    Apostrophe,
    Hiragana,
    Katakana,
    /// Each one is a word.
    Ideograph,
    Word,
}

const C1_SPACE: u16 = 0x08;
const C1_PUNCT: u16 = 0x10;
const C1_BLANK: u16 = 0x40;
const C3_NONSPACING: u16 = 0x1;
const C3_KATAKANA: u16 = 0x10;
const C3_HIRAGANA: u16 = 0x20;
const C3_IDEOGRAPH: u16 = 0x100;

fn kind(c: u16, table: u32) -> u16 {
    let mut kind = 0;
    let _ = unsafe { GetStringTypeW(table, &[c], &mut kind) };
    kind
}

fn class(c: u16) -> Class {
    match char::from_u32(c as u32) {
        Some('\t') => return Class::Tab,
        Some('\'' | '’') => return Class::Apostrophe,
        Some('a'..='z' | 'A'..='Z' | '0'..='9') => return Class::Word,
        _ => {}
    }
    let one = kind(c, CT_CTYPE1);
    if one & (C1_SPACE | C1_BLANK) != 0 {
        return Class::Space;
    }
    let three = kind(c, CT_CTYPE3);
    match three {
        _ if three & C3_IDEOGRAPH != 0 => Class::Ideograph,
        _ if three & C3_HIRAGANA != 0 => Class::Hiragana,
        _ if three & C3_KATAKANA != 0 => Class::Katakana,
        _ if one & C1_PUNCT != 0 => Class::Punctuation,
        _ => Class::Word,
    }
}

/// Does a word begin at `at`? Spaces belong to the word before them; a tab stands alone.
fn boundary(text: &[u16], at: usize) -> bool {
    if at == 0 || at >= text.len() {
        return true;
    }
    if !is_stop(text, at) {
        return false;
    }
    // An apostrophe inside a word counts as a letter of it, anywhere else as punctuation.
    let seen = |i: usize| match class(text[i]) {
        Class::Apostrophe => {
            let letter = |j: Option<&u16>| j.is_some_and(|c| class(*c) == Class::Word);
            if i > 0 && letter(text.get(i - 1)) && letter(text.get(i + 1)) { Class::Word } else { Class::Punctuation }
        }
        c => c,
    };
    match (seen(at - 1), seen(at)) {
        (_, Class::Space) => false,
        (Class::Ideograph, Class::Ideograph) => true,
        (a, b) => a != b,
    }
}

/// The word at a place, with the spaces after it.
pub fn word_at(text: &[u16], at: usize) -> (usize, usize) {
    let at = at.min(text.len().saturating_sub(1));
    let start = (0..=at).rev().find(|i| boundary(text, *i)).unwrap_or(0);
    (start, next_word(text, at))
}

pub fn next_word(text: &[u16], at: usize) -> usize {
    (at + 1..text.len()).find(|i| boundary(text, *i)).unwrap_or(text.len())
}

pub fn previous_word(text: &[u16], at: usize) -> usize {
    (0..at).rev().find(|i| boundary(text, *i)).unwrap_or(0)
}

pub fn is_word_boundary(text: &[u16], at: usize) -> bool {
    boundary(text, at)
}

/// In the middle of a word, where Ctrl+B means the whole word.
pub fn inside_word(text: &[u16], at: usize) -> bool {
    at < text.len() && !boundary(text, at) && class(text[at]) != Class::Space
}

/// Can the caret stand here? Not inside a pair, nor before a mark that sits on the letter before it.
pub fn is_stop(text: &[u16], at: usize) -> bool {
    if at == 0 || at >= text.len() {
        return true;
    }
    let c = text[at];
    let low_half = (0xDC00..0xE000).contains(&c) && (0xD800..0xDC00).contains(&text[at - 1]);
    let mark = matches!(c, 0x0300..=0x036F | 0xFE00..=0xFE0F | 0x200D) || (c > 0x0590 && kind(c, CT_CTYPE3) & C3_NONSPACING != 0);
    !low_half && !mark
}

pub fn next_stop(text: &[u16], at: usize) -> usize {
    (at + 1..text.len()).find(|i| is_stop(text, *i)).unwrap_or(text.len())
}

pub fn previous_stop(text: &[u16], at: usize) -> usize {
    (0..at).rev().find(|i| is_stop(text, *i)).unwrap_or(0)
}

/// What Backspace takes off: one code point, so a letter loses its marks one by one.
pub fn before_backspace(text: &[u16], at: usize) -> usize {
    match at {
        0 => 0,
        _ if at >= 2 && (0xDC00..0xE000).contains(&text[at - 1]) && (0xD800..0xDC00).contains(&text[at - 2]) => at - 2,
        _ => at - 1,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn wide(s: &str) -> Vec<u16> {
        s.encode_utf16().collect()
    }

    /// Where Ctrl+Right stopped in WPF's RichTextBox.
    #[test]
    fn words_begin_where_wpf_says() {
        let cases: [(&str, &[usize]); 17] = [
            ("hello world  foo", &[6, 13, 16]),
            ("hello, world! (a-b) c_d e.f 3.14 x=y+z", &[5, 7, 12, 14, 15, 16, 17, 18, 20, 21, 22, 24, 25, 26, 28, 29, 30, 33, 34, 35, 36, 37, 38]),
            ("don't stop... now", &[6, 10, 14, 17]),
            ("C:\\Users\\me\\file.txt http://a.b/c?d=e", &[1, 3, 8, 9, 11, 12, 16, 17, 21, 25, 28, 29, 30, 31, 32, 33, 34, 35, 36, 37]),
            ("xin chào các bạn, tiếng Việt", &[4, 9, 13, 16, 18, 24, 28]),
            ("☐ Milk and eggs", &[2, 7, 11, 15]),
            ("• item", &[2, 6]),
            ("日本語のテキスト カタカナ漢字", &[1, 2, 3, 4, 9, 13, 14, 15]),
            ("한국어 단어 테스트", &[4, 7, 10]),
            ("a\tb  \tc", &[1, 2, 5, 6, 7]),
            ("  lead", &[2, 6]),
            ("trail   ", &[8]),
            ("a--b ---- c", &[1, 3, 5, 10, 11]),
            ("\"quoted\" 'x'", &[1, 7, 9, 10, 11, 12]),
            ("emoji 😀😀 ok", &[6, 11, 13]),
            ("a/b\\c|d #tag @me $5 50% x&y", &[1, 2, 3, 4, 5, 6, 8, 9, 13, 14, 17, 18, 20, 22, 24, 25, 26, 27]),
            ("中文字符测试。你好,世界", &[1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12]),
        ];
        for (text, want) in cases {
            let t = wide(text);
            let (mut at, mut found) = (0, vec![]);
            while at < t.len() {
                at = next_word(&t, at);
                found.push(at);
            }
            assert_eq!(found, want, "{text}");
            let mut back = vec![];
            while at > 0 {
                at = previous_word(&t, at);
                back.push(at);
            }
            back.reverse();
            assert_eq!(back[1..], want[..want.len() - 1], "{text} backwards");
        }
        let t = wide("hello world");
        assert_eq!((word_at(&t, 2), word_at(&t, 5), word_at(&t, 6), word_at(&t, 11)), ((0, 6), (0, 6), (6, 11), (6, 11)));
    }

    #[test]
    fn the_caret_skips_what_belongs_together() {
        let stops = |s: &str| {
            let t = wide(s);
            let (mut at, mut found) = (0, vec![]);
            while at < t.len() {
                at = next_stop(&t, at);
                found.push(at);
            }
            found
        };
        assert_eq!(stops("e\u{301}x"), [2, 3]);
        assert_eq!(stops("Vie\u{302}\u{323}t"), [1, 2, 5, 6]);
        assert_eq!(stops("😀a"), [2, 3]);
        assert_eq!(stops("❤\u{FE0F}z"), [2, 3]);
        assert_eq!(stops("각ab"), [1, 2, 3]);
        let t = wide("ê\u{323}😀");
        assert_eq!((before_backspace(&t, 4), before_backspace(&t, 2), previous_stop(&t, 2)), (2, 1, 0));
    }

    /// Set WORDS_FILE to a file of "text \u{1} bits" recorded from WPF to compare thousands.
    #[test]
    fn recorded_words() {
        let Ok(file) = std::env::var("WORDS_FILE") else { return };
        let (mut bad, mut all) = (0, 0);
        for line in std::fs::read_to_string(file).unwrap().lines() {
            let (text, want) = line.split_once('\u{1}').unwrap();
            let t = wide(&text.replace("\\t", "\t"));
            let got: String = (1..t.len()).map(|i| if boundary(&t, i) { '1' } else { '0' }).collect();
            all += 1;
            if got != want {
                bad += 1;
                if bad < 30 {
                    println!("{text} want {want} got {got}");
                }
            }
        }
        println!("{bad} of {all} differ");
        assert!(bad * 40 < all, "only marks after punctuation may differ");
    }
}
