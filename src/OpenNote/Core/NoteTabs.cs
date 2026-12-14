namespace OpenNote.Core;

/// <summary>One window's tabs, in order. Every tab is still a whole note of its own: its title, mark, color and text.</summary>
public sealed class NoteGroup
{
    public List<Guid> Notes { get; set; } = [];

    /// <summary>The tab in front.</summary>
    public Guid Active { get; set; }
}

/// <summary>
/// Notes put together as tabs. A group only lists note ids, so grouping, ungrouping or losing the
/// list never changes a note. A closed or archived note keeps its place and comes back as a tab.
/// </summary>
public static class NoteTabs
{
    public static NoteGroup? GroupOf(StoreData data, Note note) => data.Groups.Find(g => g.Notes.Contains(note.Id));

    /// <summary>The tabs of the note's window: the notes of its group that are on the desktop, in order. A note on its own gives just itself.</summary>
    public static List<Note> Tabs(StoreData data, Note note)
    {
        if (GroupOf(data, note) is not { } group)
            return [note];
        var tabs = group.Notes.Select(id => data.Notes.Find(n => n.Id == id)).OfType<Note>()
            .Where(n => n.State == NoteState.Visible).ToList();
        return tabs.Count > 0 ? tabs : [note];
    }

    /// <summary>The note whose window shows: the active tab, or the first one when that was closed.</summary>
    public static Note Front(StoreData data, Note note)
    {
        var tabs = Tabs(data, note);
        var active = GroupOf(data, note)?.Active;
        return tabs.Find(n => n.Id == active) ?? tabs[0];
    }

    public static void Activate(StoreData data, Note note)
    {
        if (GroupOf(data, note) is { } group)
            group.Active = note.Id;
    }

    /// <summary>Puts a note (with all its tabs) into another note's window, right after that window's active tab, and in front.</summary>
    public static void Merge(StoreData data, Note moved, Note target)
    {
        var from = GroupOf(data, moved);
        var into = GroupOf(data, target);
        if (moved == target || (from is not null && from == into))
            return;
        var ids = from?.Notes ?? [moved.Id];
        var front = Front(data, moved).Id;
        if (from is not null)
            data.Groups.Remove(from);
        if (into is null)
            data.Groups.Add(into = new NoteGroup { Notes = [target.Id], Active = target.Id });
        into.Notes.InsertRange(into.Notes.IndexOf(Front(data, target).Id) + 1, ids);
        into.Active = front;
    }

    /// <summary>Takes a note out: it is a note on its own again. A group of one is no group.</summary>
    public static void Detach(StoreData data, Note note)
    {
        if (GroupOf(data, note) is not { } group)
            return;
        int at = group.Notes.IndexOf(note.Id);
        group.Notes.RemoveAt(at);
        if (group.Active == note.Id && group.Notes.Count > 0)
            group.Active = group.Notes[Math.Min(at, group.Notes.Count - 1)];
        if (group.Notes.Count < 2)
            data.Groups.Remove(group);
    }

    /// <summary>Moves a tab to a place among the tabs that show.</summary>
    public static void Move(StoreData data, Note note, int index)
    {
        if (GroupOf(data, note) is not { } group)
            return;
        var tabs = Tabs(data, note);
        tabs.Remove(note);
        group.Notes.Remove(note.Id);
        // Right after the tab now before it (closed notes in between keep their own place).
        group.Notes.Insert(index <= 0 ? 0 : group.Notes.IndexOf(tabs[Math.Min(index, tabs.Count) - 1].Id) + 1, note.Id);
    }

    /// <summary>After loading: drops ids of notes that no longer exist or appear twice, and groups left with one note.</summary>
    public static void Clean(StoreData data)
    {
        data.Groups ??= [];
        var left = data.Notes.Select(n => n.Id).ToHashSet();
        foreach (var group in data.Groups.Where(g => g is not null))
            group.Notes = (group.Notes ?? []).Where(left.Remove).ToList();
        data.Groups.RemoveAll(g => g is null || g.Notes.Count < 2);
    }
}
