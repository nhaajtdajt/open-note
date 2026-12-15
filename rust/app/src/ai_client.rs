//! Core's web requests, made by the platform.

use opennote_core::{HttpClient, HttpError, HttpRequest, HttpResponse};
use opennote_platform::ai_http::{self, CancelToken};
use std::time::Duration;

/// AiCorrector.cs: no complete answer after this long is an error.
const TIMEOUT: Duration = Duration::from_secs(20);

/// Keep a clone of the token to stop what is being asked.
#[derive(Default, Clone)]
pub struct AiClient(pub CancelToken);

impl HttpClient for AiClient {
    fn send(&self, r: &HttpRequest) -> Result<HttpResponse, HttpError> {
        self.send_with_timeout(r, TIMEOUT)
    }
}

impl AiClient {
    /// Key validation uses the reference window's shorter, 15-second timeout.
    pub fn send_with_timeout(&self, r: &HttpRequest, timeout: Duration) -> Result<HttpResponse, HttpError> {
        let headers: Vec<(&str, &str)> = r.headers.iter().map(|(name, value)| (*name, value.as_str())).collect();
        let request = ai_http::Request { method: r.method, url: &r.url, headers: &headers, json: r.body.as_deref() };
        match ai_http::send(&request, timeout, &self.0) {
            Ok(answer) => Ok(HttpResponse { status: answer.status, body: answer.body }),
            Err(ai_http::HttpError::Invalid) => Err(HttpError::Invalid),
            Err(ai_http::HttpError::NoConnection) => Err(HttpError::NoConnection),
            Err(ai_http::HttpError::Timeout) => Err(HttpError::Timeout),
            Err(ai_http::HttpError::Cancelled) => Err(HttpError::Cancelled),
        }
    }
}
