//! The HTTPS calls of Core/AiCorrector.cs and GeminiKeyChecker.cs (there: HttpClient), through WinHTTP.
//! Blocking: call it from a background thread. Keys go in `headers` only, and nothing here logs anything.

use std::cell::UnsafeCell;
use std::ffi::c_void;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{channel, Receiver, RecvTimeoutError, Sender};
use std::sync::{Arc, OnceLock};
use std::time::{Duration, Instant};

use windows::core::{HSTRING, PCWSTR, PWSTR};
use windows::Win32::Networking::WinHttp::*;

pub struct Request<'a> {
    /// "GET" or "POST".
    pub method: &'a str,
    pub url: &'a str,
    pub headers: &'a [(&'a str, &'a str)],
    /// Sent as application/json; charset=utf-8.
    pub json: Option<&'a str>,
}

#[derive(Debug)]
pub struct Response {
    pub status: u32,
    pub body: String,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HttpError {
    /// A key with a stray character, or an address without https://. Says no more on purpose: a key must never be shown.
    Invalid,
    NoConnection,
    Timeout,
    Cancelled,
}

/// Stops a request from another thread.
#[derive(Clone, Default)]
pub struct CancelToken(Arc<AtomicBool>);

impl CancelToken {
    pub fn cancel(&self) {
        self.0.store(true, Ordering::Relaxed);
    }

    pub fn is_cancelled(&self) -> bool {
        self.0.load(Ordering::Relaxed)
    }
}

/// Sends a request and reads the whole answer, all within `timeout` (AiCorrector uses 20 s).
/// Any status is an answer. Redirects are not followed, so a key only goes to the address it was meant for.
pub fn send(request: &Request, timeout: Duration, cancel: &CancelToken) -> Result<Response, HttpError> {
    let deadline = Instant::now() + timeout;
    let url: Vec<u16> = request.url.encode_utf16().collect();
    let mut parts = URL_COMPONENTS {
        dwStructSize: size_of::<URL_COMPONENTS>() as u32,
        dwHostNameLength: u32::MAX,
        dwUrlPathLength: u32::MAX,
        dwExtraInfoLength: u32::MAX,
        ..Default::default()
    };
    if url.is_empty() {
        return Err(HttpError::Invalid); // Windows would take a length of 0 for "up to the final zero"
    }
    unsafe { WinHttpCrackUrl(&url, 0, &mut parts) }.map_err(|_| HttpError::Invalid)?;
    let part = |p: PWSTR, length: u32| match length {
        0 => String::new(),
        n => unsafe { String::from_utf16_lossy(std::slice::from_raw_parts(p.0, n as usize)) },
    };
    let host = part(parts.lpszHostName, parts.dwHostNameLength);
    let mut path = part(parts.lpszUrlPath, parts.dwUrlPathLength);
    path += &part(parts.lpszExtraInfo, parts.dwExtraInfoLength);
    let secure = parts.nScheme == WINHTTP_INTERNET_SCHEME_HTTPS;

    let mut headers = String::new();
    for (name, value) in request.headers {
        if value.contains(['\r', '\n', '\0']) {
            return Err(HttpError::Invalid);
        }
        if !value.is_ascii() {
            return Err(HttpError::NoConnection); // HttpClient only finds out while sending: the same outcome
        }
        headers += &format!("{name}: {value}\r\n");
    }
    if request.json.is_some() {
        headers += "Content-Type: application/json; charset=utf-8\r\n";
    }

    let (tell, events) = channel();
    let context = Arc::new(Context { tell, body: request.json.unwrap_or("").as_bytes().to_vec(), buffer: UnsafeCell::new([0; BUFFER]) });
    let open = || -> windows::core::Result<(Internet, Internet)> {
        unsafe {
            let connection = Internet::check(WinHttpConnect(session()?, &HSTRING::from(&host), parts.nPort, 0))?;
            let flags = if secure { WINHTTP_FLAG_SECURE } else { WINHTTP_OPEN_REQUEST_FLAGS(0) };
            let call = Internet::check(WinHttpOpenRequest(
                connection.0, &HSTRING::from(request.method), &HSTRING::from(&path), PCWSTR::null(), PCWSTR::null(), std::ptr::null(), flags,
            ))?;
            WinHttpSetOption(Some(call.0), WINHTTP_OPTION_DISABLE_FEATURE, Some(&(WINHTTP_DISABLE_REDIRECTS | WINHTTP_DISABLE_COOKIES).to_ne_bytes()))?;
            WinHttpSetTimeouts(call.0, 0, 0, 0, 0)?; // the deadline below is the only limit
            if let Some(proxy) = environment_proxy(secure, &host) {
                let mut name: Vec<u16> = proxy.encode_utf16().chain([0]).collect();
                let info = WINHTTP_PROXY_INFO {
                    dwAccessType: if proxy.is_empty() { WINHTTP_ACCESS_TYPE_NO_PROXY } else { WINHTTP_ACCESS_TYPE_NAMED_PROXY },
                    lpszProxy: if proxy.is_empty() { PWSTR::null() } else { PWSTR(name.as_mut_ptr()) },
                    lpszProxyBypass: PWSTR::null(),
                };
                WinHttpSetOption(Some(call.0), WINHTTP_OPTION_PROXY, Some(std::slice::from_raw_parts(&info as *const _ as *const u8, size_of_val(&info))))?;
            }
            // From here the request holds a reference to the context, given back when Windows says it has closed.
            let raw = Arc::into_raw(context.clone()) as usize;
            if let Err(e) = WinHttpSetOption(Some(call.0), WINHTTP_OPTION_CONTEXT_VALUE, Some(&raw.to_ne_bytes())) {
                drop(Arc::from_raw(raw as *const Context));
                return Err(e);
            }
            WinHttpSetStatusCallback(call.0, Some(on_status), WINHTTP_CALLBACK_FLAG_ALL_NOTIFICATIONS, 0);
            let body = (!context.body.is_empty()).then_some(context.body.as_ptr() as *const c_void);
            let headers: Vec<u16> = headers.encode_utf16().collect();
            let length = context.body.len() as u32;
            WinHttpSendRequest(call.0, (!headers.is_empty()).then_some(&headers[..]), body, length, length, raw)?;
            Ok((connection, call))
        }
    };
    let (_connection, call) = open().map_err(|_| HttpError::NoConnection)?;

    let wait = || next(&events, deadline, cancel);
    let started = |r: windows::core::Result<()>| r.map_err(|_| HttpError::NoConnection);
    wait()?; // sent
    started(unsafe { WinHttpReceiveResponse(call.0, std::ptr::null_mut()) })?;
    wait()?; // the headers are here
    let (mut status, mut size) = (0u32, 4u32);
    started(unsafe {
        WinHttpQueryHeaders(call.0, WINHTTP_QUERY_STATUS_CODE | WINHTTP_QUERY_FLAG_NUMBER, PCWSTR::null(), Some(&mut status as *mut _ as _), &mut size, std::ptr::null_mut())
    })?;
    let mut body = Vec::new();
    loop {
        started(unsafe { WinHttpReadData(call.0, context.buffer.get() as _, BUFFER as u32, std::ptr::null_mut()) })?;
        match wait()? {
            0 => break,
            n => body.extend_from_slice(unsafe { &(&*context.buffer.get())[..n] }),
        }
    }
    let body = body.strip_prefix(b"\xEF\xBB\xBF").unwrap_or(&body);
    Ok(Response { status, body: String::from_utf8_lossy(body).into_owned() })
}

const BUFFER: usize = 16 * 1024;

/// What Windows reads and writes while a request runs; it outlives a request that is given up.
struct Context {
    tell: Sender<Result<usize, ()>>,
    body: Vec<u8>,
    buffer: UnsafeCell<[u8; BUFFER]>,
}

// The callback only uses the sender. The request thread reads the buffer after receiving
// READ_COMPLETE, and Windows owns its write access until that notification.
unsafe impl Sync for Context {}

unsafe extern "system" fn on_status(_: *mut c_void, context: usize, status: u32, _: *mut c_void, length: u32) {
    let context = context as *const Context;
    if context.is_null() {
        return;
    }
    let event = match status {
        WINHTTP_CALLBACK_STATUS_HANDLE_CLOSING => return drop(Arc::from_raw(context)),
        WINHTTP_CALLBACK_STATUS_SENDREQUEST_COMPLETE | WINHTTP_CALLBACK_STATUS_HEADERS_AVAILABLE => Ok(0),
        WINHTTP_CALLBACK_STATUS_READ_COMPLETE => Ok(length as usize),
        WINHTTP_CALLBACK_STATUS_REQUEST_ERROR => Err(()),
        _ => return,
    };
    let _ = (*context).tell.send(event);
}

/// The next step's outcome, or why to give up. Looks for a cancel every 50 ms, only while a request runs.
fn next(events: &Receiver<Result<usize, ()>>, deadline: Instant, cancel: &CancelToken) -> Result<usize, HttpError> {
    loop {
        if cancel.is_cancelled() {
            return Err(HttpError::Cancelled);
        }
        let left = deadline.saturating_duration_since(Instant::now());
        match events.recv_timeout(left.min(Duration::from_millis(50))) {
            Ok(event) => return event.map_err(|_| HttpError::NoConnection),
            Err(RecvTimeoutError::Timeout) if left.is_zero() => return Err(HttpError::Timeout),
            Err(RecvTimeoutError::Timeout) => {}
            Err(RecvTimeoutError::Disconnected) => return Err(HttpError::NoConnection),
        }
    }
}

struct Internet(*mut c_void);

impl Internet {
    fn check(handle: *mut c_void) -> windows::core::Result<Internet> {
        if handle.is_null() { Err(windows::core::Error::from_thread()) } else { Ok(Internet(handle)) }
    }
}

impl Drop for Internet {
    fn drop(&mut self) {
        unsafe {
            let _ = WinHttpCloseHandle(self.0);
        }
    }
}

/// Made on first use and kept, so checking again reuses the connection. Uses the user's proxy
/// settings (also automatic ones), like HttpClient.
fn session() -> windows::core::Result<*mut c_void> {
    static SESSION: OnceLock<usize> = OnceLock::new();
    let session = *SESSION.get_or_init(|| unsafe {
        WinHttpOpen(PCWSTR::null(), WINHTTP_ACCESS_TYPE_AUTOMATIC_PROXY, PCWSTR::null(), PCWSTR::null(), WINHTTP_FLAG_ASYNC) as usize
    });
    if session == 0 { Err(windows::core::Error::empty()) } else { Ok(session as *mut c_void) }
}

/// .NET's environment variables, which come before Windows' settings: None when there are none,
/// "" for a direct connection, else "host:port".
fn environment_proxy(secure: bool, host: &str) -> Option<String> {
    let var = |name| std::env::var(name).ok().filter(|v| !v.is_empty());
    choose_proxy(secure, host, var("HTTP_PROXY"), var("HTTPS_PROXY"), var("ALL_PROXY"), var("NO_PROXY"))
}

/// shortcut: a user name and password in the variable are left out, add them when someone has such a proxy.
fn choose_proxy(secure: bool, host: &str, http: Option<String>, https: Option<String>, all: Option<String>, except: Option<String>) -> Option<String> {
    if http.is_none() && https.is_none() && all.is_none() {
        return None;
    }
    let host = host.to_ascii_lowercase();
    let direct = except.unwrap_or_default().split(',').map(|e| e.trim().to_ascii_lowercase()).any(|e| match e.strip_prefix('.') {
        Some(domain) => host == domain || host.ends_with(&e),
        None => host == e,
    });
    let proxy = if secure { https } else { http }.or(all).filter(|_| !direct).unwrap_or_default();
    let address = proxy.split_once("://").map_or(&proxy[..], |(_, rest)| rest);
    let address = address.rsplit('@').next().unwrap_or("").trim_end_matches('/');
    Some(if address.is_empty() || address.contains(':') { address.to_string() } else { format!("{address}:80") })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{Read, Write};
    use std::net::TcpListener;

    /// A server on this PC that takes one request, answers with `answer` after `delay`, and gives back what it got.
    fn serve(answer: &'static [u8], delay: Duration) -> (String, std::thread::JoinHandle<String>) {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!("http://{}/v1/chat?x=1", listener.local_addr().unwrap());
        let thread = std::thread::spawn(move || {
            let (mut stream, _) = listener.accept().unwrap();
            let mut got = Vec::new();
            let mut buffer = [0; 1024];
            loop {
                let n = stream.read(&mut buffer).unwrap();
                got.extend_from_slice(&buffer[..n]);
                let text = String::from_utf8_lossy(&got).into_owned();
                let Some((head, body)) = text.split_once("\r\n\r\n") else { continue };
                let length = head.lines().find_map(|l| l.to_ascii_lowercase().strip_prefix("content-length: ").map(|v| v.parse::<usize>().unwrap()));
                if body.len() >= length.unwrap_or(0) {
                    std::thread::sleep(delay);
                    let _ = stream.write_all(answer);
                    return text;
                }
            }
        });
        (url, thread)
    }

    const QUICK: Duration = Duration::from_secs(10);

    #[test]
    fn posts_json_with_the_key_in_a_header() {
        let (url, server) = serve(b"HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\n\r\n5\r\n{\"a\":\r\n7\r\n\"\xE1\xBB\x95\"} \r\n0\r\n\r\n", Duration::ZERO);
        let json = format!("{{\"text\":\"{}\"}}", "tiếng Việt ".repeat(3000));
        let request = Request { method: "POST", url: &url, headers: &[("Authorization", "Bearer secret-key")], json: Some(&json) };
        let response = send(&request, QUICK, &CancelToken::default()).unwrap();
        assert_eq!((response.status, response.body.as_str()), (200, "{\"a\":\"ổ\"} "));
        let got = server.join().unwrap();
        let (head, body) = got.split_once("\r\n\r\n").unwrap();
        assert!(head.starts_with("POST /v1/chat?x=1 HTTP/1.1\r\n"), "{head}");
        assert!(head.contains("Authorization: Bearer secret-key") && head.contains("Content-Type: application/json; charset=utf-8"));
        assert!(!head.contains("User-Agent") && !head.lines().next().unwrap().contains("secret"));
        assert_eq!(body, json);
    }

    #[test]
    fn any_status_is_an_answer_and_redirects_are_not_followed() {
        for (answer, status) in [
            (&b"HTTP/1.1 429 Too Many Requests\r\nContent-Length: 4\r\n\r\nslow"[..], 429),
            (b"HTTP/1.1 401 Unauthorized\r\nWWW-Authenticate: Basic\r\nContent-Length: 0\r\n\r\n", 401),
            (b"HTTP/1.1 302 Found\r\nLocation: http://127.0.0.1:1/\r\nContent-Length: 0\r\n\r\n", 302),
        ] {
            let (url, server) = serve(answer, Duration::ZERO);
            let request = Request { method: "GET", url: &url, headers: &[("x-goog-api-key", "k")], json: None };
            assert_eq!(send(&request, QUICK, &CancelToken::default()).unwrap().status, status);
            assert!(server.join().unwrap().contains("x-goog-api-key: k\r\n"));
        }
    }

    #[test]
    fn gives_up_in_time_and_when_told() {
        let get = |url: &str, timeout, cancel: &CancelToken| send(&Request { method: "GET", url, headers: &[], json: None }, timeout, cancel).map(|r| r.status);
        let slow = b"HTTP/1.1 200 OK\r\nContent-Length: 0\r\n\r\n";
        let (url, server) = serve(slow, Duration::from_millis(900));
        let started = Instant::now();
        assert_eq!(get(&url, Duration::from_millis(300), &CancelToken::default()), Err(HttpError::Timeout));
        assert!(started.elapsed() < Duration::from_millis(800));
        server.join().unwrap();

        let (url, server) = serve(slow, Duration::from_millis(900));
        let cancel = CancelToken::default();
        let token = cancel.clone();
        std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(200));
            token.cancel();
        });
        let started = Instant::now();
        assert_eq!(get(&url, QUICK, &cancel), Err(HttpError::Cancelled));
        assert!(started.elapsed() < Duration::from_millis(800));
        server.join().unwrap();

        // Nobody listens on a port that was just free.
        let free = TcpListener::bind("127.0.0.1:0").unwrap().local_addr().unwrap();
        assert_eq!(get(&format!("http://{free}/"), QUICK, &CancelToken::default()), Err(HttpError::NoConnection));
    }

    #[test]
    fn bad_keys_and_addresses() {
        let try_it = |url, key| send(&Request { method: "GET", url, headers: &[("x-goog-api-key", key)], json: None }, QUICK, &CancelToken::default()).unwrap_err();
        assert_eq!(try_it("http://127.0.0.1:1/", "a\r\nb"), HttpError::Invalid);
        assert_eq!(try_it("api.example.com/v1", "k"), HttpError::Invalid);
        assert_eq!(try_it("", "k"), HttpError::Invalid);
        assert_eq!(try_it("http://127.0.0.1:1/", "khóa"), HttpError::NoConnection);
    }

    #[test]
    fn proxies_from_the_environment() {
        let s = |v: &str| Some(v.to_string());
        assert_eq!(choose_proxy(true, "a.com", None, None, None, None), None);
        assert_eq!(choose_proxy(true, "a.com", None, s("http://p:8080/"), None, None), s("p:8080"));
        assert_eq!(choose_proxy(true, "a.com", s("p"), None, None, None), s(""));
        assert_eq!(choose_proxy(false, "a.com", s("p"), None, None, None), s("p:80"));
        assert_eq!(choose_proxy(true, "x.a.com", None, None, s("u:w@p:1"), s("b.com, .a.com")), s(""));
        assert_eq!(choose_proxy(true, "ba.com", None, None, s("u:w@p:1"), s(".a.com,a.com")), s("p:1"));
    }
}
