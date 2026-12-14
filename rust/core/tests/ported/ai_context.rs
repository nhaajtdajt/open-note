use opennote_core::ai_corrector::user_message;
use opennote_core::AiContext;

#[test]
fn title_and_the_words_before() {
    assert_eq!(
        AiContext::build("  IELTS Writing ", "Task 2:\r\nsome people   think that "),
        "Title: IELTS Writing\nJust before: Task 2: some people think that"
    );
}

#[test]
fn only_the_last_30_words_and_no_list_markers() {
    let words = |from: usize, to: usize| (from..=to).map(|i| format!("w{i}")).collect::<Vec<_>>().join(" ");
    let context = AiContext::build("", &(words(1, 40) + "\r\n☐ ☑ • \n"));
    assert_eq!(context, format!("Just before: … {}", words(11, 40)));
}

#[test]
fn nothing_known_no_context() {
    assert_eq!(AiContext::build("", ""), "");
    assert_eq!(AiContext::build("  ", "☐ \n"), "");
}

#[test]
fn message_puts_context_first_marked_as_context_only() {
    assert_eq!(user_message("i goes", ""), "i goes");
    let message = user_message("i goes", "Title: Lớp tiếng Anh");
    assert!(message.starts_with("CONTEXT (only to understand the topic; do not check, translate or repeat it):\nTitle: Lớp tiếng Anh"));
    assert!(message.ends_with("\n\nTEXT:\ni goes"));
}
