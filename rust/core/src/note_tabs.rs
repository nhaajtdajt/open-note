//! Notes put together as tabs. A group only lists note ids, so grouping, ungrouping or losing the
//! list never changes a note. A closed or archived note keeps its place and comes back as a tab.
//! C# passes the notes themselves; here they are passed as their ids.

use crate::guid::Guid;
use crate::json::json_object;
use crate::note::{NoteState, StoreData};
use std::collections::HashSet;

/// One window's tabs, in order. Every tab is still a whole note of its own: its title, mark, color and text.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct NoteGroup {
    pub notes: Vec<Guid>,

    /// The tab in front.
    pub active: Guid,
}

json_object!(NoteGroup, "OpenNote.Core.NoteGroup", _, { "notes" => notes, "active" => active });

fn group_index(data: &StoreData, note: Guid) -> Option<usize> {
    data.groups.iter().position(|g| g.notes.contains(&note))
}

pub fn group_of(data: &StoreData, note: Guid) -> Option<&NoteGroup> {
    group_index(data, note).map(|i| &data.groups[i])
}

/// The tabs of the note's window: the notes of its group that are on the desktop, in order. A note on its own gives just itself.
pub fn tabs(data: &StoreData, note: Guid) -> Vec<Guid> {
    let ids = group_of(data, note).map_or(&[][..], |g| &g.notes);
    let showing: Vec<Guid> = ids.iter().copied().filter(|&id| data.note(id).is_some_and(|n| n.state == NoteState::Visible)).collect();
    if showing.is_empty() {
        vec![note]
    } else {
        showing
    }
}

/// The note whose window shows: the active tab, or the first one when that was closed.
pub fn front(data: &StoreData, note: Guid) -> Guid {
    let tabs = tabs(data, note);
    group_of(data, note).map(|g| g.active).filter(|active| tabs.contains(active)).unwrap_or(tabs[0])
}

pub fn activate(data: &mut StoreData, note: Guid) {
    if let Some(i) = group_index(data, note) {
        data.groups[i].active = note;
    }
}

/// Puts a note (with all its tabs) into another note's window, right after that window's active tab, and in front.
pub fn merge(data: &mut StoreData, moved: Guid, target: Guid) {
    let from = group_index(data, moved);
    if moved == target || (from.is_some() && from == group_index(data, target)) {
        return;
    }
    let active = front(data, moved);
    let ids = from.map_or(vec![moved], |i| data.groups.remove(i).notes);
    let into = group_index(data, target).unwrap_or_else(|| {
        data.groups.push(NoteGroup { notes: vec![target], active: target });
        data.groups.len() - 1
    });
    let before = front(data, target);
    let group = &mut data.groups[into];
    let at = group.notes.iter().position(|&id| id == before).map_or(0, |i| i + 1);
    group.notes.splice(at..at, ids);
    group.active = active;
}

/// Takes a note out: it is a note on its own again. A group of one is no group.
pub fn detach(data: &mut StoreData, note: Guid) {
    let Some(i) = group_index(data, note) else { return };
    let group = &mut data.groups[i];
    let at = group.notes.iter().position(|&id| id == note).unwrap_or(0);
    group.notes.remove(at);
    if group.active == note {
        if let Some(&next) = group.notes.get(at).or(group.notes.last()) {
            group.active = next;
        }
    }
    if group.notes.len() < 2 {
        data.groups.remove(i);
    }
}

/// Moves a tab to a place among the tabs that show (`NoteTabs.Move`).
pub fn move_to(data: &mut StoreData, note: Guid, index: usize) {
    let Some(i) = group_index(data, note) else { return };
    let mut tabs = tabs(data, note);
    tabs.retain(|&id| id != note);
    let notes = &mut data.groups[i].notes;
    notes.retain(|&id| id != note);
    // Right after the tab now before it (closed notes in between keep their own place).
    let before = index.min(tabs.len()).checked_sub(1).map(|k| tabs[k]);
    let at = notes.iter().position(|&id| Some(id) == before).map_or(0, |k| k + 1);
    notes.insert(at, note);
}

/// After loading: drops ids of notes that no longer exist or appear twice, and groups left with one note.
pub fn clean(data: &mut StoreData) {
    let mut left: HashSet<Guid> = data.notes.iter().map(|n| n.id).collect();
    for group in &mut data.groups {
        group.notes.retain(|id| left.remove(id));
    }
    data.groups.retain(|g| g.notes.len() >= 2);
}
