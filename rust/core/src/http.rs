//! What Core asks of the web; `platform` does the actual call.

#[derive(Debug, Clone, PartialEq)]
pub struct HttpRequest {
    /// "GET" or "POST".
    pub method: &'static str,
    pub url: String,
    pub headers: Vec<(&'static str, String)>,
    /// A JSON body, sent as "application/json; charset=utf-8".
    pub body: Option<String>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct HttpResponse {
    pub status: u32,
    pub body: String,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum HttpError {
    /// A key with a stray character or an address that isn't one: it was never sent.
    Invalid,
    /// The request couldn't be sent or the answer couldn't be read (`HttpRequestException`).
    NoConnection,
    /// No complete answer within the client's time limit.
    Timeout,
    /// The user gave up waiting.
    Cancelled,
}

/// Sends one request and waits for the answer; called on background threads, several at once.
pub trait HttpClient: Sync {
    fn send(&self, request: &HttpRequest) -> Result<HttpResponse, HttpError>;
}
