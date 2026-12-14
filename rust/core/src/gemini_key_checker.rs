//! Reads keys pasted by the user and checks each one with a real (free) call to the Gemini API.

use crate::http::{HttpClient, HttpError, HttpRequest};
use crate::text::{byte_at, len16};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum KeyStatus {
    /// The key reached the Gemini API.
    Works,
    /// Valid, but its free quota is used up for now (it will work again later).
    QuotaUsedUp,
    /// Google says the key is wrong.
    Invalid,
    /// The key exists but isn't allowed to use the Gemini API (API disabled, restrictions...).
    NoAccess,
    /// No internet, or Google didn't answer in time.
    Offline,
    /// Google had a problem; the key may be fine.
    ServiceProblem,
}

#[derive(Debug, Clone, PartialEq)]
pub struct KeyCheckResult {
    pub key: String,
    pub status: KeyStatus,
}

impl KeyCheckResult {
    /// Keys worth keeping: everything except ones Google rejected.
    pub fn keep(&self) -> bool {
        !matches!(self.status, KeyStatus::Invalid | KeyStatus::NoAccess)
    }

    pub fn message(&self) -> &'static str {
        match self.status {
            KeyStatus::Works => "Works",
            KeyStatus::QuotaUsedUp => "Works, but its free quota is used up for now",
            KeyStatus::Invalid => "Not a valid key",
            KeyStatus::NoAccess => "Not allowed to use the Gemini API",
            KeyStatus::Offline => "Couldn't reach Google (no internet?)",
            KeyStatus::ServiceProblem => "Google had a problem; try again later",
        }
    }
}

const MODELS_URL: &str = "https://generativelanguage.googleapis.com/v1beta/models?pageSize=1";

/// The keys in pasted text: one per line (or separated by spaces/commas), quotes removed,
/// "NAME=key" lines (as in a .env file) reduced to the key, duplicates dropped.
pub fn parse_keys(text: &str) -> Vec<String> {
    let mut keys: Vec<String> = vec![];
    for raw in text.split(|c: char| c.is_whitespace() || matches!(c, ',' | ';')) {
        let token = raw.trim_matches(['"', '\'']);
        let token = token.split_once('=').map_or(token, |(_, key)| key.trim_matches(['"', '\'']));
        if len16(token) >= 20 && keys.iter().all(|k| k != token) {
            keys.push(token.into());
        }
    }
    keys
}

/// Shows enough of a key to recognise it without displaying it in full.
pub fn mask(key: &str) -> String {
    let length = len16(key);
    if length <= 12 {
        "••••••".into()
    } else {
        format!("{}…{}", &key[..byte_at(key, 6)], &key[byte_at(key, length - 4)..])
    }
}

/// Asks the Gemini API to list one model. It proves the key works without using any of its
/// generation quota. Waits for the answer; None when the user gave up.
pub fn check(key: &str, client: &dyn HttpClient) -> Option<KeyCheckResult> {
    let request = HttpRequest { method: "GET", url: MODELS_URL.into(), headers: vec![("x-goog-api-key", key.into())], body: None };
    let status = match client.send(&request) {
        Ok(response) => match response.status {
            200 => KeyStatus::Works,
            429 => KeyStatus::QuotaUsedUp,
            400 | 401 => KeyStatus::Invalid,
            403 => KeyStatus::NoAccess,
            _ => KeyStatus::ServiceProblem,
        },
        Err(HttpError::Cancelled) => return None,
        Err(HttpError::Invalid | HttpError::NoConnection | HttpError::Timeout) => KeyStatus::Offline,
    };
    Some(KeyCheckResult { key: key.into(), status })
}

/// Checks all keys at the same time (a small wait for the user, not one per key).
pub fn check_all(keys: &[String], client: &dyn HttpClient) -> Option<Vec<KeyCheckResult>> {
    std::thread::scope(|scope| {
        let checks: Vec<_> = keys.iter().map(|key| scope.spawn(move || check(key, client))).collect();
        checks.into_iter().map(|c| c.join().expect("key check")).collect()
    })
}
