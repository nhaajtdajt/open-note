use crate::http::{HttpClient, HttpError, HttpRequest};
use crate::json::{Node, Writer};
use crate::language::Language;
use crate::sys::to_lower_invariant;
use crate::ui;
use std::collections::HashMap;
use std::fmt;
use std::sync::{Mutex, PoisonError};
use std::time::Duration;

/// How the AI judges the user's original text.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Verdict {
    /// The AI didn't say.
    #[default]
    Unknown,
    /// Correct and natural.
    Good,
    /// Understandable and grammatical, but not how a native speaker would say it.
    Unnatural,
    /// Spelling or grammar mistakes.
    Errors,
    /// Says something other than what was probably meant, or is confusing.
    WrongMeaning,
}

/// The AI's answer. For text in the language being learned (or mixed): two rewrites, what the user's own
/// sentence actually means (in their own language), what the natural version means, and a short verdict with a comment.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Correction {
    pub minimal: String,
    pub natural: String,
    pub changes: String,
    pub your_meaning: String,
    pub natural_meaning: String,
    pub verdict: Verdict,
    pub comment: String,
    pub translated: bool,
}

/// Why there is no correction.
#[derive(Debug, Clone, PartialEq)]
pub enum AiError {
    /// `AiException`: the message is for the user.
    Failed(String),
    /// The user gave up waiting: nothing to say.
    Cancelled,
}

impl fmt::Display for AiError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            AiError::Failed(message) => message,
            AiError::Cancelled => "cancelled",
        })
    }
}

impl std::error::Error for AiError {}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ApiStyle {
    Gemini,
    OpenAiChat,
}

/// One AI service the corrector can use.
#[derive(Debug, Clone, PartialEq)]
pub struct AiProvider {
    pub name: String,
    pub style: ApiStyle,
    pub base_url: String,
    pub keys: Vec<String>,
    pub models: Vec<String>,
}

impl AiProvider {
    pub const GEMINI_URL: &'static str = "https://generativelanguage.googleapis.com/v1beta/models/";
    pub const OPEN_CODE_URL: &'static str = "https://opencode.ai/zen/v1/";

    pub fn is_usable(&self) -> bool {
        !self.keys.is_empty() && !self.models.is_empty()
    }
}

// {N}: the user's own language, {L}: the language they're learning (Language::english_name).
// The fields and the two modes are the same for every pair of languages.
const INSTRUCTIONS_TEMPLATE: &str = r#"You help a {N}-speaking user with short text from their sticky notes. It is usually {L} they are learning, or {N} they want in {L}.
Answer with a JSON object with exactly these string fields:
{MODE}

If mode is "translate" (do NOT check the {N}; translate it into {L}):
- minimal: a faithful {L} translation that stays close to the {N} wording.
- natural: how a native {L} speaker would naturally say the same thing (idiomatic, same tone and meaning).
- yourMeaning: empty string.
- naturalMeaning: the {N} meaning of "natural", so the user can confirm it says what they meant.
- verdict: empty string.
- comment: 1 or 2 short {N} sentences on useful translation choices (nuance, formality, a word with several meanings). Empty string if there is nothing worth saying.
- changes: empty string.

If mode is "check":
- minimal: the text with only spelling, grammar, accents/diacritics, punctuation and clearly wrong word choices fixed, as close to the original wording as possible. If nothing is wrong, the input unchanged.
- natural: the same meaning and tone, rewritten the way a native speaker would say it. Do not add facts or change the meaning.
- yourMeaning: what the user's ORIGINAL text really says, translated literally into {N}, so they can see what their sentence means. If the original is {N}, restate it in simple {N}.
- naturalMeaning: the {N} meaning of "natural".
- verdict: exactly one of "good" (correct and natural), "unnatural" (understandable and grammatical, but a native speaker would not say it this way), "errors" (spelling or grammar mistakes), "wrong_meaning" (it says something different from what the user most likely meant, or is confusing).
- comment: 1 to 3 short {N} sentences judging the original text: is it right or wrong, is it natural, and why. If the note holds a {N} sentence together with a {L} version of it, treat the {N} as the meaning the user wants, and say whether the {L} really expresses it. If the meanings differ, {FORM}
- changes: one short {N} sentence on what was fixed (or that it was already correct).

Rules:
- In "check" mode keep the language of the input in minimal and natural ({L} stays {L}, mixed stays mixed).
- Keep line breaks, and keep list markers (☐ ☑ •) at the start of lines.
- Keep names, numbers, links and code exactly as written.
- The message may start with CONTEXT (the note's title and the words written just before) and then give TEXT. Use the context only to understand the topic, what the user means and which words fit; check or translate only TEXT, and never put the context in your answer. "Only {N}" above is about TEXT.
- Output only the JSON object, with no other text."#;

/// The instructions for a user whose language is `native`, learning `learning`.
pub fn build_instructions(native: &Language, learning: &Language) -> String {
    let mode = if native == learning {
        "- mode: always \"check\" (the user writes in the language they are learning)."
    } else {
        "- mode: \"translate\" if the text is only {N} (there is no {L} sentence in it to check), otherwise \"check\"."
    };
    let form = if native.code == "vi" {
        "say it in this form: \"Nếu nghĩa tiếng Việt là '…' thì nên viết '…'. Còn câu bạn viết nghĩa là '…'.\""
    } else {
        "say it in {N}, in this form: \"If you mean '…', write '…'. What you wrote means '…'.\""
    };
    INSTRUCTIONS_TEMPLATE
        .replace('\n', "\r\n") // the C# source's own line ends
        .replace("{MODE}", mode)
        .replace("{FORM}", form)
        .replace("{N}", native.english_name)
        .replace("{L}", learning.english_name)
}

/// The text to work on, with the note's context in front of it when there is any.
pub fn user_message(text: &str, context: &str) -> String {
    if context.trim().is_empty() {
        return text.into();
    }
    format!("CONTEXT (only to understand the topic; do not check, translate or repeat it):\n{context}\n\nTEXT:\n{text}")
}

/// Asks AI services to check a piece of text. Providers are tried in order; inside a provider
/// the keys are used round-robin (spreading free quota), a key that is out of quota or rejected
/// is skipped for that request, and an overloaded model falls back to the next model.
#[derive(Debug)]
pub struct AiCorrector {
    instructions: String,
    providers: Vec<AiProvider>,
    next_key: Mutex<HashMap<String, usize>>,
}

impl AiCorrector {
    /// The time limit for a request. 20 s: a model that is up answers within a few seconds; one that hangs
    /// is given up on soon enough to try the next model while you're still waiting.
    pub const TIMEOUT: Duration = Duration::from_secs(20);

    /// `native`: the user's own language; `learning`: the language they're learning.
    pub fn new(providers: impl IntoIterator<Item = AiProvider>, native: &Language, learning: &Language) -> Self {
        let trimmed = |list: Vec<String>| list.iter().map(|s| s.trim()).filter(|s| !s.is_empty()).map(str::to_owned).collect();
        AiCorrector {
            instructions: build_instructions(native, learning),
            providers: providers
                .into_iter()
                .map(|p| AiProvider { keys: trimmed(p.keys), models: trimmed(p.models), ..p })
                .filter(AiProvider::is_usable)
                .collect(),
            next_key: Mutex::default(),
        }
    }

    pub fn is_configured(&self) -> bool {
        !self.providers.is_empty()
    }

    /// Waits for the answer: call it on a background thread.
    /// `context`: the note's title and the words before `text` (see `AiContext`), read for meaning only.
    pub fn correct(&self, client: &dyn HttpClient, text: &str, context: &str) -> Result<Correction, AiError> {
        let text = user_message(text, context);
        if !self.is_configured() {
            return Err(AiError::Failed(ui::t("No AI key yet. Press Ctrl+Alt+K to add a free Gemini API key.").into()));
        }

        let mut failures = vec![];
        for provider in &self.providers {
            let name = &provider.name;
            for model in &provider.models {
                for _ in &provider.keys {
                    let key = self.next_key(provider);
                    let answer = match build_request(provider, model, &provider.keys[key], &self.instructions, &text) {
                        Some(request) => client.send(&request),
                        None => Err(HttpError::Invalid),
                    };
                    match answer {
                        Err(HttpError::Cancelled) => return Err(AiError::Cancelled),
                        Err(HttpError::Invalid) => {
                            // A key with a stray character or an address without https://. The key is never shown or logged.
                            failures.push(format!("{name} key {}: the key or address in settings.json isn't valid", key + 1));
                            continue;
                        }
                        Err(HttpError::NoConnection) => failures.push(format!("{name} {model}: no connection")),
                        Err(HttpError::Timeout) => failures.push(format!("{name} {model}: timeout")),
                        Ok(response) if (200..300).contains(&response.status) => match parse(provider.style, &response.body) {
                            Ok(correction) => return Ok(correction),
                            Err(message) => failures.push(format!("{name} {model}: {message}")), // an unreadable answer
                        },
                        Ok(response) => {
                            failures.push(format!("{name} {model} key {}: {}", key + 1, response.status));
                            if matches!(response.status, 429 | 401 | 403) {
                                continue; // this key is out of quota or rejected: try the next key
                            }
                        }
                    }
                    break; // overloaded, unknown model, unreadable: try the next model
                }
            }
        }
        Err(AiError::Failed(explain(&failures)))
    }

    /// Two notes can be checking at once, on their own threads.
    fn next_key(&self, provider: &AiProvider) -> usize {
        let mut next = self.next_key.lock().unwrap_or_else(PoisonError::into_inner);
        let n = next.entry(provider.name.clone()).or_default();
        *n += 1;
        (*n - 1) % provider.keys.len()
    }
}

/// None when the key can't be sent in a header.
fn build_request(provider: &AiProvider, model: &str, key: &str, instructions: &str, text: &str) -> Option<HttpRequest> {
    if key.contains(['\r', '\n', '\0']) {
        return None;
    }
    let mut w = Writer::compact();
    let part = |w: &mut Writer, text: &str| w.array(|w| w.object(|w| w.name("text").string(text)));
    if provider.style == ApiStyle::OpenAiChat {
        w.object(|w| {
            w.name("model").string(model);
            w.name("temperature").number(0.2);
            w.name("max_tokens").number(3000.0);
            w.name("messages").array(|w| {
                for (role, content) in [("system", instructions), ("user", text)] {
                    w.object(|w| {
                        w.name("role").string(role);
                        w.name("content").string(content);
                    });
                }
            });
        });
        if key.contains(',') || key.matches('"').count() % 2 == 1 {
            return None; // .NET would take it for more than one value
        }
        return Some(HttpRequest {
            method: "POST",
            url: format!("{}/chat/completions", provider.base_url.trim_end_matches('/')),
            headers: vec![("Authorization", format!("Bearer {key}"))],
            body: String::from_utf8(w.out).ok(),
        });
    }

    w.object(|w| {
        w.name("systemInstruction").object(|w| part(w.name("parts"), instructions));
        w.name("contents").array(|w| {
            w.object(|w| {
                w.name("role").string("user");
                part(w.name("parts"), text);
            });
        });
        w.name("generationConfig").object(|w| {
            w.name("temperature").number(0.2);
            w.name("responseMimeType").string("application/json");
            w.name("responseSchema").object(|w| {
                w.name("type").string("OBJECT");
                w.name("properties").object(|w| {
                    for field in ["mode", "minimal", "natural", "yourMeaning", "naturalMeaning", "verdict", "comment", "changes"] {
                        w.name(field).object(|w| w.name("type").string("STRING"));
                    }
                });
                w.name("required").array(|w| ["minimal", "natural", "changes"].iter().for_each(|field| w.string(field)));
            });
        });
    });
    Some(HttpRequest {
        method: "POST",
        url: format!("{}{}:generateContent", provider.base_url, escape_data_string(model)),
        headers: vec![("x-goog-api-key", key.into())], // header, not URL, so keys never land in logs or proxies
        body: String::from_utf8(w.out).ok(),
    })
}

/// `Uri.EscapeDataString`.
fn escape_data_string(text: &str) -> String {
    let mut out = String::new();
    for b in text.bytes() {
        if b.is_ascii_alphanumeric() || matches!(b, b'-' | b'.' | b'_' | b'~') {
            out.push(b as char);
        } else {
            out += &format!("%{b:02X}");
        }
    }
    out
}

/// What the AI answered; the error says why it can't be used.
pub fn parse(style: ApiStyle, response_json: &str) -> Result<Correction, &'static str> {
    const UNREADABLE: &str = "unreadable answer";
    let read = || -> Result<Result<Correction, &'static str>, Odd> {
        let root = Node::parse(response_json).map_err(|_| Odd)?;
        let answer = if style == ApiStyle::Gemini { gemini_answer(&root)? } else { chat_answer(&root)? };
        if answer.trim().is_empty() {
            return Ok(Err("no answer for this text"));
        }
        let result = Node::parse(&extract_json_object(&answer)).map_err(|_| Odd)?;
        let field = |name: &str| Ok(result.get(name)?.as_str()?.unwrap_or("").trim().to_owned());
        let (minimal, natural) = (field("minimal")?, field("natural")?);
        if minimal.is_empty() && natural.is_empty() {
            return Ok(Err("no suggestion for this text"));
        }
        let or = |a: &String, b: &String| if a.is_empty() { b.clone() } else { a.clone() };
        Ok(Ok(Correction {
            minimal: or(&minimal, &natural),
            natural: or(&natural, &minimal),
            changes: field("changes")?,
            your_meaning: field("yourMeaning")?,
            natural_meaning: field("naturalMeaning")?,
            verdict: parse_verdict(&field("verdict")?),
            comment: field("comment")?,
            translated: field("mode")?.eq_ignore_ascii_case("translate"),
        }))
    };
    read().unwrap_or(Err(UNREADABLE))
}

/// The answer has another shape than expected (C#: JsonNode throws).
struct Odd;

impl Node {
    /// A property; Null when the object doesn't have it, or when this is Null itself (`node?["name"]`).
    fn get(&self, name: &str) -> Result<&Node, Odd> {
        match self {
            Node::Null => Ok(&Node::Null),
            Node::Object(items) => {
                // C#'s JsonObject refuses an object with the same name twice.
                let mut names: Vec<&str> = items.iter().map(|i| i.0.as_str()).collect();
                names.sort_unstable();
                if names.windows(2).any(|w| w[0] == w[1]) {
                    return Err(Odd);
                }
                Ok(items.iter().find(|i| i.0 == name).map_or(&Node::Null, |i| &i.1))
            }
            _ => Err(Odd),
        }
    }

    fn as_str(&self) -> Result<Option<&str>, Odd> {
        match self {
            Node::Null => Ok(None),
            Node::Str(Some(text)) => Ok(Some(text)),
            _ => Err(Odd),
        }
    }

    /// The first item of a list; Null when it is empty or this isn't a list.
    fn first(&self) -> &Node {
        match self {
            Node::Array(items) => items.first().unwrap_or(&Node::Null),
            _ => &Node::Null,
        }
    }
}

fn gemini_answer(root: &Node) -> Result<String, Odd> {
    // No candidates happens when Gemini blocks the text (safety filters) or returns nothing.
    let mut answer = String::new();
    if let Node::Array(parts) = root.get("candidates")?.first().get("content")?.get("parts")? {
        for part in parts {
            match part.get("thought")? {
                Node::Bool(true) => continue,
                Node::Bool(false) | Node::Null => answer += part.get("text")?.as_str()?.unwrap_or(""),
                _ => return Err(Odd),
            }
        }
    }
    Ok(answer)
}

fn chat_answer(root: &Node) -> Result<String, Odd> {
    Ok(root.get("choices")?.first().get("message")?.get("content")?.as_str()?.unwrap_or("").into())
}

/// Models without a strict JSON mode may wrap the object in a code fence or add a
/// <think> block; take the outermost {...}.
pub fn extract_json_object(answer: &str) -> String {
    let mut text = String::new();
    let mut rest = answer;
    while let Some((before, after)) = rest.split_once("<think>").and_then(|(b, a)| Some((b, a.split_once("</think>")?.1))) {
        text += before;
        rest = after;
    }
    text += rest;
    match (text.find('{'), text.rfind('}')) {
        (Some(start), Some(end)) if end > start => text[start..=end].into(),
        _ => text,
    }
}

pub fn parse_verdict(text: &str) -> Verdict {
    match to_lower_invariant(text.trim()).replace([' ', '-'], "_").as_str() {
        "good" | "correct" => Verdict::Good,
        "unnatural" => Verdict::Unnatural,
        "errors" | "error" => Verdict::Errors,
        "wrong_meaning" | "wrongmeaning" => Verdict::WrongMeaning,
        _ => Verdict::Unknown,
    }
}

fn explain(failures: &[String]) -> String {
    let all = |endings: &[&str]| failures.iter().all(|f| endings.iter().any(|e| f.ends_with(e)));
    let summary = if all(&["no connection"]) {
        "Couldn't reach the AI service. Check your internet connection."
    } else if all(&[": 429"]) {
        "All API keys are out of quota for now. Try again later."
    } else if all(&[": 401", ": 403"]) {
        "The AI service rejected the API keys. Check them in settings.json."
    } else {
        "The AI service is busy right now. Try again in a moment."
    };
    format!("{}\n({})", ui::t(summary), failures.join(", "))
}
