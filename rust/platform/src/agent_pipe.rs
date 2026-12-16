//! The opennote-ai command's pipe (Services/AgentServer.cs): the running app's end, and the command
//! itself. One JSON line each way, so either app's command can talk to either app.

use std::fs::File;
use std::io::{self, BufRead, BufReader, Read, Write};
use std::os::windows::io::{AsRawHandle, FromRawHandle};
use std::sync::Arc;
use std::time::{Duration, Instant};

use serde_json::{json, Value};
use windows::core::{HSTRING, PWSTR};
use windows::Win32::Foundation::*;
use windows::Win32::Security::Authorization::*;
use windows::Win32::Security::*;
use windows::Win32::Storage::FileSystem::*;
use windows::Win32::System::Pipes::*;
use windows::Win32::System::Threading::*;
use windows::Win32::System::IO::{CancelIoEx, GetOverlappedResult, OVERLAPPED};

use crate::single_instance::{is_running, Handle};

/// First word of the request a second launch sends to open a note file (not an opennote-ai command).
const OPEN_FILE_REQUEST: &str = "--open-file";
const MAX_REQUEST_BYTES: usize = 8 * 1024 * 1024;

fn pipe_name(instance_id: &str) -> HSTRING {
    HSTRING::from(format!(r"\\.\pipe\OpenNote-agent-{instance_id}"))
}

// ---------- The running app's end ----------

#[derive(Debug, PartialEq)]
pub enum Command {
    /// Open this .onote file as a new note (a file double-clicked while Open Note runs).
    OpenFile(String),
    /// One opennote-ai command and the folder it was run in.
    Run { args: Vec<String>, cwd: String },
}

#[derive(Debug, PartialEq)]
pub struct Reply {
    pub code: i32,
    pub output: String,
}

pub struct Request {
    pub deadline: Instant,
    pipe: Arc<Handle>,
}

impl Request {
    pub fn active(&self) -> bool {
        Instant::now() < self.deadline && unsafe { PeekNamedPipe(self.pipe.0, None, 0, None, None, None) }.is_ok()
    }
}

/// A named pipe that only this Windows user can open. Each connection carries one command.
/// Dropping it stops listening (without waiting for a command still being run).
pub struct AgentServer {
    stop: Arc<Handle>,
}

impl AgentServer {
    /// `run` is called on the pipe's own thread: have the UI thread do the work, and wait for its answer.
    pub fn start(instance_id: &str, run: impl Fn(Command) -> Reply + Send + 'static) -> windows::core::Result<AgentServer> {
        Self::start_deadlined(instance_id, move |command, _| run(command))
    }

    /// Passes the connection's remaining time through to the command handler.
    pub fn start_deadlined(instance_id: &str, run: impl Fn(Command, Instant) -> Reply + Send + 'static) -> windows::core::Result<AgentServer> {
        Self::start_guarded(instance_id, move |command, request| run(command, request.deadline))
    }

    pub fn start_guarded(instance_id: &str, run: impl Fn(Command, Request) -> Reply + Send + 'static) -> windows::core::Result<AgentServer> {
        Self::start_with(instance_id, Duration::from_secs(30), run)
    }

    fn start_with(instance_id: &str, deadline: Duration, run: impl Fn(Command, Request) -> Reply + Send + 'static) -> windows::core::Result<AgentServer> {
        let stop = Arc::new(Handle(unsafe { CreateEventW(None, true, false, None)? }));
        let (name, stopped) = (pipe_name(instance_id), stop.clone());
        std::thread::spawn(move || {
            // A client that broke off, or the pipe name is taken: wait a moment, then listen again.
            while listen(&name, &stopped, deadline, &run).is_err() {
                if unsafe { WaitForSingleObject(stopped.0, 500) } == WAIT_OBJECT_0 {
                    return;
                }
            }
        });
        Ok(AgentServer { stop })
    }
}

impl Drop for AgentServer {
    fn drop(&mut self) {
        unsafe {
            let _ = SetEvent(self.stop.0);
        }
    }
}

/// One pipe, reused for every command: making a new one while the command still holds the old one
/// fails, and left the app deaf for half a second after each command.
fn listen(name: &HSTRING, stop: &Handle, deadline: Duration, run: &impl Fn(Command, Request) -> Reply) -> io::Result<()> {
    let pipe = Pipe { handle: Arc::new(create_pipe(name)?), stop };
    loop {
        pipe.io(None, |ov| unsafe { ConnectNamedPipe(pipe.handle.0, Some(ov)) })?;
        // A client that never finishes its request can't block the next one.
        serve(&pipe, Instant::now() + deadline, run)?;
        unsafe { DisconnectNamedPipe(pipe.handle.0)? };
    }
}

fn serve(pipe: &Pipe, deadline: Instant, run: &impl Fn(Command, Request) -> Reply) -> io::Result<()> {
    let line = read_request(|buffer| pipe.read(buffer, deadline))?;
    let reply = run(parse_request(&line)?, Request { deadline, pipe: pipe.handle.clone() });
    let answer = format!("{}\n", json!({ "Code": reply.code, "Output": reply.output }));
    let mut rest = answer.as_bytes();
    while !rest.is_empty() {
        let n = pipe.io(Some(deadline), |ov| unsafe { WriteFile(pipe.handle.0, Some(rest), None, Some(ov)) })?;
        rest = &rest[n..];
    }
    // Wait until the command has read the answer and hung up (closing first would drop the answer),
    // but only until the deadline: a client that never reads can't keep the pipe from the next one.
    let mut buffer = [0u8; 4096];
    loop {
        match pipe.read(&mut buffer, deadline) {
            Ok(0) => return Ok(()),
            Ok(_) => {}
            Err(e) if matches!(e.kind(), io::ErrorKind::TimedOut | io::ErrorKind::Interrupted) => return Err(e),
            Err(_) => return Ok(()), // the command hung up: done
        }
    }
}

fn read_request(mut read: impl FnMut(&mut [u8]) -> io::Result<usize>) -> io::Result<Vec<u8>> {
    let mut line = Vec::new();
    let mut buffer = [0u8; 4096];
    loop {
        let n = read(&mut buffer)?;
        let end = buffer[..n].iter().position(|&b| b == b'\n');
        let count = end.unwrap_or(n);
        if line.len() + count > MAX_REQUEST_BYTES {
            return Err(io::Error::new(io::ErrorKind::InvalidData, "Open Note request is too large."));
        }
        line.extend_from_slice(&buffer[..count]);
        if n == 0 || end.is_some() {
            return Ok(line);
        }
    }
}

fn parse_request(line: &[u8]) -> io::Result<Command> {
    let bad = || io::Error::from(io::ErrorKind::InvalidData);
    let request: Value = serde_json::from_slice(line)?;
    let text = |v: &Value| v.as_str().map(str::to_string).ok_or_else(bad);
    let mut args = match &request["Args"] {
        Value::Null => Vec::new(),
        args => args.as_array().ok_or_else(bad)?.iter().map(text).collect::<io::Result<_>>()?,
    };
    if args.len() == 2 && args[0] == OPEN_FILE_REQUEST {
        return Ok(Command::OpenFile(args.remove(1)));
    }
    let cwd = if request["Cwd"].is_null() { String::new() } else { text(&request["Cwd"])? };
    Ok(Command::Run { args, cwd })
}

struct Pipe<'a> {
    handle: Arc<Handle>,
    stop: &'a Handle,
}

impl Pipe<'_> {
    fn read(&self, buffer: &mut [u8], deadline: Instant) -> io::Result<usize> {
        self.io(Some(deadline), |ov| unsafe { ReadFile(self.handle.0, Some(buffer), None, Some(ov)) })
    }

    /// Runs one overlapped call to its end: the bytes moved, or TimedOut / Interrupted (the app quits).
    fn io(&self, deadline: Option<Instant>, start: impl FnOnce(*mut OVERLAPPED) -> windows::core::Result<()>) -> io::Result<usize> {
        let done = Handle(unsafe { CreateEventW(None, true, false, None)? });
        let mut overlapped = OVERLAPPED { hEvent: done.0, ..Default::default() };
        let mut bytes = 0;
        match start(&mut overlapped) {
            Err(e) if e.code() == ERROR_PIPE_CONNECTED.to_hresult() => return Ok(0),
            Err(e) if e.code() != ERROR_IO_PENDING.to_hresult() => return Err(e.into()),
            _ => {}
        }
        let wait = deadline.map_or(INFINITE, |d| d.saturating_duration_since(Instant::now()).as_millis() as u32);
        let ended = unsafe { WaitForMultipleObjects(&[self.stop.0, done.0], false, wait) };
        unsafe {
            if ended.0 != 1 {
                // Windows may still be using the buffer: not before it has let go.
                let _ = CancelIoEx(self.handle.0, Some(&overlapped));
                let _ = GetOverlappedResult(self.handle.0, &overlapped, &mut bytes, true);
                return Err(if ended == WAIT_TIMEOUT { io::ErrorKind::TimedOut } else { io::ErrorKind::Interrupted }.into());
            }
            GetOverlappedResult(self.handle.0, &overlapped, &mut bytes, false)?;
        }
        Ok(bytes as usize)
    }
}

/// Like .NET's PipeOptions.CurrentUserOnly: owned by this user, who is the only one allowed in.
fn create_pipe(name: &HSTRING) -> io::Result<Handle> {
    unsafe {
        let user = token_user()?;
        let mut sid = PWSTR::null();
        ConvertSidToStringSidW(user.sid(), &mut sid)?;
        let text = sid.to_string().unwrap_or_default();
        LocalFree(Some(HLOCAL(sid.0 as _)));
        let mut security = PSECURITY_DESCRIPTOR::default();
        let sddl = HSTRING::from(format!("O:{text}D:P(A;;FA;;;{text})"));
        ConvertStringSecurityDescriptorToSecurityDescriptorW(&sddl, SDDL_REVISION_1, &mut security, None)?;
        let attributes = SECURITY_ATTRIBUTES {
            nLength: size_of::<SECURITY_ATTRIBUTES>() as u32,
            lpSecurityDescriptor: security.0,
            bInheritHandle: false.into(),
        };
        let handle = CreateNamedPipeW(
            name,
            PIPE_ACCESS_DUPLEX | FILE_FLAG_OVERLAPPED | FILE_FLAG_FIRST_PIPE_INSTANCE,
            PIPE_TYPE_BYTE | PIPE_READMODE_BYTE | PIPE_WAIT | PIPE_REJECT_REMOTE_CLIENTS,
            1, 0, 0, 0,
            Some(&attributes),
        );
        let error = io::Error::last_os_error();
        LocalFree(Some(HLOCAL(security.0)));
        if handle.is_invalid() { Err(error) } else { Ok(Handle(handle)) }
    }
}

/// The individual account, even when the token's default owner is a group.
struct TokenUser(Vec<usize>); // usize: aligned for the pointer in front

impl TokenUser {
    fn sid(&self) -> PSID {
        unsafe { (*(self.0.as_ptr() as *const TOKEN_USER)).User.Sid }
    }
}

fn token_user() -> windows::core::Result<TokenUser> {
    unsafe {
        let mut token = HANDLE::default();
        OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &mut token)?;
        let token = Handle(token);
        let mut buffer = vec![0usize; 32]; // the pointer and the longest SID take 76 bytes
        let mut used = 0;
        GetTokenInformation(token.0, windows::Win32::Security::TokenUser, Some(buffer.as_mut_ptr() as _), size_of_val(&buffer[..]) as u32, &mut used)?;
        Ok(TokenUser(buffer))
    }
}

// ---------- The command's end ----------

/// Sends a command to the running app, starting the app first if needed (OpenNote.exe next to this
/// exe), and prints the answer. Returns the exit code.
pub fn run_client(args: &[String], data_directory: &str, instance_id: &str, custom_data_directory: bool) -> i32 {
    let send = || -> Result<Reply, String> {
        let args = read_stdin_values(args)?;
        let pipe = connect(data_directory, instance_id, custom_data_directory)?;
        let cwd = std::env::current_dir().unwrap_or_default();
        let line = ask(pipe, &args, &cwd.to_string_lossy()).map_err(|e| e.to_string())?;
        let reply: Value = serde_json::from_slice(&line).map_err(|_| "Open Note gave no answer.".to_string())?;
        Ok(Reply { code: reply["Code"].as_i64().unwrap_or(0) as i32, output: reply["Output"].as_str().unwrap_or("").to_string() })
    };
    match send() {
        Ok(reply) if reply.code == 0 => print(&reply.output, io::stdout()),
        Ok(reply) => {
            print(&reply.output, io::stderr());
            return reply.code;
        }
        Err(message) => {
            print(&message, io::stderr());
            return 1;
        }
    }
    0
}

/// Hands a note file to the running app (a second launch, e.g. a double-click on an .onote file). False if it doesn't answer.
pub fn send_open_file(instance_id: &str, file: &str) -> bool {
    let Ok(Some(pipe)) = try_connect(instance_id, Duration::from_secs(10)) else { return false };
    ask(pipe, &[OPEN_FILE_REQUEST.to_string(), file.to_string()], "").ok()
        .and_then(|line| serde_json::from_slice::<Value>(&line).ok()).is_some_and(|reply| reply["Code"].as_i64() == Some(0))
}

fn ask(mut pipe: File, args: &[String], cwd: &str) -> io::Result<Vec<u8>> {
    pipe.write_all(format!("{}\n", json!({ "Args": args, "Cwd": cwd })).as_bytes())?;
    let mut line = Vec::new();
    BufReader::new(pipe).read_until(b'\n', &mut line)?;
    Ok(line)
}

/// "--text -" (or "--set -") reads the value from standard input, for text too long or awkward to quote.
fn read_stdin_values(args: &[String]) -> Result<Vec<String>, String> {
    let mut result = args.to_vec();
    for i in 1..result.len() {
        if matches!(result[i - 1].as_str(), "--text" | "--set") && result[i] == "-" {
            let mut bytes = Vec::new();
            io::stdin().take(MAX_REQUEST_BYTES as u64 + 1).read_to_end(&mut bytes).map_err(|e| e.to_string())?;
            if bytes.len() > MAX_REQUEST_BYTES {
                return Err("Open Note request is too large.".into());
            }
            result[i] = String::from_utf8_lossy(bytes.strip_prefix(b"\xEF\xBB\xBF").unwrap_or(&bytes)).into_owned();
        }
    }
    Ok(result)
}

fn connect(data_directory: &str, instance_id: &str, custom_data_directory: bool) -> Result<File, String> {
    let attempt = |wait| try_connect(instance_id, wait).map_err(|e| e.to_string());
    if let Some(pipe) = attempt(Duration::from_millis(500))? {
        return Ok(pipe);
    }
    let running = is_running(instance_id);
    if !running {
        let exe = std::env::current_exe().map_err(|e| e.to_string())?.with_file_name("OpenNote.exe");
        // Through the shell, so Open Note doesn't inherit this command's output: a terminal or an
        // agent reading it would otherwise wait until Open Note quits. (A folder name can't hold
        // a quote; a final \ is doubled so it doesn't escape the closing quote.)
        let end = if data_directory.ends_with('\\') { "\\" } else { "" };
        let arguments = if custom_data_directory { format!("--data \"{data_directory}{end}\"") } else { String::new() };
        crate::system::shell_execute(exe.as_os_str(), &arguments).map_err(|e| e.message())?;
    }
    let until = Instant::now() + Duration::from_secs(15);
    while Instant::now() < until {
        if let Some(pipe) = attempt(Duration::from_secs(1))? {
            return Ok(pipe);
        }
    }
    Err(if running {
        "Open Note is running but doesn't answer. If it was just updated, quit it (tray icon → Quit) and start it again."
    } else {
        "Open Note didn't start in time. If it shows a window (first start), finish it, then run the command again."
    }
    .to_string())
}

/// None when the app doesn't take the call in time.
fn try_connect(instance_id: &str, timeout: Duration) -> io::Result<Option<File>> {
    let name = pipe_name(instance_id);
    let until = Instant::now() + timeout;
    loop {
        // The server may learn who calls, not act as them.
        let flags = SECURITY_SQOS_PRESENT | SECURITY_IDENTIFICATION;
        match unsafe { CreateFileW(&name, (GENERIC_READ | GENERIC_WRITE).0, FILE_SHARE_NONE, None, OPEN_EXISTING, flags, None) } {
            Ok(handle) => {
                let pipe = unsafe { File::from_raw_handle(handle.0) };
                if !owned_by_this_user(&pipe)? {
                    return Err(io::Error::new(io::ErrorKind::PermissionDenied, "Could not connect to the pipe because it was not owned by the current user."));
                }
                return Ok(Some(pipe));
            }
            Err(e) if e.code() == ERROR_PIPE_BUSY.to_hresult() || e.code() == ERROR_FILE_NOT_FOUND.to_hresult() => {
                let left = until.saturating_duration_since(Instant::now());
                if left.is_zero() {
                    return Ok(None);
                }
                if e.code() == ERROR_PIPE_BUSY.to_hresult() {
                    let _ = unsafe { WaitNamedPipeW(&name, left.as_millis().clamp(1, 50) as u32) };
                } else {
                    std::thread::sleep(left.min(Duration::from_millis(20)));
                }
            }
            Err(e) => return Err(e.into()),
        }
    }
}

fn owned_by_this_user(pipe: &File) -> io::Result<bool> {
    let user = token_user()?;
    unsafe {
        let mut owner = PSID::default();
        let mut security = PSECURITY_DESCRIPTOR::default();
        GetSecurityInfo(HANDLE(pipe.as_raw_handle()), SE_KERNEL_OBJECT, OWNER_SECURITY_INFORMATION, Some(&mut owner), None, None, None, Some(&mut security)).ok()?;
        let same = EqualSid(owner, user.sid()).is_ok();
        LocalFree(Some(HLOCAL(security.0)));
        Ok(same)
    }
}

/// UTF-8 as it is for an agent reading through a pipe; on a real console Rust writes it as Unicode.
fn print(text: &str, mut to: impl Write) {
    let end = if text.ends_with('\n') { "" } else { "\r\n" };
    let _ = to.write_all(format!("{text}{end}").as_bytes()).and_then(|_| to.flush());
}

#[cfg(test)]
mod tests {
    use super::*;

    fn id(name: &str) -> String {
        format!("TEST-{name}-{}", std::process::id())
    }

    fn echo(command: Command) -> Reply {
        match command {
            Command::OpenFile(file) => Reply { code: 0, output: file },
            Command::Run { args, cwd } => Reply { code: args.len() as i32, output: format!("{}|{cwd}", args.join(" ")) },
        }
    }

    #[test]
    fn request_reader_stops_at_newline_and_rejects_oversized_input() {
        let mut short = &b"command\nunused"[..];
        assert_eq!(read_request(|buffer| short.read(buffer)).unwrap(), b"command");
        let mut large = io::repeat(b'x').take(MAX_REQUEST_BYTES as u64 + 1);
        assert_eq!(read_request(|buffer| large.read(buffer)).unwrap_err().kind(), io::ErrorKind::InvalidData);
    }

    #[test]
    fn requests_as_the_c_sharp_command_writes_them() {
        let run = |args: &[&str], cwd: &str| Command::Run { args: args.iter().map(|s| s.to_string()).collect(), cwd: cwd.into() };
        assert_eq!(parse_request(br#"{"Args":["new","T\u00ean \uD83D\uDE00"],"Cwd":"C:\\x"}"#).unwrap(), run(&["new", "Tên 😀"], r"C:\x"));
        assert_eq!(parse_request(br#"{"Args":["--open-file","a.onote"],"Cwd":""}"#).unwrap(), Command::OpenFile("a.onote".into()));
        assert_eq!(parse_request(b"{\"Args\":null,\"Cwd\":null}\n").unwrap(), run(&[], ""));
        assert_eq!(parse_request(b"null").unwrap(), run(&[], ""));
        assert!(parse_request(b"").is_err() && parse_request(b"{oops").is_err() && parse_request(br#"{"Args":[1]}"#).is_err());
    }

    #[test]
    fn the_pipe_acl_names_the_token_user() {
        let user = token_user().unwrap();
        let pipe = create_pipe(&pipe_name(&id("owner"))).unwrap();
        let mut owner = PSID::default();
        let mut acl = std::ptr::null_mut();
        let mut descriptor = PSECURITY_DESCRIPTOR::default();
        unsafe {
            GetSecurityInfo(pipe.0, SE_KERNEL_OBJECT, OWNER_SECURITY_INFORMATION | DACL_SECURITY_INFORMATION,
                Some(&mut owner), None, Some(&mut acl), None, Some(&mut descriptor)).ok().unwrap();
            let mut ace = std::ptr::null_mut();
            let found = !acl.is_null() && (*acl).AceCount == 1 && GetAce(acl, 0, &mut ace).is_ok();
            let correct = found && EqualSid(owner, user.sid()).is_ok() && {
                let access = ace.cast::<ACCESS_ALLOWED_ACE>();
                EqualSid(PSID((&raw const (*access).SidStart).cast_mut().cast()), user.sid()).is_ok()
            };
            LocalFree(Some(HLOCAL(descriptor.0)));
            assert!(correct);
        }
    }

    #[test]
    fn many_commands_one_after_another() {
        let id = id("many");
        let _server = AgentServer::start(&id, echo).unwrap();
        let started = Instant::now();
        for i in 0..40 {
            let big = "ổ".repeat(i * 1000);
            let pipe = try_connect(&id, Duration::from_secs(5)).unwrap().unwrap();
            let reply: Value = serde_json::from_slice(&ask(pipe, &["add".into(), big.clone()], "D:\\").unwrap()).unwrap();
            assert_eq!(reply, json!({ "Code": 2, "Output": format!("add {big}|D:\\") }));
        }
        assert!(started.elapsed() < Duration::from_secs(5), "never deaf for half a second: {:?}", started.elapsed());
        assert!(send_open_file(&id, r"C:\a b.onote"));
    }

    #[test]
    fn a_silent_or_broken_client_does_not_block_the_next() {
        let id = id("silent");
        let _server = AgentServer::start_with(&id, Duration::from_millis(300), |command, _| echo(command)).unwrap();
        let silent = try_connect(&id, Duration::from_secs(5)).unwrap().unwrap();
        assert!(send_open_file(&id, "x"), "answered after the silent one's time was up");
        drop(silent);
        let mut broken = try_connect(&id, Duration::from_secs(5)).unwrap().unwrap();
        broken.write_all(b"not json\n").unwrap();
        drop(broken);
        assert!(send_open_file(&id, "x"));
    }

    #[test]
    fn the_request_becomes_inactive_when_its_client_disconnects() {
        let id = id("cancel");
        let (ready, started) = std::sync::mpsc::channel();
        let (done, answer) = std::sync::mpsc::channel();
        let _server = AgentServer::start_guarded(&id, move |command, request| {
            let _ = ready.send(request.active());
            let until = Instant::now() + Duration::from_secs(2);
            while request.active() && Instant::now() < until {
                std::thread::sleep(Duration::from_millis(5));
            }
            let _ = done.send(!request.active() && Instant::now() < request.deadline);
            echo(command)
        }).unwrap();
        let mut pipe = try_connect(&id, Duration::from_secs(5)).unwrap().unwrap();
        pipe.write_all(b"{\"Args\":[\"add\"]}\n").unwrap();
        assert_eq!(started.recv_timeout(Duration::from_secs(3)), Ok(true));
        drop(pipe);
        assert_eq!(answer.recv_timeout(Duration::from_secs(3)), Ok(true));
    }

    #[test]
    fn stops_listening_when_dropped() {
        let id = id("drop");
        let server = AgentServer::start(&id, echo).unwrap();
        assert!(send_open_file(&id, "x"));
        drop(server);
        std::thread::sleep(Duration::from_millis(100));
        assert!(try_connect(&id, Duration::from_millis(50)).unwrap().is_none());
    }
}
