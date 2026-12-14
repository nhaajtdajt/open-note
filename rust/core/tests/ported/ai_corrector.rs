use crate::facade::{FakeWeb, Folder};
use opennote_core::ai_corrector::parse;
use opennote_core::*;
use std::sync::Mutex;

const SUCCESS_BODY: &str = r#"{"candidates":[{"content":{"parts":[{"text":"{\"minimal\":\"I went to school.\",\"natural\":\"I went to school.\",\"changes\":\"Sửa thì quá khứ.\"}"}]}}]}"#;

/// The key and the model a request to Gemini used.
fn call(request: &HttpRequest) -> (String, String) {
    let [("x-goog-api-key", key)] = &request.headers[..] else { panic!("{request:?}") };
    let model = request.url.rsplit('/').next().unwrap().split(':').next().unwrap();
    (key.clone(), model.into())
}

/// Fake Gemini: records which key/model each request used and answers from a script.
fn gemini(status: impl Fn(&str, &str) -> u32 + Sync) -> FakeWeb<impl Fn(&HttpRequest) -> Result<HttpResponse, HttpError> + Sync> {
    FakeWeb(Mutex::default(), move |request: &HttpRequest| {
        let (key, model) = call(request);
        let status = status(&key, &model);
        Ok(HttpResponse { status, body: if status == 200 { SUCCESS_BODY } else { r#"{"error":{"code":1}}"# }.into() })
    })
}

fn calls<F>(web: &FakeWeb<F>) -> Vec<(String, String)> {
    web.0.lock().unwrap().iter().map(call).collect()
}

fn keys<F>(web: &FakeWeb<F>) -> Vec<String> {
    calls(web).into_iter().map(|c| c.0).collect()
}

fn make(keys: &[&str], models: &[&str]) -> AiCorrector {
    let provider = AiProvider {
        name: "Gemini".into(),
        style: ApiStyle::Gemini,
        base_url: AiProvider::GEMINI_URL.into(),
        keys: keys.iter().map(|k| k.to_string()).collect(),
        models: models.iter().map(|m| m.to_string()).collect(),
    };
    AiCorrector::new([provider], Language::find("vi").unwrap(), Language::english())
}

const KEYS: [&str; 4] = ["k1", "k2", "k3", "k4"];

#[test]
fn rotates_keys_across_requests() {
    let (web, ai) = (gemini(|_, _| 200), make(&KEYS, &["main", "lite"]));
    for _ in 0..5 {
        ai.correct(&web, "i goed to school", "").unwrap();
    }
    assert_eq!(keys(&web), ["k1", "k2", "k3", "k4", "k1"]);
}

#[test]
fn out_of_quota_key_is_skipped() {
    let web = gemini(|key, _| if key == "k1" { 429 } else { 200 });
    let result = make(&KEYS, &["main", "lite"]).correct(&web, "i goed to school", "").unwrap();
    assert_eq!(result.minimal, "I went to school.");
    assert_eq!(result.changes, "Sửa thì quá khứ.");
    assert_eq!(keys(&web), ["k1", "k2"]);
}

#[test]
fn overloaded_model_falls_back_to_next_model() {
    let web = gemini(|_, model| if model == "main" { 503 } else { 200 });
    make(&KEYS, &["main", "lite"]).correct(&web, "text", "").unwrap();
    assert_eq!(calls(&web).into_iter().map(|c| c.1).collect::<Vec<_>>(), ["main", "lite"]);
}

#[test]
fn all_keys_out_of_quota_gives_a_clear_error() {
    let web = gemini(|_, _| 429);
    let error = make(&KEYS, &["main"]).correct(&web, "text", "").unwrap_err().to_string();
    assert!(error.starts_with("All API keys are out of quota"));
    assert_eq!(calls(&web).len(), 4); // each key tried once, no endless retry
}

#[test]
fn a_malformed_key_is_skipped_without_showing_it() {
    const BAD_KEY: &str = "bad\"kéy\nsecret";
    let web = gemini(|_, _| 200);
    make(&[BAD_KEY, "k2"], &["main"]).correct(&web, "text", "").unwrap(); // the good key still answers
    assert_eq!(keys(&web), ["k2"]);
    let error = make(&[BAD_KEY], &["main"]).correct(&web, "text", "").unwrap_err().to_string();
    assert!(!error.contains("secret"));
}

#[test]
fn no_keys_explains_how_to_add_them() {
    let error = make(&[], &["main"]).correct(&gemini(|_, _| 200), "text", "").unwrap_err().to_string();
    assert!(error.contains("Ctrl+Alt+K"));
}

#[test]
fn parse_skips_thought_parts_and_rejects_empty_answers() {
    let with_thought = r#"{"candidates":[{"content":{"parts":[{"text":"thinking...","thought":true},{"text":"{\"minimal\":\"a\",\"natural\":\"b\",\"changes\":\"c\"}"}]}}]}"#;
    let expected = Correction { minimal: "a".into(), natural: "b".into(), changes: "c".into(), ..Default::default() };
    assert_eq!(parse(ApiStyle::Gemini, with_thought), Ok(expected));
    assert!(parse(ApiStyle::Gemini, r#"{"candidates":[]}"#).is_err());
    assert!(parse(ApiStyle::Gemini, "not json").is_err());
}

#[test]
fn settings_read_keys_and_models() {
    let dir = Folder::new();
    std::fs::write(AppSettings::path_in(&dir.0), r#"{ "geminiApiKeys": ["a", "b"] }"#).unwrap();
    let (s, error) = AppSettings::load(&dir.0);
    assert_eq!(error, None);
    assert_eq!(s.effective_gemini_keys(), ["a", "b"]);
    assert_eq!(s.gemini_models, AppSettings::default().gemini_models);
    assert_eq!(s.gemini_models, ["gemini-flash-lite-latest", "gemini-flash-latest"]);
}

#[test]
fn settings_old_default_model_list_is_upgraded() {
    for (models, expected) in [
        // the old default list (Flash first, retired 2.5 models) is replaced...
        (
            r#"["gemini-flash-latest", "gemini-flash-lite-latest", "gemini-2.5-flash", "gemini-2.5-flash-lite"]"#,
            "gemini-flash-lite-latest,gemini-flash-latest",
        ),
        // ...a list someone chose is kept, even with an old model in it
        (r#"["gemini-2.5-flash", "gemini-flash-latest"]"#, "gemini-2.5-flash,gemini-flash-latest"),
    ] {
        let dir = Folder::new();
        std::fs::write(AppSettings::path_in(&dir.0), format!(r#"{{ "geminiModels": {models} }}"#)).unwrap();
        assert_eq!(AppSettings::load(&dir.0).0.gemini_models.join(","), expected);
    }
}

/// Not in the C# tests (there: a CancellationToken): giving up ends it, without trying the next model.
#[test]
fn cancelling_stops_at_once() {
    let web = FakeWeb(Mutex::default(), |_: &HttpRequest| Err(HttpError::Cancelled));
    assert_eq!(make(&KEYS, &["main", "lite"]).correct(&web, "text", ""), Err(AiError::Cancelled));
    assert_eq!(calls(&web).len(), 1);
}
