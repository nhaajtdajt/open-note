//! The spell check part of NoteWindow.xaml.cs, with Windows' checker working on a thread of its own.

use super::NoteWindow;
use crate::app::App;
use crate::note_manager::NoteManager;
use opennote_core::{language_hint, AppSettings, Guid, Note};
use opennote_platform::spelling::Speller;
use opennote_platform::win32::Com;
use opennote_ui::{later, post};
use std::ops::Range;
use std::sync::mpsc::{channel, Receiver, RecvTimeoutError, Sender};
use std::time::Duration;

/// What a note's window knows about its spell check.
#[derive(Default)]
pub struct State {
    /// It starts the first time you work in a note, so notes you never touch cost nothing, and then stays on.
    started: bool,
    on: bool,
    queued: bool,
    /// Lines are with the checker.
    asked: bool,
    /// Words to leave alone in this note, in lower case.
    ignored: Vec<String>,
}

enum Ask {
    Lines { note: Guid, culture: &'static str, lines: Vec<String> },
    Suggestions { culture: &'static str, word: String, answer: Sender<Vec<String>> },
}

/// The thread that checks, started when it is first needed.
#[derive(Default)]
pub struct Spelling(Option<Sender<Ask>>);

impl Spelling {
    fn ask(&mut self, ask: Ask) {
        let to = self.0.get_or_insert_with(|| {
            let (to, asked) = channel();
            std::thread::spawn(move || work(asked));
            to
        });
        let _ = to.send(ask);
    }
}

fn work(asked: Receiver<Ask>) {
    let _com = Com::new();
    let mut current: Option<(&'static str, Option<Speller>)> = None;
    loop {
        let ask = match asked.recv_timeout(Duration::from_secs(30)) {
            Ok(ask) => ask,
            Err(RecvTimeoutError::Timeout) => {
                current = None; // the dictionary takes memory
                let Ok(ask) = asked.recv() else { return };
                ask
            }
            Err(RecvTimeoutError::Disconnected) => return,
        };
        let (Ask::Lines { culture, .. } | Ask::Suggestions { culture, .. }) = &ask;
        if current.as_ref().is_none_or(|(c, _)| c != culture) {
            current = Some((culture, Speller::new(culture)));
        }
        // Without that dictionary in Windows nothing is wrong.
        let speller = current.as_ref().and_then(|(_, s)| s.as_ref());
        match ask {
            Ask::Lines { note, culture, lines } => {
                let wrong: Vec<_> = lines.into_iter().map(|l| (speller.map_or(vec![], |s| s.check(&l)), l)).collect();
                post(move |a: &mut App| checked(&mut a.notes, note, culture, wrong));
            }
            Ask::Suggestions { word, answer, .. } => drop(answer.send(speller.map_or(vec![], |s| s.suggestions(&word, 5)))),
        }
    }
}

/// Automatic mode: on for notes in the language you're learning, off for notes in your own.
pub fn wanted(note: &Note, s: &AppSettings) -> bool {
    note.spell_check.unwrap_or_else(|| language_hint::guess(&format!("{}\n{}", note.heading, note.text), s.native(), s.learning()) == s.learning())
}

/// Turns the check on or off as it should be now (locked notes have none) and has new text checked,
/// once the current event is over.
pub fn update(m: &mut NoteManager, id: Guid) {
    let Some(w) = m.window(id) else { return };
    if std::mem::replace(&mut w.spelling.queued, true) {
        return;
    }
    later(move |a: &mut App| {
        let m = &mut a.notes;
        let Some(want) = m.note(id).map(|n| !n.is_locked && wanted(n, &m.settings)) else { return };
        let Some(w) = m.window(id) else { return };
        w.spelling.queued = false;
        w.spelling.started |= w.win.active();
        let on = w.spelling.started && want;
        if std::mem::replace(&mut w.spelling.on, on) != on {
            w.editor.show_spelling(on);
        }
        check(m, id);
    });
}

fn check(m: &mut NoteManager, id: Guid) {
    let culture = m.settings.learning().culture;
    let Some(w) = m.window(id).filter(|w| !w.spelling.asked) else { return };
    let lines = w.editor.spelling_wanted();
    if !lines.is_empty() {
        w.spelling.asked = true;
        m.spelling.ask(Ask::Lines { note: id, culture, lines });
    }
}

fn checked(m: &mut NoteManager, id: Guid, culture: &str, wrong: Vec<(Vec<Range<usize>>, String)>) {
    let same = culture == m.settings.learning().culture;
    let Some(w) = m.window(id) else { return };
    w.spelling.asked = false;
    for (ranges, text) in wrong.into_iter().filter(|_| same) {
        let units: Vec<u16> = text.encode_utf16().collect();
        let ranges: Vec<_> = ranges.into_iter().filter(|r| !w.spelling.ignored.contains(&lower(&units, r))).collect();
        w.editor.set_spelling(&text, &ranges);
    }
    check(m, id); // what was typed meanwhile
}

fn lower(units: &[u16], r: &Range<usize>) -> String {
    String::from_utf16_lossy(units.get(r.clone()).unwrap_or_default()).to_lowercase()
}

/// After your languages change: the other dictionary.
pub fn apply_languages(m: &mut NoteManager, id: Guid) {
    if let Some(w) = m.window(id) {
        w.editor.recheck_spelling();
        update(m, id);
    }
}

pub fn toggle(m: &mut NoteManager, id: Guid) {
    let Some(want) = m.note(id).map(|n| !wanted(n, &m.settings)) else { return };
    let Some((w, note)) = m.both(id) else { return };
    note.spell_check = Some(want);
    w.spelling.started = true;
    update(m, id);
    m.note_moved();
}

/// Up to five words to put in a wrong one's place. The menu waits for them, but never long.
pub fn suggestions(m: &mut NoteManager, word: &str) -> Vec<String> {
    let (answer, answered) = channel();
    m.spelling.ask(Ask::Suggestions { culture: m.settings.learning().culture, word: word.into(), answer });
    answered.recv_timeout(Duration::from_millis(1000)).unwrap_or_default()
}

/// Leaves a word alone in this note until it is closed.
pub fn ignore(w: &mut NoteWindow, word: &str) {
    w.spelling.ignored.push(word.to_lowercase());
    w.editor.recheck_spelling();
}
