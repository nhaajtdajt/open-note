/// Who this copy is. Open Note Lab tries new features next to the installed Open Note: its own name,
/// data folder and global shortcuts, and no startup or Start menu entry, so it never touches the
/// other app's notes. Set [`AppIdentity::IS_LAB`] to false to ship the same code as Open Note.
pub struct AppIdentity;

impl AppIdentity {
    pub const IS_LAB: bool = false;
    pub const NAME: &'static str = if Self::IS_LAB { "Open Note Lab" } else { "Open Note" };

    /// The data folder's name under %LOCALAPPDATA%.
    pub const FOLDER: &'static str = if Self::IS_LAB { "OpenNoteLab" } else { "OpenNote" };

    /// What every global shortcut starts with: two apps can't own the same one.
    pub const HOTKEY_PREFIX: &'static str = if Self::IS_LAB { "Ctrl+Alt+Shift+" } else { "Ctrl+Alt+" };
}
