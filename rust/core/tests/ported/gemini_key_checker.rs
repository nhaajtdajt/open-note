use crate::facade::FakeWeb;
use opennote_core::gemini_key_checker::*;
use opennote_core::{HttpError, HttpRequest, HttpResponse};
use std::sync::Mutex;

const K1: &str = "AIzaSyA-1111111111111111111111111111111";
const K2: &str = "AQ.Ab8RN6-2222222222222222222222222222222";

fn answering(status: impl Fn(&str) -> u32 + Sync) -> FakeWeb<impl Fn(&HttpRequest) -> Result<HttpResponse, HttpError> + Sync> {
    FakeWeb(Mutex::default(), move |r: &HttpRequest| Ok(HttpResponse { status: status(&r.headers[0].1), body: String::new() }))
}

#[test]
fn parse_keys_accepts_lines_commas_env_lines_and_quotes_and_drops_duplicates() {
    assert_eq!(parse_keys(&format!("{K1}\r\nGEMINI_API_KEY_2={K2}\r\n\"{K1}\",  short")), [K1, K2]);
    assert!(parse_keys("   \r\n ").is_empty());
}

#[test]
fn mask_shows_only_the_ends() {
    assert_eq!(mask(K1), "AIzaSy…1111");
    assert!(!mask(K1).contains("1111111111"));
}

#[test]
fn status_codes_map_to_what_the_user_sees() {
    for (code, expected, kept) in [
        (200, KeyStatus::Works, true),
        (429, KeyStatus::QuotaUsedUp, true),
        (400, KeyStatus::Invalid, false),
        (401, KeyStatus::Invalid, false),
        (403, KeyStatus::NoAccess, false),
        (503, KeyStatus::ServiceProblem, true),
    ] {
        let result = check(K1, &answering(|_| code)).unwrap();
        assert_eq!((result.status, result.keep()), (expected, kept), "{code}");
    }
}

#[test]
fn no_internet_is_reported_and_the_key_is_kept() {
    let result = check(K1, &FakeWeb(Mutex::default(), |_: &HttpRequest| Err(HttpError::NoConnection))).unwrap();
    assert_eq!(result.status, KeyStatus::Offline);
    assert!(result.keep());
}

#[test]
fn check_all_checks_every_key_with_a_free_models_call() {
    let web = answering(|key| if key == K2 { 400 } else { 200 });
    let results = check_all(&[K1.into(), K2.into()], &web).unwrap();
    assert_eq!(results.iter().map(|r| r.status).collect::<Vec<_>>(), [KeyStatus::Works, KeyStatus::Invalid]);
    // listing models costs no generation quota
    assert!(web.0.lock().unwrap().iter().all(|r| r.method == "GET" && r.url.contains("/models?pageSize=1")));
}
