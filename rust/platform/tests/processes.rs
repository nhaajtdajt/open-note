//! What needs more than one process. This program copies itself into a temp folder as OpenNote.exe
//! and opennote-ai.exe, which then behave like the app and the command; nothing is shown and the
//! real apps, their pipes and the user's clipboard are never touched.
#![windows_subsystem = "windows"] // no console window when the shell starts the copy

use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Command as Process, Stdio};
use std::sync::mpsc::channel;
use std::time::{Duration, Instant};

use opennote_platform::agent_pipe::{self, AgentServer, Command, Reply};
use opennote_platform::clipboard::{self, Clipboard};
use opennote_platform::shell_media::Pixels;
use opennote_platform::single_instance::{self, Launch};
use windows::core::{w, PCWSTR, PWSTR};
use windows::Win32::Foundation::{HANDLE, WAIT_OBJECT_0};
use windows::Win32::System::StationsAndDesktops::*;
use windows::Win32::System::Threading::*;

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let exe = std::env::current_exe().unwrap();
    match exe.file_stem().unwrap().to_str().unwrap() {
        "OpenNote" => return app(&args),
        "opennote-ai" => {
            let data = single_instance::parse_data_directory(&args).expect("only ever on a folder of its own");
            let rest = single_instance::without_data_argument(&args);
            std::process::exit(agent_pipe::run_client(&rest, &data, &single_instance::instance_id(&data), true));
        }
        _ => {}
    }
    if args.iter().any(|a| a == "clipboard") {
        return clipboard_round_trips();
    }

    let dir = std::env::temp_dir().join(format!("opennote-platform-processes-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    for name in ["OpenNote.exe", "opennote-ai.exe"] {
        std::fs::copy(&exe, dir.join(name)).unwrap();
    }
    command_and_app(&dir);
    let child = Process::new(&exe).arg("clipboard").output().unwrap();
    assert!(child.status.success(), "clipboard: {}", String::from_utf8_lossy(&child.stderr));
    // Windows lets go of an exe a moment after its process ended.
    let until = Instant::now() + Duration::from_secs(5);
    while std::fs::remove_dir_all(&dir).is_err() && Instant::now() < until {
        std::thread::sleep(Duration::from_millis(50));
    }
    assert!(!dir.exists());
    println!("processes: ok");
}

/// Stands in for Open Note: answers commands, writes down note files and new notes, quits when asked.
fn app(args: &[String]) {
    let data = single_instance::parse_data_directory(args).expect("only ever on a folder of its own");
    let id = single_instance::instance_id(&data);
    let note = args.iter().find(|a| a.ends_with(".onote"));
    let launch = Launch { exit: args.iter().any(|a| a == "--exit"), resumed: false, note_file: note.map(|n| n.as_str()) };
    let Some(mut instance) = single_instance::start(&id, &launch).unwrap() else { return };
    let log = move |line: String| {
        let mut file = std::fs::File::options().append(true).create(true).open(Path::new(&data).join("log.txt")).unwrap();
        writeln!(file, "{line}").unwrap();
    };
    let (quit, quits) = channel();
    let log_new = log.clone();
    instance.listen(move || log_new("new note".into()), move || quit.send(()).unwrap_or(())).unwrap();
    let server = AgentServer::start(&id, move |command| match command {
        Command::OpenFile(file) => {
            log(format!("open {file}"));
            Reply { code: 0, output: String::new() }
        }
        Command::Run { args, .. } if args.first().is_some_and(|a| a == "fail") => Reply { code: 3, output: "không được".into() },
        Command::Run { args, cwd } => Reply { code: 0, output: format!("{}\n{cwd}\n", args.join("¦")) },
    })
    .unwrap();
    let _ = quits.recv_timeout(Duration::from_secs(60)); // never left behind if the test dies
    drop(server);
}

fn command_and_app(dir: &Path) {
    let data = dir.join("dữ liệu");
    std::fs::create_dir(&data).unwrap();
    let data_text = data.to_str().unwrap();
    let id = single_instance::instance_id(data_text);
    let ai = |args: &[&str], input: &str| {
        let mut child = Process::new(dir.join("opennote-ai.exe"))
            .args(args).args(["--data", &format!("{data_text}\\")]).current_dir(dir)
            .stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::piped()).spawn().unwrap();
        child.stdin.take().unwrap().write_all(input.as_bytes()).unwrap();
        let out = child.wait_with_output().unwrap();
        (out.status.code().unwrap(), String::from_utf8(out.stdout).unwrap(), String::from_utf8(out.stderr).unwrap())
    };
    let open_note = |args: &[&str]| Process::new(dir.join("OpenNote.exe")).args(args).args(["--data", data_text]).status().unwrap();

    // The first command starts the app through the shell, and doesn't wait until the app quits.
    assert!(!single_instance::is_running(&id));
    let (code, out, err) = ai(&["add", "--text", "-"], "nhiều dòng\nvà \"ngoặc\" 😀");
    assert_eq!((code, err.as_str()), (0, ""));
    assert_eq!(out, format!("add¦--text¦nhiều dòng\nvà \"ngoặc\" 😀\n{}\n", dir.display()));
    assert!(single_instance::is_running(&id));
    let started = Instant::now();
    assert_eq!(ai(&["fail"], ""), (3, String::new(), "không được\r\n".into()));
    assert!(started.elapsed() < Duration::from_secs(2));

    // Launching again: a note file goes to the running copy, without one it makes a new note.
    let note = dir.join("ghi chú.onote");
    std::fs::write(&note, "{}").unwrap();
    open_note(&[note.to_str().unwrap()]);
    open_note(&[]);
    let expected = format!("open {}\nnew note\n", note.display());
    let until = Instant::now() + Duration::from_secs(5);
    let log = || std::fs::read_to_string(data.join("log.txt")).unwrap_or_default();
    while log() != expected && Instant::now() < until {
        std::thread::sleep(Duration::from_millis(20));
    }
    assert_eq!(log(), expected);

    open_note(&["--exit"]);
    assert!(!single_instance::is_running(&id), "--exit returns once the app is gone");
}

/// In a window station of its own, which has its own clipboard.
fn clipboard_round_trips() {
    unsafe {
        let station = CreateWindowStationW(PCWSTR::null(), 0, 0x37F, None).unwrap();
        SetProcessWindowStation(station).unwrap();
        let desktop = CreateDesktopW(w!("test"), PCWSTR::null(), None, Default::default(), 0x1FF, None).unwrap();
        SetThreadDesktop(desktop).unwrap();
    }
    assert_ne!(station_name().to_lowercase(), "winsta0", "this would be the user's clipboard");

    let picture = Pixels { width: 3, height: 2, bgra: (0..24u8).map(|i| if i % 4 == 3 { 255 } else { i * 10 }).collect() };
    let files: Vec<PathBuf> = vec![r"C:\a b\ảnh.png".into(), r"D:\2.mp4".into()];
    let mine = clipboard::format("OpenNoteTestSpans");
    let rtf = br"{\rtf1 {\b x}}".to_vec();
    clipboard::write(None, &[
        (mine, vec![1, 2, 3]),
        (clipboard::rtf_format(), rtf.clone()),
        clipboard::encode_text("Tiếng Việt\r\n😀"),
        clipboard::encode_files(&files),
        (clipboard::png_format(), vec![9; 100]),
        clipboard::encode_bitmap(&picture),
    ]).unwrap();
    let read = Clipboard::open(None).unwrap();
    assert!(read.has(mine) && read.has(clipboard::TEXT) && !read.has(clipboard::format("OpenNoteTestNothing")));
    assert_eq!(read.bytes(mine).unwrap()[..3], [1, 2, 3]);
    assert_eq!(read.bytes(clipboard::rtf_format()).unwrap()[..rtf.len()], rtf[..]);
    assert_eq!(read.text().unwrap(), "Tiếng Việt\r\n😀");
    assert_eq!(read.files(), files);
    assert_eq!(read.bytes(clipboard::png_format()).unwrap()[..100], [9; 100]);
    assert_eq!(read.bitmap().unwrap(), picture);
    drop(read);

    // .NET reads what we write, and we read what .NET writes. A child only lands in this station when
    // told to; should it ever end up on the user's desktop, our own format isn't there and it stops
    // before it reads or writes anything.
    let dir = std::env::temp_dir().join(format!("opennote-platform-clipboard-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let (script, answer) = (dir.join("c.ps1"), dir.join("out.txt"));
    let code = "\u{feff}Add-Type -AssemblyName PresentationCore; $c=[Windows.Clipboard]
if (-not $c::ContainsData('OpenNoteTestSpans')) { exit 9 }
$b=$c::GetImage(); $said=\"$($c::GetText())|$($c::GetFileDropList() -join ';')|$($c::GetData('Rich Text Format'))|$($b.PixelWidth)x$($b.PixelHeight)\"
[IO.File]::WriteAllText(\"$PSScriptRoot\\out.txt\", $said)
$d=New-Object Windows.DataObject; $d.SetData('UnicodeText','từ .NET'); $d.SetData('Rich Text Format','{\\rtf1 y}')
$d.SetData('FileDrop',[string[]]@('C:\\x.png'))
$d.SetImage([Windows.Media.Imaging.BitmapSource]::Create(2,1,96,96,[Windows.Media.PixelFormats]::Bgr32,$null,[byte[]](1,2,3,0,4,5,6,0),8))
$c::SetDataObject($d,$true)";
    std::fs::write(&script, code).unwrap();
    let exit = run_here(&format!("powershell.exe -NoProfile -STA -ExecutionPolicy Bypass -File \"{}\"", script.display()));
    assert_eq!(exit, 0);
    let said = std::fs::read_to_string(&answer).unwrap();
    std::fs::remove_dir_all(dir).unwrap();
    assert_eq!(said, format!("Tiếng Việt\r\n😀|C:\\a b\\ảnh.png;D:\\2.mp4|{}|3x2", String::from_utf8_lossy(&rtf)));
    let read = Clipboard::open(None).unwrap();
    assert_eq!(read.text().unwrap(), "từ .NET");
    assert!(read.bytes(clipboard::rtf_format()).unwrap().starts_with(br"{\rtf1 y}"));
    assert_eq!(read.files(), [PathBuf::from(r"C:\x.png")]);
    assert_eq!(read.bitmap().unwrap(), Pixels { width: 2, height: 1, bgra: vec![1, 2, 3, 255, 4, 5, 6, 255] });
    drop(read);
    clipboard::write_text(None, "").unwrap();
    assert_eq!(Clipboard::open(None).unwrap().text().unwrap(), "");
}

/// Runs a program on this process's own window station and desktop, and waits for its exit code.
fn run_here(command: &str) -> u32 {
    unsafe {
        let mut place: Vec<u16> = format!("{}\\test\0", station_name()).encode_utf16().collect();
        let mut command: Vec<u16> = format!("{command}\0").encode_utf16().collect();
        let start = STARTUPINFOW { cb: size_of::<STARTUPINFOW>() as u32, lpDesktop: PWSTR(place.as_mut_ptr()), ..Default::default() };
        let mut started = PROCESS_INFORMATION::default();
        CreateProcessW(None, Some(PWSTR(command.as_mut_ptr())), None, None, false, CREATE_NO_WINDOW, None, None, &start, &mut started).unwrap();
        if WaitForSingleObject(started.hProcess, 60_000) != WAIT_OBJECT_0 {
            TerminateProcess(started.hProcess, 8).unwrap();
        }
        let mut code = 0;
        GetExitCodeProcess(started.hProcess, &mut code).unwrap();
        code
    }
}

fn station_name() -> String {
    let mut name = [0u16; 128];
    unsafe {
        GetUserObjectInformationW(HANDLE(GetProcessWindowStation().unwrap().0), UOI_NAME, Some(name.as_mut_ptr() as _), 256, None).unwrap();
    }
    String::from_utf16_lossy(&name).trim_end_matches('\0').to_string()
}
