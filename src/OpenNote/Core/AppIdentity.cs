namespace OpenNote.Core;

/// <summary>
/// Who this copy is. Open Note Lab tries new features next to the installed Open Note: its own name,
/// data folder and global shortcuts, and no startup or Start menu entry, so it never touches the
/// other app's notes. Set <see cref="IsLab"/> to false to ship the same code as Open Note.
/// </summary>
public static class AppIdentity
{
    public const bool IsLab = true;
    public const string Name = IsLab ? "Open Note Lab" : "Open Note";

    /// <summary>The data folder's name under %LOCALAPPDATA%.</summary>
    public const string Folder = IsLab ? "OpenNoteLab" : "OpenNote";

    /// <summary>What every global shortcut starts with: two apps can't own the same one.</summary>
    public const string HotkeyPrefix = IsLab ? "Ctrl+Alt+Shift+" : "Ctrl+Alt+";
}
