//! NoteWindow.Ai.cs: "Check with AI" on the selected text.

use super::{edit, NoteWindow};
use crate::ai_client::AiClient;
use crate::app::App;
use crate::views::ai_panel;
use opennote_core::ui::t;
use opennote_core::{AiContext, AiError, Correction, Guid};
use opennote_platform::ai_http::CancelToken;
use opennote_ui::data::DataOut;
use opennote_ui::editor::Pos;
use opennote_ui::gfx::Point;
use opennote_ui::{post, PixelRect, WinId};

/// The check whose popup is open.
pub struct Check {
    panel: WinId,
    cancel: CancelToken,
    /// Keeps marking the text even if what is around it changes meanwhile.
    mark: u32,
    original: String,
    context: String,
}

const ENDS: [char; 2] = ['\r', '\n'];

/// Sends the selected text (or the current paragraph), with the note's title and the words
/// before it as context, to the AI and offers two versions:
/// one as close as possible to your wording, and one that reads more naturally.
pub fn start(app: &mut App, id: Guid) {
    if !app.ai.is_configured() {
        return app.show_api_keys(); // first use: show how to add a free key
    }
    let Some((w, note)) = app.notes.both(id) else { return };
    if w.editor.selection().is_empty() {
        w.editor.select_line();
    }
    let original = w.editor.selected_text().trim_end_matches(ENDS).to_string();
    if original.trim().is_empty() {
        return;
    }
    let sel = w.editor.selection();
    let mark = w.editor.add_mark(sel.start(), sel.end());
    // So the AI knows what the note is about: its title and the words just before.
    let context = AiContext::build(&note.heading, &w.editor.document().text_in(Pos::default(), sel.start()));
    close(w);
    let end = w.editor.rect_of(sel.end());
    let (win, a, b) = (w.win, w.win.to_screen(end.origin()), w.win.to_screen(Point::new(end.right(), end.bottom())));
    let actions = ai_panel::Actions {
        chosen: Box::new(move |app, suggestion| chosen(app, id, suggestion)),
        retry: Box::new(move |app| ask(app, id)),
        closed: Box::new(move |app| {
            // Not when another check has taken its place.
            if let Some(w) = app.notes.window(id).filter(|w| w.ai.as_ref().is_some_and(|c| !c.panel.exists())) {
                close(w);
            }
        }),
    };
    let panel = ai_panel::open(app, win, PixelRect::new(a.x, a.y, b.x - a.x, b.y - a.y), actions);
    let Some(w) = app.notes.window(id) else { return };
    w.ai = Some(Check { panel, cancel: CancelToken::default(), mark, original, context });
    ask(app, id);
}

fn ask(app: &mut App, id: Guid) {
    let ai = app.ai.clone();
    let Some(check) = app.notes.window(id).and_then(|w| w.ai.as_mut()) else { return };
    check.cancel.cancel();
    check.cancel = CancelToken::default();
    let (panel, cancel) = (check.panel, check.cancel.clone());
    let (original, context) = (check.original.clone(), check.context.clone());
    ai_panel::show_loading(app, panel);
    std::thread::spawn(move || {
        let answer = ai.correct(&AiClient(cancel.clone()), &original, &context);
        post(move |app: &mut App| {
            if !cancel.is_cancelled() {
                answered(app, id, panel, answer);
            }
        });
    });
}

fn answered(app: &mut App, id: Guid, panel: WinId, answer: Result<Correction, AiError>) {
    let Some(locked) = app.notes.note(id).map(|n| n.is_locked) else { return };
    match answer {
        Ok(correction) => ai_panel::show_result(app, panel, &correction, !locked),
        Err(AiError::Failed(message)) => ai_panel::show_error(app, panel, &message),
        Err(AiError::Cancelled) => {}
    }
}

/// One of the two versions was picked.
fn chosen(app: &mut App, id: Guid, suggestion: &str) {
    let Some((w, note)) = app.notes.both(id) else { return };
    let Some(check) = &w.ai else { return };
    let panel = check.panel;
    let place = w.editor.mark(check.mark).filter(|(a, b)| w.editor.document().text_in(*a, *b).trim_end_matches(ENDS) == check.original);
    match place {
        Some((start, end)) if !note.is_locked => {
            let text = suggestion.replace("\r\n", "\n").replace('\n', "\r\n");
            edit(&mut app.notes, id, |w| w.editor.replace(start, end, &text));
        }
        // Locked, or the text was edited while waiting: don't overwrite, copy instead.
        _ => {
            DataOut::text(suggestion).copy();
            if !note.is_locked {
                let sorry = "The text changed while the AI was answering, so the suggestion was copied to the clipboard instead.";
                return ai_panel::show_error(app, panel, t(sorry));
            }
        }
    }
    if let Some(w) = app.notes.window(id) {
        close(w);
        w.editor.set_focus(true);
    }
}

/// Closes the popup, if it is open, and stops asking.
pub fn close(w: &mut NoteWindow) {
    if let Some(check) = w.ai.take() {
        check.cancel.cancel();
        w.editor.drop_mark(check.mark);
        if check.panel != WinId::NONE {
            check.panel.destroy();
        }
    }
}
