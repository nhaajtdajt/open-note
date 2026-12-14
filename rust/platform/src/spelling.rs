//! Spell checking with Windows' own checker (the one WPF's SpellCheck and Notepad use).

use std::ops::Range;

use windows::core::{Result, HSTRING, PWSTR};
use windows::Win32::Globalization::*;
use windows::Win32::System::Com::{CoCreateInstance, CLSCTX_INPROC_SERVER};

use crate::win32::take_string;

/// A checker for one language. Stays on the thread that made it, which needs COM (`win32::Com`).
pub struct Speller {
    checker: ISpellChecker,
}

impl Speller {
    /// `culture` is Language.Culture ("en-US"). None when Windows has no dictionary for it.
    pub fn new(culture: &str) -> Option<Speller> {
        let culture = HSTRING::from(culture);
        unsafe {
            let factory: ISpellCheckerFactory = CoCreateInstance(&SpellCheckerFactory, None, CLSCTX_INPROC_SERVER).ok()?;
            if !factory.IsSupported(&culture).ok()?.as_bool() {
                return None;
            }
            Some(Speller { checker: factory.CreateSpellChecker(&culture).ok()? })
        }
    }

    /// The misspelled words of `text`, as ranges of UTF-16 units.
    pub fn check(&self, text: &str) -> Vec<Range<usize>> {
        self.errors(text).unwrap_or_default().into_iter().map(|(range, _)| range).collect()
    }

    /// Up to `max` words to put in its place, the best first.
    pub fn suggestions(&self, word: &str, max: usize) -> Vec<String> {
        self.suggest(word, max).unwrap_or_default()
    }

    /// Accepts a word everywhere until the app quits (nothing is saved).
    pub fn ignore(&self, word: &str) {
        unsafe {
            let _ = self.checker.Ignore(&HSTRING::from(word));
        }
    }

    fn errors(&self, text: &str) -> Result<Vec<(Range<usize>, Option<String>)>> {
        let mut found = Vec::new();
        unsafe {
            let errors = self.checker.Check(&HSTRING::from(text))?;
            let mut next = None;
            while errors.Next(&mut next).is_ok() {
                let Some(error) = next.take() else { break };
                let start = error.StartIndex()? as usize;
                let range = start..start + error.Length()? as usize;
                match error.CorrectiveAction()? {
                    CORRECTIVE_ACTION_GET_SUGGESTIONS => found.push((range, None)),
                    CORRECTIVE_ACTION_REPLACE => found.push((range, Some(take_string(error.Replacement()?)))),
                    _ => {} // a doubled word ("the the"): WPF checks word by word and never sees those
                }
            }
        }
        Ok(found)
    }

    fn suggest(&self, word: &str, max: usize) -> Result<Vec<String>> {
        let mut words: Vec<String> = self.errors(word)?.into_iter().filter_map(|(_, replacement)| replacement).collect();
        if words.is_empty() {
            unsafe {
                let list = self.checker.Suggest(&HSTRING::from(word))?;
                let mut next = [PWSTR::null()];
                while words.len() < max && list.Next(&mut next, None).is_ok() && !next[0].is_null() {
                    words.push(take_string(std::mem::replace(&mut next[0], PWSTR::null())));
                }
            }
        }
        words.truncate(max);
        Ok(words)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::win32::Com;

    /// The answers WPF's TextBox with SpellCheck gave for the same text on Windows 11.
    #[test]
    fn the_same_words_and_suggestions_as_wpf() {
        let _com = Com::new();
        let Some(speller) = Speller::new("en-US") else { return };
        let text = "😀 Teh cat recieve the the mail, I has wrok. don't cant naïve café abc123x XKCDQ iphone helloworld";
        let units: Vec<u16> = text.encode_utf16().collect();
        let found: Vec<(usize, String)> = speller.check(text).into_iter().map(|r| (r.start, String::from_utf16_lossy(&units[r]))).collect();
        let words = [(3, "Teh"), (11, "recieve"), (39, "wrok"), (81, "iphone"), (88, "helloworld")];
        assert_eq!(found, words.map(|(at, w)| (at, w.to_string())));
        assert_eq!(speller.suggestions("Teh", 5), ["The", "Ten", "Teoh", "Tea", "Tee"]);
        assert_eq!(speller.suggestions("Teh", 2), ["The", "Ten"]);
        assert_eq!(speller.suggestions("recieve", 5), ["receive"]);
        assert_eq!(speller.suggestions("wrok", 5), ["work", "wok"]);
    }

    #[test]
    fn ignored_words_and_missing_languages() {
        let _com = Com::new();
        assert!(Speller::new("xx-XX").is_none());
        let Some(speller) = Speller::new("en-US") else { return };
        assert_eq!(speller.check("a zzgrok b zzgrok"), [2..8, 11..17]);
        speller.ignore("zzgrok");
        assert!(speller.check("a zzgrok b zzgrok").is_empty());
        assert!(speller.check("").is_empty());
    }
}
