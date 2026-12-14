//! NoteWindow.Speech.cs: reading the text aloud.

use super::pictures::show_notice;
use crate::app::App;
use opennote_core::ui::{t, t_with};
use opennote_core::{language_hint, Guid};
use opennote_platform::speech::SpeechProblem;
use opennote_ui::editor::Pos;
use opennote_ui::{time, WinId};

const POLL: time::TimerKey = (WinId::NONE, "speech");

/// Reads the selected text aloud (or the current line if nothing is selected) with the offline
/// Windows voices; pressing it again while reading stops.
pub fn read_aloud(app: &mut App, id: Guid) {
    if app.speech.is_speaking() {
        return stop(app);
    }
    let Some(w) = app.notes.window(id) else { return };
    let sel = w.editor.selection();
    let doc = w.editor.document();
    let text = if sel.is_empty() {
        let line = sel.caret.line;
        doc.text_in(Pos::new(line, 0), Pos::new(line, doc.line(line).len()))
    } else {
        doc.text_in(sel.start(), sel.end())
    };
    let text = speakable(&text);
    if text.is_empty() {
        return;
    }
    let s = &app.notes.settings;
    let language = language_hint::guess(&text, s.native(), s.learning());
    match app.speech.speak(&text, language.voice_id as i32) {
        Ok(()) => poll(),
        Err(problem) => {
            let message = match problem {
                SpeechProblem::NoVoice => t_with(problem.key(), &[t(language.english_name)]),
                _ => t(problem.key()).into(),
            };
            show_notice(&mut app.notes, id, &message);
        }
    }
}

/// Looks every now and then whether all has been read, to let go of the speech engine.
fn poll() {
    time::timer(POLL, 250.0, |a: &mut App| if a.speech.poll() { poll() } else { a.trim_soon(3.0) });
}

pub fn stop(app: &mut App) {
    if app.speech.is_speaking() {
        app.speech.stop();
        time::cancel(POLL);
        app.trim_soon(3.0);
    }
}

/// The text without list markers and picture placeholders, so only words are read.
fn speakable(text: &str) -> String {
    let without_marker = |line: &str| line.trim_start().trim_start_matches('\u{FFFC}').trim_start_matches(['☐', '☑', '•']).to_string();
    let words: Vec<String> = text.lines().map(without_marker).collect();
    words.join(" ").replace('\u{FFFC}', "").split_whitespace().collect::<Vec<_>>().join(" ")
}

#[cfg(test)]
mod tests {
    #[test]
    fn only_words_are_read() {
        assert_eq!(super::speakable("☐ milk\r\n  ☑  bread • rye\r\n• eggs"), "milk bread • rye eggs");
        assert_eq!(super::speakable(" \r\n☐ "), "");
        assert_eq!(super::speakable("a\u{FFFC}b"), "ab");
    }
}
