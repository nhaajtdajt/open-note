use opennote_core::ai_corrector::build_instructions;
use opennote_core::{language_hint, AppSettings, Language};

fn l(code: &str) -> &'static Language {
    Language::find(code).unwrap()
}

#[test]
fn seven_languages_each_with_its_own_code() {
    let codes: Vec<&str> = Language::all().iter().map(|l| l.code).collect();
    assert_eq!(codes, ["en", "vi", "zh", "es", "ja", "ko", "fr"]);
    assert_eq!(Language::find("de"), None);
}

#[test]
fn your_language_is_guessed_from_windows() {
    for (display, format, expected) in [
        ("vi", "en", "vi"), // Windows in Vietnamese
        ("en", "vi", "vi"), // English Windows, Vietnamese region (dates, numbers)
        ("ja", "en", "ja"),
        ("en", "en", "en"),
        ("de", "de", "en"), // not one of the seven
    ] {
        assert_eq!(Language::guess(display, format).code, expected);
    }
}

#[test]
fn settings_default_to_learning_english() {
    let mut s = AppSettings::default();
    assert_eq!(s.learning().code, "en");
    assert_eq!(s.native_language, "");
    s.native_language = "ko".into();
    assert_eq!(s.native().code, "ko");
}

#[test]
fn text_is_matched_to_one_of_your_languages() {
    for (native, learning, text, expected) in [
        // Vietnamese learning English: Vietnamese text is yours, the rest is English
        ("vi", "en", "Hôm nay tôi đi học", "vi"),
        ("vi", "en", "i has finish the report", "en"),
        // English learning Vietnamese: the other way round
        ("en", "vi", "Hôm nay tôi đi học", "vi"),
        ("en", "vi", "today I went to school", "en"),
        // scripts
        ("ja", "en", "今日は学校に行きました", "ja"),
        ("zh", "en", "我今天去学校", "zh"),
        ("zh", "ja", "今日は学校に行きました", "ja"),
        ("ko", "en", "오늘 학교에 갔어요", "ko"),
        ("ko", "en", "I went to school", "en"),
        // two languages that look alike: counted as the one being learned
        ("es", "fr", "hoy fui a la escuela", "fr"),
        // same language for both
        ("en", "en", "anything", "en"),
    ] {
        assert_eq!(language_hint::guess(text, l(native), l(learning)).code, expected, "{text}");
    }
}

#[test]
fn instructions_vietnamese_learning_english_are_the_same_as_before() {
    let text = build_instructions(l("vi"), l("en"));
    assert!(text.starts_with("You help a Vietnamese-speaking user with short text from their sticky notes. It is usually English they are learning, or Vietnamese they want in English."));
    assert!(text.contains(
        "- mode: \"translate\" if the text is only Vietnamese (there is no English sentence in it to check), otherwise \"check\"."
    ));
    assert!(text.contains("\"Nếu nghĩa tiếng Việt là '…' thì nên viết '…'. Còn câu bạn viết nghĩa là '…'.\""));
    assert!(!text.replace("JSON object", "").contains('{')); // every placeholder filled
}

#[test]
fn instructions_other_pairs_name_both_languages() {
    let text = build_instructions(l("ja"), l("ko"));
    for part in ["Japanese-speaking", "translated literally into Japanese", "a native Korean speaker", "say it in Japanese, in this form"] {
        assert!(text.contains(part), "{part}");
    }
    assert!(build_instructions(l("en"), l("en")).contains("- mode: always \"check\""));
}
