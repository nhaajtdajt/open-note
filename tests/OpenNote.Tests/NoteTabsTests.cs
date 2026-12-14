using OpenNote.Core;

namespace OpenNote.Tests;

public sealed class NoteTabsTests
{
    readonly Note _a = new() { Heading = "a", IsImportant = true }, _b = new() { Heading = "b", IsImportant = true, Mark = "daisy" }, _c = new() { Heading = "c" };
    readonly StoreData _data;

    public NoteTabsTests() => _data = new StoreData { Notes = [_a, _b, _c] };

    string Tabs(Note n) => string.Concat(NoteTabs.Tabs(_data, n).Select(x => x.Heading));
    string Front(Note n) => NoteTabs.Front(_data, n).Heading;

    [Fact]
    public void Merge_PutsTheNoteAfterTheActiveTab_AndChangesNoNote()
    {
        NoteTabs.Merge(_data, _b, _a);
        NoteTabs.Activate(_data, _a);
        NoteTabs.Merge(_data, _c, _b); // dropped on the window, whichever tab is meant
        Assert.Equal(("acb", "c"), (Tabs(_a), Front(_b)));
        Assert.Equal((true, NoteMarks.Star), (_a.IsImportant, _a.Mark));
        Assert.Equal((true, "daisy"), (_b.IsImportant, _b.Mark));
        Assert.False(_c.IsImportant);
        NoteTabs.Merge(_data, _a, _b); // already together
        NoteTabs.Merge(_data, _a, _a);
        Assert.Equal("acb", Tabs(_a));
    }

    [Fact]
    public void Merge_OfTwoGroups_KeepsAllTabsAndTheDraggedOneInFront()
    {
        var d = new Note { Heading = "d" };
        _data.Notes.Add(d);
        NoteTabs.Merge(_data, _b, _a);
        NoteTabs.Merge(_data, d, _c);
        NoteTabs.Activate(_data, _c);
        NoteTabs.Merge(_data, _c, _a);
        Assert.Equal(("abcd", "c"), (Tabs(_a), Front(_a)));
        Assert.Single(_data.Groups);
    }

    [Fact]
    public void ClosedTab_LeavesTheOthersShowing_AndComesBackInItsPlace()
    {
        NoteTabs.Merge(_data, _b, _a);
        NoteTabs.Merge(_data, _c, _b);
        _b.State = NoteState.Hidden;
        Assert.Equal("ac", Tabs(_a));
        NoteTabs.Activate(_data, _b);
        Assert.Equal("a", Front(_c)); // the active one isn't showing: the first is
        _b.State = NoteState.Visible;
        Assert.Equal(("abc", "b"), (Tabs(_c), Front(_c)));
    }

    [Fact]
    public void Detach_AndMove()
    {
        NoteTabs.Merge(_data, _b, _a);
        NoteTabs.Merge(_data, _c, _b);
        NoteTabs.Move(_data, _c, 0);
        Assert.Equal("cab", Tabs(_a));
        NoteTabs.Move(_data, _c, 9);
        Assert.Equal("abc", Tabs(_a));
        NoteTabs.Detach(_data, _c);
        Assert.Equal(("ab", "b", "c"), (Tabs(_a), Front(_a), Tabs(_c)));
        NoteTabs.Detach(_data, _a);
        Assert.Empty(_data.Groups); // one note is no group
        Assert.Equal("b", Tabs(_b));
    }

    [Fact]
    public void Clean_DropsUnknownAndRepeatedNotes()
    {
        _data.Groups = [new() { Notes = [_a.Id, Guid.NewGuid(), _b.Id, _a.Id] }, new() { Notes = [_b.Id, _c.Id] }, null!];
        NoteTabs.Clean(_data);
        Assert.Equal("ab", Tabs(_a));
        Assert.Equal("c", Tabs(_c));
        Assert.Single(_data.Groups);
    }
}
