//! Small things the app asks Windows: settings, dates, opening files, the end of the session.

use std::ffi::OsStr;
use std::path::Path;
use std::sync::mpsc;
use std::thread;

use windows::core::{Result, BOOL, HSTRING, PCWSTR};
use windows::Win32::Foundation::{E_FAIL, FILETIME, HWND, LPARAM, LRESULT, SYSTEMTIME, WPARAM};
use windows::Win32::Globalization::*;
use windows::Win32::System::Time::{FileTimeToSystemTime, SystemTimeToTzSpecificLocalTimeEx};
use windows::Win32::UI::Input::KeyboardAndMouse::GetDoubleClickTime;
use windows::Win32::UI::Shell::{ShellExecuteExW, SEE_MASK_FLAG_NO_UI, SEE_MASK_NOASYNC, SHELLEXECUTEINFOW};
use windows::Win32::UI::WindowsAndMessaging::*;

use crate::win32::{Com, HiddenWindow};

/// "Show animations in Windows" (WPF's SystemParameters.ClientAreaAnimation).
pub fn client_area_animation() -> bool {
    let mut on = BOOL(1);
    unsafe {
        let _ = SystemParametersInfoW(SPI_GETCLIENTAREAANIMATION, 0, Some(&mut on as *mut _ as _), Default::default());
    }
    on.as_bool()
}

/// How long Windows waits for a second click (GetDoubleClickTime).
pub fn double_click_ms() -> u32 {
    unsafe { GetDoubleClickTime() }
}

// ---------- Dates ----------

/// A moment (milliseconds since 1970, UTC) on this PC's clock and calendar.
pub fn local_time(unix_ms: i64) -> SYSTEMTIME {
    let ticks = (unix_ms * 10_000 + 116_444_736_000_000_000) as u64;
    let file = FILETIME { dwLowDateTime: ticks as u32, dwHighDateTime: (ticks >> 32) as u32 };
    let (mut utc, mut local) = (SYSTEMTIME::default(), SYSTEMTIME::default());
    unsafe {
        let _ = FileTimeToSystemTime(&file, &mut utc);
        let _ = SystemTimeToTzSpecificLocalTimeEx(None, &utc, &mut local);
    }
    local
}

/// Date and time as Windows shows them here: .NET's ToString("g", CultureInfo.CurrentCulture).
pub fn format_short(unix_ms: i64) -> String {
    let t = local_time(unix_ms);
    format!("{} {}", date(&t, None), time(&t, &locale_info(LOCALE_SSHORTTIME)))
}

/// .NET's ToString("d MMM yyyy, HH:mm", CultureInfo.CurrentCulture), for the list of notes.
pub fn format_list(unix_ms: i64) -> String {
    let t = local_time(unix_ms);
    // In a .NET format ":" stands for the culture's own separator.
    format!("{}, {}", date(&t, Some("d MMM yyyy")), time(&t, &format!("HH'{}'mm", locale_info(LOCALE_STIME))))
}

// The user's own settings from here on: a null locale name is LOCALE_NAME_USER_DEFAULT.

fn date(t: &SYSTEMTIME, format: Option<&str>) -> String {
    let format = format.map(HSTRING::from);
    let (flags, format) = match &format {
        Some(f) => (ENUM_DATE_FORMATS_FLAGS(0), PCWSTR(f.as_ptr())),
        None => (DATE_SHORTDATE, PCWSTR::null()),
    };
    text(|buffer| unsafe { GetDateFormatEx(PCWSTR::null(), flags, Some(t), format, Some(buffer), PCWSTR::null()) })
}

fn time(t: &SYSTEMTIME, format: &str) -> String {
    text(|buffer| unsafe { GetTimeFormatEx(PCWSTR::null(), TIME_FORMAT_FLAGS(0), Some(t), &HSTRING::from(format), Some(buffer)) })
}

fn locale_info(what: u32) -> String {
    text(|buffer| unsafe { GetLocaleInfoEx(PCWSTR::null(), what, Some(buffer)) })
}

/// What `fill` writes; it returns the length with the final zero.
fn text(fill: impl FnOnce(&mut [u16]) -> i32) -> String {
    let mut buffer = [0u16; 128];
    let length = fill(&mut buffer);
    String::from_utf16_lossy(&buffer[..(length - 1).max(0) as usize])
}

// ---------- Opening files ----------

/// Opens a file, folder or address with the app Windows has for it. The shell may run its own
/// message loop: don't hold app state while calling it.
pub fn open(target: impl AsRef<OsStr>) -> Result<()> {
    shell_execute(target.as_ref(), "")
}

/// For settings.json and the like: Notepad when no app is associated with it.
pub fn open_or_notepad(file: &Path) {
    if open(file).is_err() {
        let _ = shell_execute(OsStr::new("notepad.exe"), &format!("\"{}\"", file.display()));
    }
}

pub fn open_in_explorer(folder: &Path) {
    let _ = shell_execute(OsStr::new("explorer.exe"), &format!("\"{}\"", folder.display()));
}

pub(crate) fn shell_execute(file: &OsStr, arguments: &str) -> Result<()> {
    let _com = Com::new();
    let (file, arguments) = (HSTRING::from(file), HSTRING::from(arguments));
    let mut info = SHELLEXECUTEINFOW {
        cbSize: size_of::<SHELLEXECUTEINFOW>() as u32,
        fMask: SEE_MASK_FLAG_NO_UI | SEE_MASK_NOASYNC,
        lpFile: PCWSTR(file.as_ptr()),
        lpParameters: PCWSTR(arguments.as_ptr()),
        nShow: SW_SHOWNORMAL.0,
        ..Default::default()
    };
    unsafe { ShellExecuteExW(&mut info) }
}

// ---------- The end of the session ----------

/// Answers Windows' shutdown query after asking the app to save.
pub struct SessionEnd {
    hwnd: isize,
    thread: Option<thread::JoinHandle<()>>,
}

impl SessionEnd {
    pub fn watch(save: impl Fn() -> bool + Send + 'static) -> Result<SessionEnd> {
        let (ready, window) = mpsc::sync_channel(0);
        let thread = thread::Builder::new().name("Windows session end".into()).spawn(move || {
            let made = HiddenWindow::new("OpenNoteSession", None, move |_, msg, w, _| match msg {
                WM_QUERYENDSESSION => Some(LRESULT(isize::from(save()))),
                WM_ENDSESSION => {
                    if w.0 != 0 {
                        save();
                    }
                    Some(LRESULT(0))
                }
                WM_CLOSE => {
                    unsafe { PostQuitMessage(0) };
                    Some(LRESULT(0))
                }
                _ => None,
            });
            if ready.send(made.as_ref().map(|window| window.hwnd.0 as isize).map_err(Clone::clone)).is_err() {
                return;
            }
            let Ok(_window) = made else { return };
            let mut msg = MSG::default();
            unsafe {
                while GetMessageW(&mut msg, None, 0, 0).0 > 0 {
                    DispatchMessageW(&msg);
                }
            }
        })?;
        let hwnd = window.recv().map_err(|_| windows::core::Error::from_hresult(E_FAIL))??;
        Ok(SessionEnd { hwnd, thread: Some(thread) })
    }
}

impl Drop for SessionEnd {
    fn drop(&mut self) {
        unsafe { let _ = PostMessageW(Some(HWND(self.hwnd as _)), WM_CLOSE, WPARAM(0), LPARAM(0)); }
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::{Arc, atomic::{AtomicUsize, Ordering::Relaxed}};

    const MOMENTS: [i64; 8] = [0, 951782400000, 1718000040000, 1765724400000, 1765684861000, 1893456000000, 946684799000, 1719792000000];

    /// Windows PowerShell runs .NET Framework, which uses Windows' own culture data as the C# app does
    /// (its CurrentCulture isn't always the user's, so that is asked for by name).
    #[test]
    fn dates_are_written_like_dotnet() {
        let script = format!(
            "[Console]::OutputEncoding=[Text.Encoding]::UTF8; $c=New-Object Globalization.CultureInfo((Get-ItemProperty 'HKCU:\\Control Panel\\International').LocaleName,$true); \
             foreach($m in {}){{ $d=[DateTimeOffset]::FromUnixTimeMilliseconds($m).UtcDateTime.ToLocalTime(); \
             $d.ToString('g',$c)+'|'+$d.ToString('d MMM yyyy, HH:mm',$c)+'|'+$d.ToString('yyyy-MM-dd HH:mm',[Globalization.CultureInfo]::InvariantCulture) }}",
            MOMENTS.map(|m| m.to_string()).join(",")
        );
        let out = std::process::Command::new("powershell.exe").args(["-NoProfile", "-Command", &script]).output().unwrap();
        let expected: Vec<String> = String::from_utf8(out.stdout).unwrap().lines().map(|l| l.trim_start_matches('\u{feff}').to_string()).collect();
        let ours = MOMENTS.map(|m| {
            let t = local_time(m);
            format!("{}|{}|{:04}-{:02}-{:02} {:02}:{:02}", format_short(m), format_list(m), t.wYear, t.wMonth, t.wDay, t.wHour, t.wMinute)
        });
        assert_eq!(ours.to_vec(), expected);
    }

    #[test]
    fn the_end_of_the_session_is_heard_before_windows_gets_its_yes() {
        let heard = Arc::new(AtomicUsize::new(0));
        let h = heard.clone();
        let watch = SessionEnd::watch(move || { h.fetch_add(1, Relaxed); true }).unwrap();
        let answer = unsafe { SendMessageW(HWND(watch.hwnd as _), WM_QUERYENDSESSION, Some(WPARAM(0)), Some(LPARAM(0))) };
        assert!(heard.load(Relaxed) == 1 && answer.0 == 1);
    }

    #[test]
    fn the_session_query_can_be_rejected_when_the_save_cannot_run() {
        let watch = SessionEnd::watch(|| false).unwrap();
        let answer = unsafe { SendMessageW(HWND(watch.hwnd as _), WM_QUERYENDSESSION, Some(WPARAM(0)), Some(LPARAM(0))) };
        assert_eq!(answer.0, 0);
    }

    #[test]
    fn confirmed_session_end_retries_a_save_that_could_not_run_at_query_time() {
        let attempts = Arc::new(AtomicUsize::new(0));
        let count = attempts.clone();
        let watch = SessionEnd::watch(move || count.fetch_add(1, Relaxed) > 0).unwrap();
        let send = |message, value| unsafe { SendMessageW(HWND(watch.hwnd as _), message, Some(WPARAM(value)), Some(LPARAM(0))) };
        assert_eq!(send(WM_QUERYENDSESSION, 0).0, 0);
        send(WM_ENDSESSION, 0);
        assert_eq!(attempts.load(Relaxed), 1);
        send(WM_ENDSESSION, 1);
        assert_eq!(attempts.load(Relaxed), 2);
    }

    #[test]
    fn a_missing_file_is_an_error_not_a_message_box() {
        assert!(open(r"C:\no such folder\no such file.xyz").is_err());
        let _ = client_area_animation();
    }
}
