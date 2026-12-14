use crate::facade::{FakeWeb, Folder};
use opennote_core::ai_corrector::{parse, parse_verdict};
use opennote_core::*;
use std::sync::Mutex;

const ANSWER: &str = r#"{"minimal":"I went.","natural":"I went there.","yourMeaning":"Tôi đã đi.","naturalMeaning":"Tôi đã đến đó.","verdict":"unnatural","comment":"Hơi cụt.","changes":"Sửa thì."}"#;

/// A JSON string (the tests' own: only what these answers need).
fn quoted(text: &str) -> String {
    format!("\"{}\"", text.replace('\\', "\\\\").replace('"', "\\\"").replace('\n', "\\n"))
}

fn gemini_body() -> String {
    format!(r#"{{"candidates":[{{"content":{{"parts":[{{"text":{}}}]}}}}]}}"#, quoted(ANSWER))
}

fn chat_body(content: &str) -> String {
    format!(r#"{{"choices":[{{"message":{{"role":"assistant","content":{}}}}}]}}"#, quoted(content))
}

type Web<F> = FakeWeb<F>;

/// Answers per provider (by host) and records every call.
fn services(status: u32, content: &str) -> Web<impl Fn(&HttpRequest) -> Result<HttpResponse, HttpError> + Sync> {
    let content = chat_body(content);
    FakeWeb(Mutex::default(), move |request: &HttpRequest| {
        Ok(match request.url.starts_with("https://opencode.ai/") {
            true if status == 200 => HttpResponse { status, body: content.clone() },
            true => HttpResponse { status, body: "{}".into() },
            false => HttpResponse { status: 200, body: gemini_body() },
        })
    })
}

fn calls<F>(web: &Web<F>) -> Vec<&'static str> {
    web.0.lock().unwrap().iter().map(|r| if r.url.contains("opencode.ai") { "opencode" } else { "gemini" }).collect()
}

fn make(opencode_key: &str) -> AiCorrector {
    let provider = |name: &str, style, url: &str, key: &str, models: &[&str]| AiProvider {
        name: name.into(),
        style,
        base_url: url.into(),
        keys: Some(key.to_string()).filter(|k| !k.is_empty()).into_iter().collect(),
        models: models.iter().map(|m| m.to_string()).collect(),
    };
    AiCorrector::new(
        [
            provider("OpenCode", ApiStyle::OpenAiChat, AiProvider::OPEN_CODE_URL, opencode_key, &["big-pickle", "glm"]),
            provider("Gemini", ApiStyle::Gemini, AiProvider::GEMINI_URL, "g1", &["flash"]),
        ],
        Language::find("vi").unwrap(),
        Language::english(),
    )
}

#[test]
fn open_code_is_tried_first_with_bearer_key_and_full_analysis_is_read() {
    let web = services(200, ANSWER);
    let c = make("oc-key").correct(&web, "i go", "").unwrap();
    assert_eq!(calls(&web), ["opencode"]);
    let request = web.0.lock().unwrap()[0].clone();
    assert_eq!(request.headers, [("Authorization", "Bearer oc-key".to_string())]);
    assert!(request.body.unwrap().contains(r#""model":"big-pickle""#));
    let expected = Correction {
        minimal: "I went.".into(),
        natural: "I went there.".into(),
        changes: "Sửa thì.".into(),
        your_meaning: "Tôi đã đi.".into(),
        natural_meaning: "Tôi đã đến đó.".into(),
        verdict: Verdict::Unnatural,
        comment: "Hơi cụt.".into(),
        translated: false,
    };
    assert_eq!(c, expected);
}

#[test]
fn answer_wrapped_in_code_fence_or_think_block_is_still_read() {
    let fenced = format!("<think>hmm, let me see</think>\n```json\n{ANSWER}\n```");
    let c = make("oc-key").correct(&services(200, &fenced), "i go", "").unwrap();
    assert_eq!(c.minimal, "I went.");
    assert_eq!(c.verdict, Verdict::Unnatural);
}

#[test]
fn rejected_open_code_key_falls_back_to_gemini() {
    let web = services(403, "");
    let c = make("oc-key").correct(&web, "i go", "").unwrap();
    assert_eq!(c.minimal, "I went.");
    assert_eq!(calls(&web), ["opencode", "opencode", "gemini"]); // each OpenCode model once, then Gemini
}

#[test]
fn unreadable_open_code_answer_tries_next_model_then_gemini() {
    let web = services(200, "I'm sorry, I can't help with that.");
    make("oc-key").correct(&web, "i go", "").unwrap();
    assert_eq!(calls(&web), ["opencode", "opencode", "gemini"]);
}

#[test]
fn provider_without_a_key_is_skipped() {
    let web = services(200, ANSWER);
    make("").correct(&web, "i go", "").unwrap();
    assert_eq!(calls(&web), ["gemini"]);
}

#[test]
fn translate_mode_is_recognised() {
    let answer = r#"{"mode":"translate","minimal":"I am looking forward to it.","natural":"I can't wait.","yourMeaning":"","naturalMeaning":"Tôi rất mong chờ.","verdict":"","comment":"Dùng can't wait cho tự nhiên.","changes":""}"#;
    let c = parse(ApiStyle::OpenAiChat, &chat_body(answer)).unwrap();
    assert!(c.translated);
    assert_eq!(c.verdict, Verdict::Unknown);
    assert_eq!(c.natural, "I can't wait.");
    assert!(!parse(ApiStyle::OpenAiChat, &chat_body(ANSWER)).unwrap().translated);
}

#[test]
fn verdict_words_are_understood() {
    for (word, expected) in [
        ("good", Verdict::Good),
        ("Unnatural", Verdict::Unnatural),
        ("errors", Verdict::Errors),
        ("wrong meaning", Verdict::WrongMeaning),
        ("wrong_meaning", Verdict::WrongMeaning),
        ("???", Verdict::Unknown),
        ("", Verdict::Unknown),
    ] {
        assert_eq!(parse_verdict(word), expected, "{word}");
    }
}

#[test]
fn extra_service_from_settings_is_used_before_gemini() {
    let dir = Folder::new();
    let json = r#"{ "aiServices": [ { "name": "OpenRouter", "baseUrl": "https://openrouter.ai/api/v1", "apiKey": "or-key", "models": ["openrouter/free"] } ],
                    "geminiApiKeys": ["g1"] }"#;
    std::fs::write(AppSettings::path_in(&dir.0), json).unwrap();
    let (settings, error) = AppSettings::load(&dir.0);
    assert_eq!(error, None);
    let web = FakeWeb(Mutex::default(), |_: &HttpRequest| Ok(HttpResponse { status: 200, body: chat_body(ANSWER) }));
    let c = settings.create_ai_corrector().correct(&web, "i go", "").unwrap();
    assert_eq!(c.minimal, "I went.");
    let requests = web.0.lock().unwrap();
    let [request] = &requests[..] else { panic!("{requests:?}") };
    assert_eq!(request.url, "https://openrouter.ai/api/v1/chat/completions");
    assert_eq!(request.headers, [("Authorization", "Bearer or-key".to_string())]);
}

#[test]
fn settings_build_providers_from_keys_and_environment() {
    let s = AppSettings { open_code_api_key: "  k  ".into(), ..Default::default() };
    assert_eq!(s.effective_open_code_keys(), ["  k  "]);
    assert_eq!(s.open_code_models[0], "big-pickle");
    assert!(s.create_ai_corrector().is_configured());
    let has = |name: &str| std::env::var(name).is_ok();
    assert!(!AppSettings::default().create_ai_corrector().is_configured() || has("OPENCODE_API_KEY") || has("GEMINI_API_KEY"));
}
