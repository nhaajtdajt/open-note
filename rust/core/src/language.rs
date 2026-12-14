use std::fmt;

/// A language for Check with AI, spell check and read aloud: your own language, or the one
/// you're learning (both chosen in the keys window, Ctrl+Alt+K).
#[derive(Debug, PartialEq, Eq)]
pub struct Language {
    pub code: &'static str,
    /// How the AI is told about it.
    pub english_name: &'static str,
    /// How it is shown in the language pickers.
    pub native_name: &'static str,
    /// Spell-check language (the Windows dictionary used, if installed).
    pub culture: &'static str,
    /// Primary language id of the Windows voices that read it aloud.
    pub voice_id: u16,
}

const fn language(code: &'static str, english_name: &'static str, native_name: &'static str, culture: &'static str, voice_id: u16) -> Language {
    Language { code, english_name, native_name, culture, voice_id }
}

static ALL: [Language; 7] = [
    language("en", "English", "English", "en-US", 0x09),
    language("vi", "Vietnamese", "Tiếng Việt", "vi-VN", 0x2A),
    language("zh", "Simplified Chinese", "中文（简体）", "zh-CN", 0x04),
    language("es", "Spanish", "Español", "es-ES", 0x0A),
    language("ja", "Japanese", "日本語", "ja-JP", 0x11),
    language("ko", "Korean", "한국어", "ko-KR", 0x12),
    language("fr", "French", "Français", "fr-FR", 0x0C),
];

impl Language {
    pub fn all() -> &'static [Language] {
        &ALL
    }

    pub fn english() -> &'static Language {
        &ALL[0]
    }

    /// The language with this code, or None.
    pub fn find(code: &str) -> Option<&'static Language> {
        ALL.iter().find(|l| l.code == code)
    }

    /// Your language when you haven't picked one: Windows' display language if it is one of
    /// these and not English; otherwise the region's format language (many people run Windows in
    /// English with their own region); otherwise English.
    pub fn guess(display_language: &str, format_language: &str) -> &'static Language {
        Self::find(display_language)
            .filter(|l| *l != Self::english())
            .or_else(|| Self::find(format_language))
            .unwrap_or(Self::english())
    }

    pub(crate) fn guess_from_windows() -> &'static Language {
        Self::guess(&crate::sys::display_language(), &crate::sys::format_language())
    }
}

/// What the pickers show.
impl fmt::Display for Language {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.native_name)
    }
}
