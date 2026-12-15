//! One running copy per data folder. The usual paths use the same event and mutex names as the
//! C# app. A second launch asks for a new note, opens a note file, or asks it to save and quit.

use std::path::{Path, PathBuf};
use std::os::windows::fs::OpenOptionsExt;
use std::time::Duration;

use windows::core::{Result, HSTRING};
use windows::Win32::Foundation::*;
use windows::Win32::Globalization::{LCMapStringEx, LCMAP_UPPERCASE, LOCALE_NAME_INVARIANT};
use windows::Win32::Security::Cryptography::{BCryptHash, BCRYPT_SHA256_ALG_HANDLE};
use windows::Win32::System::Threading::*;

use crate::agent_pipe;

/// %LOCALAPPDATA%\`folder` (AppIdentity.Folder). The app used to be called DeskNotes: with
/// `move_old` (not for the Lab) its data folder is moved over once, so nobody loses notes when updating.
pub fn default_data_directory(folder: &str, move_old: bool) -> PathBuf {
    data_directory_in(&crate::packaging::local_app_data(), folder, move_old)
}

fn data_directory_in(local: &Path, folder: &str, move_old: bool) -> PathBuf {
    let (current, legacy) = (local.join(folder), local.join("DeskNotes"));
    if !move_old || current.is_dir() || !legacy.is_dir() {
        return current;
    }
    // A DeskNotes still running would recreate its folder on its next save, stranding
    // those edits: ask it to save and quit first.
    let id = path_id(&legacy.to_string_lossy());
    if let Some(running) = open_mutex(&format!(r"Local\DeskNotes-{id}")) {
        set_event(&format!(r"Local\DeskNotes-exit-{id}"));
        if !wait_for_exit(&running) {
            return legacy;
        }
        unsafe {
            let _ = ReleaseMutex(running.0);
        }
    }
    if std::fs::rename(&legacy, &current).is_err() {
        // Another copy starting at the same moment may have just moved it: then use the new place.
        if current.is_dir() && !legacy.is_dir() {
            return current;
        }
        return legacy; // in use or locked: keep using it rather than start empty
    }
    current
}

/// The folder after `--data`, absolute and without a trailing \, so "D:\notes" and "D:\notes\" are
/// one data folder and one running copy.
pub fn parse_data_directory(args: &[String]) -> Option<String> {
    let folder = args.get(args.iter().position(|a| a == "--data")? + 1)?;
    // Like the C# app, "--data" with an empty name ends the app instead of quietly using the main notes.
    let full = std::path::absolute(folder).expect("--data needs a folder").to_string_lossy().into_owned();
    Some(match full.strip_suffix('\\') {
        Some(trimmed) if !trimmed.ends_with(':') => trimmed.to_string(), // "D:\" keeps it
        _ => full,
    })
}

/// The arguments without `--data <folder>` (already used to pick the data folder).
pub fn without_data_argument(args: &[String]) -> Vec<String> {
    let mut rest = args.to_vec();
    if let Some(i) = args.iter().position(|a| a == "--data") {
        rest.drain(i..(i + 2).min(args.len()));
    }
    rest
}

/// 16 hex digits that stand for a data folder in the names below: the start of the SHA-256 of its
/// upper-case path, as UTF-8.
pub fn instance_id(data_directory: &str) -> String {
    let path = Path::new(data_directory);
    for ancestor in path.ancestors() {
        let Ok(full) = ancestor.canonicalize() else { continue };
        let rest = path.strip_prefix(ancestor).expect("ancestor is a prefix");
        let resolved = if rest.as_os_str().is_empty() { full } else { full.join(rest) };
        let resolved = resolved.to_string_lossy();
        let normalized = if let Some(unc) = resolved.strip_prefix(r"\\?\UNC\") {
            format!(r"\\{unc}")
        } else {
            resolved.strip_prefix(r"\\?\").unwrap_or(&resolved).to_owned()
        };
        return path_id(&normalized);
    }
    path_id(data_directory)
}

fn path_id(data_directory: &str) -> String {
    let upper = to_upper_invariant(data_directory);
    let mut hash = [0u8; 32];
    unsafe {
        BCryptHash(BCRYPT_SHA256_ALG_HANDLE, None, upper.as_bytes(), &mut hash).ok().expect("SHA-256 is part of Windows");
    }
    hash[..8].iter().map(|b| format!("{b:02X}")).collect()
}

/// .NET's ToUpperInvariant as the C# app runs it (Windows' own tables: one character to one, so ß stays ß).
fn to_upper_invariant(s: &str) -> String {
    let source: Vec<u16> = s.encode_utf16().collect();
    let mut upper = vec![0u16; source.len()];
    let n = unsafe { LCMapStringEx(LOCALE_NAME_INVARIANT, LCMAP_UPPERCASE, &source, Some(&mut upper), None, None, LPARAM(0)) };
    if n == 0 { s.to_string() } else { String::from_utf16_lossy(&upper) }
}

/// What a launch is for.
#[derive(Default)]
pub struct Launch<'a> {
    /// `--exit`: ask the running copy to save and quit, and wait until it has (an installer replaces the files next).
    pub exit: bool,
    /// `--resume`: the helper left behind at shutdown; it finds the app already running and leaves quietly.
    pub resumed: bool,
    /// An .onote file to open (full path).
    pub note_file: Option<&'a str>,
}

/// Takes the data folder for this process, or tells the copy that has it what is wanted and returns
/// None: quit then. The answer belongs to this thread (a mutex has an owner) and must live as long as the app.
pub fn start(id: &str, launch: &Launch) -> Result<Option<Instance>> {
    let (mutex, first) = unsafe {
        let mutex = Handle(CreateMutexW(None, true, &HSTRING::from(format!(r"Local\OpenNote-{id}")))?);
        (mutex, GetLastError() != ERROR_ALREADY_EXISTS)
    };
    if first && !launch.exit {
        return Ok(Some(Instance { mutex, names: [new_note_event(id), exit_event(id)], listening: None, data_lock: None }));
    }
    let mut owned = first;
    if let (false, false, Some(file)) = (launch.resumed, launch.exit, launch.note_file) {
        agent_pipe::send_open_file(id, file); // the running copy opens it
    } else if !launch.resumed && !first {
        if launch.exit {
            if !set_event(&exit_event(id)) {
                return Err(ERROR_NOT_READY.into());
            }
            if !wait_for_exit(&mutex) {
                return Err(ERROR_TIMEOUT.into());
            }
            owned = true;
        } else {
            set_event(&new_note_event(id));
        }
    }
    if owned {
        unsafe {
            let _ = ReleaseMutex(mutex.0);
        }
    }
    Ok(None)
}

/// Whether a copy runs on this data folder.
pub fn is_running(id: &str) -> bool {
    open_mutex(&format!(r"Local\OpenNote-{id}")).is_some()
}

fn new_note_event(id: &str) -> String {
    format!(r"Local\OpenNote-new-{id}")
}

fn exit_event(id: &str) -> String {
    format!(r"Local\OpenNote-exit-{id}")
}

/// This process is the one for its data folder; dropping it (last, on the same thread) lets another one start.
pub struct Instance {
    data_lock: Option<std::fs::File>,
    mutex: Handle,
    names: [String; 2],
    listening: Option<(Handle, std::thread::JoinHandle<()>)>,
}

impl Instance {
    /// Also excludes aliases that resolve to distinct names, including across sessions.
    pub fn lock_data(&mut self, directory: &Path) -> std::io::Result<()> {
        std::fs::create_dir_all(directory)?;
        self.data_lock = Some(std::fs::OpenOptions::new().write(true).create(true).truncate(false)
            .share_mode(0).open(directory.join(".opennote.lock"))?);
        Ok(())
    }

    /// Starts hearing other launches. The closures run on a thread of their own: post to the UI thread.
    pub fn listen(&mut self, new_note: impl Fn() + Send + 'static, exit: impl Fn() + Send + 'static) -> Result<()> {
        let event = |name: &str| unsafe { CreateEventW(None, false, false, &HSTRING::from(name)) }.map(Handle);
        let (wanted, quit) = (event(&self.names[0])?, event(&self.names[1])?);
        let stop = Handle(unsafe { CreateEventW(None, true, false, None)? });
        let stopped = stop.clone()?;
        let thread = std::thread::spawn(move || loop {
            match unsafe { WaitForMultipleObjects(&[stopped.get(), wanted.get(), quit.get()], false, INFINITE) }.0 {
                1 => new_note(),
                2 => exit(),
                _ => return,
            }
        });
        self.listening = Some((stop, thread));
        Ok(())
    }
}

impl Drop for Instance {
    fn drop(&mut self) {
        // The events go first, so a launch right now starts its own copy or finds nobody to ask.
        if let Some((stop, thread)) = self.listening.take() {
            unsafe {
                let _ = SetEvent(stop.0);
            }
            let _ = thread.join();
        }
        self.data_lock = None;
        unsafe {
            let _ = ReleaseMutex(self.mutex.0);
        }
    }
}

/// A kernel handle, closed when dropped.
pub(crate) struct Handle(pub HANDLE);

// Kernel handles belong to the process, not to a thread. (Owning a mutex does, but that is up to its user.)
unsafe impl Send for Handle {}
unsafe impl Sync for Handle {}

impl Handle {
    /// For closures on another thread: they must capture the whole Handle, not the raw field.
    fn get(&self) -> HANDLE {
        self.0
    }

    fn clone(&self) -> Result<Handle> {
        let mut copy = HANDLE::default();
        unsafe {
            let process = GetCurrentProcess();
            DuplicateHandle(process, self.0, process, &mut copy, 0, false, DUPLICATE_SAME_ACCESS)?;
        }
        Ok(Handle(copy))
    }
}

impl Drop for Handle {
    fn drop(&mut self) {
        unsafe {
            let _ = CloseHandle(self.0);
        }
    }
}

fn open_mutex(name: &str) -> Option<Handle> {
    unsafe { OpenMutexW(SYNCHRONIZATION_SYNCHRONIZE | MUTEX_MODIFY_STATE, false, &HSTRING::from(name)) }.ok().map(Handle)
}

fn set_event(name: &str) -> bool {
    unsafe { OpenEventW(EVENT_MODIFY_STATE, false, &HSTRING::from(name)) }.is_ok_and(|e| unsafe { SetEvent(Handle(e).0) }.is_ok())
}

/// Waits (up to 10 s) until the running instance has saved and quit; true when it has (and the mutex is ours).
fn wait_for_exit(instance: &Handle) -> bool {
    let wait = unsafe { WaitForSingleObject(instance.0, Duration::from_secs(10).as_millis() as u32) };
    wait == WAIT_OBJECT_0 || wait == WAIT_ABANDONED // it ended without releasing the mutex: gone all the same
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::mpsc::channel;

    fn strings(args: &[&str]) -> Vec<String> {
        args.iter().map(|s| s.to_string()).collect()
    }

    /// The ids .NET 10 gives with the C# app's settings (System.Globalization.UseNls).
    #[test]
    fn ids_are_the_same_as_the_c_sharp_app() {
        assert_eq!(instance_id(r"C:\Users\Đạt\AppData\Local\OpenNoteLab"), "E915DEFB9C7398D1");
        assert_eq!(instance_id("D:\\straße ǆ ﬁ\\ноты"), "9CF10F7447B640B3");
        assert_eq!(instance_id("D:\\\u{10428} ı ſ"), "0A3836AAF9CEE0FD");
    }

    #[test]
    fn the_data_argument() {
        let d = |s: &[&str]| parse_data_directory(&strings(s));
        assert_eq!(d(&["--exit", "--data", r"D:\notes\"]).as_deref(), Some(r"D:\notes"));
        assert_eq!(d(&["--data", r"D:\a\..\notes"]).as_deref(), Some(r"D:\notes"));
        assert_eq!(d(&["--data", "D:/notes/"]).as_deref(), Some(r"D:\notes"));
        assert_eq!(d(&["--data", r"D:\"]).as_deref(), Some(r"D:\"));
        assert_eq!(d(&["--data"]), None);
        assert_eq!(d(&["x"]), None);
        assert_eq!(without_data_argument(&strings(&["a", "--data", "x", "b"])), ["a", "b"]);
        assert_eq!(without_data_argument(&strings(&["a", "--data"])), ["a"]);
    }

    #[test]
    fn aliases_of_the_same_directory_signal_one_instance() {
        let parent = crate::win32::temp_dir("instance-alias");
        let store = parent.join("store");
        let alias = parent.join("alias");
        std::fs::create_dir(&store).unwrap();
        assert!(std::process::Command::new("cmd").args(["/C", "mklink", "/J"])
            .arg(&alias).arg(&store).output().unwrap().status.success());
        let store_id = instance_id(&store.to_string_lossy());
        let alias_id = instance_id(&alias.to_string_lossy());
        assert_eq!(store_id, alias_id);
        let mut first = start(&store_id, &Launch::default()).unwrap().unwrap();
        first.lock_data(&store).unwrap();
        assert!(start(&alias_id, &Launch::default()).unwrap().is_none());
        let mut other = start(&format!("{store_id}-other"), &Launch::default()).unwrap().unwrap();
        assert!(other.lock_data(&alias).is_err());
        drop(first);
        other.lock_data(&alias).unwrap();
        drop(other);
        std::fs::remove_dir(alias).unwrap();
        std::fs::remove_dir_all(parent).unwrap();
    }

    #[test]
    fn the_old_folder_is_moved_once() {
        let local = crate::win32::temp_dir("legacy");
        std::fs::create_dir(local.join("DeskNotes")).unwrap();
        std::fs::write(local.join(r"DeskNotes\notes.json"), "[]").unwrap();
        assert_eq!(data_directory_in(&local, "OpenNoteLab", false), local.join("OpenNoteLab"));
        assert!(local.join("DeskNotes").exists());
        assert_eq!(data_directory_in(&local, "OpenNote", true), local.join("OpenNote"));
        assert!(local.join(r"OpenNote\notes.json").exists() && !local.join("DeskNotes").exists());
        std::fs::remove_dir_all(local).unwrap();
    }

    #[test]
    fn a_second_launch_signals_the_first() {
        let id = format!("TEST{:08X}", std::process::id());
        assert!(!is_running(&id));
        assert!(start(&id, &Launch { exit: true, ..Default::default() }).unwrap().is_none(), "nothing to ask to quit");
        // The first copy has a thread of its own, as it would have a process.
        let (heard, hears) = channel();
        let (quit, quits) = channel::<()>();
        let (ready, is_ready) = channel();
        let first_id = id.clone();
        let first = std::thread::spawn(move || {
            let mut first = start(&first_id, &Launch::default()).unwrap().expect("the first one runs");
            let tell = heard.clone();
            first.listen(move || heard.send("new").unwrap(), move || {
                tell.send("exit").unwrap();
                let _ = quit.send(());
            }).unwrap();
            ready.send(()).unwrap();
            quits.recv().unwrap();
            std::thread::sleep(Duration::from_millis(200)); // saving
        });
        is_ready.recv().unwrap();
        let wait = Duration::from_secs(5);
        assert!(is_running(&id));
        assert!(start(&id, &Launch::default()).unwrap().is_none());
        assert_eq!(hears.recv_timeout(wait), Ok("new"));
        assert!(start(&id, &Launch { resumed: true, ..Default::default() }).unwrap().is_none());
        let asked = std::time::Instant::now();
        assert!(start(&id, &Launch { exit: true, ..Default::default() }).unwrap().is_none());
        assert_eq!(hears.recv_timeout(wait), Ok("exit"), "and nothing from the quiet one before");
        assert!(asked.elapsed() >= Duration::from_millis(200), "waited until it was gone");
        first.join().unwrap();
        assert!(!is_running(&id));
        drop(start(&id, &Launch::default()).unwrap().expect("free again"));
    }
}
