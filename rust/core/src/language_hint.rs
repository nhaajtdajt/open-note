use crate::language::Language;

const SHARED_ACCENTS: &str = "àáâãèéêìíòóôõùúýÀÁÂÃÈÉÊÌÍÒÓÔÕÙÚÝ";

/// True when the text is written in Vietnamese. Windows' spell checker only knows English
/// here, so on Vietnamese text it would underline nearly every word.
/// One letter only Vietnamese uses (ạ, ế, đ, ơ, ư, ă, ...) is enough; accents Vietnamese
/// shares with French or Spanish (à, é, ô, ...) need two, so "café" alone doesn't count.
pub fn looks_vietnamese(text: &str) -> bool {
    text.chars().any(is_vietnamese_only) || text.chars().filter(|&c| SHARED_ACCENTS.contains(c)).nth(1).is_some()
}

/// Which of your two languages a piece of text is in, for read aloud and spell check.
/// Vietnamese, Chinese, Japanese and Korean are recognised from their letters; English,
/// Spanish and French can't be told apart that way, so such text counts as the language
/// you're learning.
pub fn guess(text: &str, native: &'static Language, learning: &'static Language) -> &'static Language {
    if native == learning || recognised(learning, text) {
        return learning;
    }
    // Known not to be a recognisable language you're learning: then it's yours.
    if recognised(native, text) || (can_recognise(learning) && !can_recognise(native)) {
        native
    } else {
        learning
    }
}

fn can_recognise(l: &Language) -> bool {
    matches!(l.code, "vi" | "zh" | "ja" | "ko")
}

fn recognised(l: &Language, text: &str) -> bool {
    match l.code {
        "vi" => looks_vietnamese(text),
        "ja" => text.contains(is_kana),
        "zh" => text.contains(is_han) && !text.contains(is_kana),
        "ko" => text.contains(is_hangul),
        _ => false,
    }
}

fn is_kana(c: char) -> bool {
    matches!(c, '\u{3040}'..='\u{30FF}')
}

fn is_han(c: char) -> bool {
    matches!(c, '\u{4E00}'..='\u{9FFF}' | '\u{3400}'..='\u{4DBF}')
}

fn is_hangul(c: char) -> bool {
    matches!(c, '\u{AC00}'..='\u{D7A3}' | '\u{1100}'..='\u{11FF}' | '\u{3130}'..='\u{318F}')
}

/// Latin Extended Additional (ạ ả ấ ầ ... ỹ) and the few letters outside it.
fn is_vietnamese_only(c: char) -> bool {
    matches!(c, 'Ạ'..='ỹ' | 'đ' | 'Đ' | 'ơ' | 'Ơ' | 'ư' | 'Ư' | 'ă' | 'Ă' | 'ĩ' | 'Ĩ' | 'ũ' | 'Ũ')
}
