//! The app's words in the display language (picked at the first start, changed on the
//! Ctrl+Alt+/ card). The English text is the key: `ui::t("New note")`. A phrase missing
//! from a language stays in English rather than disappearing.

use crate::language::Language;
use crate::translations;
use std::sync::atomic::{AtomicUsize, Ordering};

static CURRENT: AtomicUsize = AtomicUsize::new(0);

pub fn current() -> &'static Language {
    &Language::all()[CURRENT.load(Ordering::Relaxed)]
}

pub fn use_language(language: &Language) {
    CURRENT.store(Language::all().iter().position(|l| l == language).unwrap_or(0), Ordering::Relaxed);
}

pub fn t(english: &str) -> &str {
    translations::find(english, CURRENT.load(Ordering::Relaxed)).unwrap_or(english)
}

/// A phrase with {0}-style blanks, filled after translating.
pub fn t_with(english: &str, args: &[&str]) -> String {
    let mut out = String::new();
    let mut rest = t(english);
    while let Some(at) = rest.find('{') {
        let (before, blank) = rest.split_at(at);
        out += before;
        let filled = blank.find('}').and_then(|end| Some((args.get(blank[1..end].parse::<usize>().ok()?)?, end)));
        let Some((arg, end)) = filled else {
            rest = blank;
            break;
        };
        out += arg;
        rest = &blank[end + 1..];
    }
    out + rest
}
