/// What Check with AI sends along with the text so the AI knows what the note is about: the
/// note's title and the last words written before the text. The AI only reads it for meaning;
/// it never corrects or translates it.
pub struct AiContext;

impl AiContext {
    pub const MAX_WORDS: usize = 30;

    /// "Title: …" and "Just before: …" (the last [`Self::MAX_WORDS`] words, list markers and
    /// pictures left out); empty when the note has neither.
    pub fn build(title: &str, before: &str) -> String {
        let words: Vec<&str> = before.split_whitespace().filter(|w| !matches!(*w, "☐" | "☑" | "•") && !w.contains('\u{FFFC}')).collect();
        let mut lines = vec![];
        if !title.trim().is_empty() {
            lines.push(format!("Title: {}", title.trim()));
        }
        if !words.is_empty() {
            let cut = words.len().saturating_sub(Self::MAX_WORDS);
            lines.push(format!("Just before: {}{}", if cut > 0 { "… " } else { "" }, words[cut..].join(" ")));
        }
        lines.join("\n")
    }
}
