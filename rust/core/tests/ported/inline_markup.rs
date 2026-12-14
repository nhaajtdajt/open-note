use opennote_core::inline_markup::*;
use opennote_core::language_hint::looks_vietnamese;
use opennote_core::{note_search, Note};
use std::time::{Duration, Instant};

fn span(text: &str, bold: bool, italic: bool, color: Option<&'static str>, strike: bool) -> StyledSpan {
    StyledSpan { text: text.into(), bold, italic, color, strike }
}
fn p(t: &str) -> StyledSpan {
    span(t, false, false, None, false)
}
fn b(t: &str) -> StyledSpan {
    span(t, true, false, None, false)
}
fn i(t: &str) -> StyledSpan {
    span(t, false, true, None, false)
}
fn bi(t: &str) -> StyledSpan {
    span(t, true, true, None, false)
}
fn colored(t: &str, color: &'static str) -> StyledSpan {
    span(t, false, false, Some(color), false)
}
fn struck(t: &str) -> StyledSpan {
    span(t, false, false, None, true)
}
fn texts<'a>(spans: impl IntoIterator<Item = &'a StyledSpan>) -> String {
    spans.into_iter().map(|s| s.text.as_str()).collect()
}

#[test]
fn parses_bold_italic_and_both() {
    assert_eq!(parse("a **bold** b *it* ***both***"), [p("a "), b("bold"), p(" b "), i("it"), p(" "), bi("both")]);
}

#[test]
fn leaves_lonely_asterisks_alone() {
    // "2 * 3 = 6": spaced asterisks are not emphasis
    for text in ["2 * 3 = 6", "* list item", "**unclosed", "a ** b"] {
        assert_eq!(strip(text), text);
        assert!(parse(text).iter().all(|s| !s.bold && !s.italic));
    }
}

#[test]
fn strikethrough_wraps_bold_italic_and_colors() {
    assert_eq!(parse("a {s}gone{/s} b"), [p("a "), struck("gone"), p(" b")]);
    let expected = [struck("x "), span("bold", true, false, None, true), struck(" "), span("red", false, false, Some("red"), true), p("!")];
    assert_eq!(parse("{s}x **bold** {red}red{/}{/s}!"), expected);
    assert_eq!(strip("a {s}gone{/s} b"), "a gone b");
    assert_eq!(parse("{s}open"), [p("{s}open")]); // nothing closes it: text
}

#[test]
fn strikethrough_round_trips_any_text() {
    for text in ["{s}typed by hand{/s}", r"ends in a backslash \", "a * b {/s} {red}"] {
        let spans =
            [p(&format!("before {text}")), struck(text), span(text, true, false, Some("blue"), true), p(text), colored(text, "red")];
        // Emphasis keeps its outer spaces outside the markers, so compare what is shown and how.
        let back = parse(&write(&spans));
        assert_eq!(texts(&back), texts(&spans));
        assert_eq!(texts(back.iter().filter(|s| s.strike)), texts(spans.iter().filter(|s| s.strike)));
    }
}

#[test]
fn from_version_1_keeps_old_tags_as_the_text_they_were() {
    for (old, shown) in [
        ("{s}template{/s}", "{s}template{/s}"),
        (r"C:\{s} \\{/s} **b**", r"C:\{s} \\{/s} b"),
        ("plain {red}r{/}", "plain r"),
    ] {
        let text = from_version_1(old);
        assert_eq!(strip(&text), shown);
        assert_eq!(write(&parse(&text)), text);
    }
}

#[test]
fn many_unclosed_color_tags_parse_quickly_as_plain_text() {
    // 100,000 "{red}" with no "{/}" (a crafted note file) used to take billions of steps.
    let text = "{red}".repeat(100_000);
    let started = Instant::now();
    let spans = parse(&text);
    assert!(started.elapsed() < Duration::from_secs(2), "took {:?}", started.elapsed());
    assert_eq!(texts(&spans), text);
    assert!(spans.iter().all(|s| s.color.is_none()));
    // A closed tag later on still colors as before.
    assert_eq!(parse("a {red}b{/}"), [p("a "), colored("b", "red")]);
    let started = Instant::now();
    assert_eq!(parse(&"{s}".repeat(100_000)).len(), 1);
    assert!(started.elapsed() < Duration::from_secs(2), "took {:?}", started.elapsed());
}

#[test]
fn write_round_trips_through_parse() {
    let spans = [p("Ghi "), b("chú"), p(" có "), i("nghiêng"), p(" và "), bi("cả hai"), p(" 2*3")];
    let text = write(&spans);
    assert_eq!(text, "Ghi **chú** có *nghiêng* và ***cả hai*** 2\\*3");
    assert_eq!(parse(&text), spans);
}

#[test]
fn backslashes_next_to_markers_and_asterisks_round_trip() {
    for spans in [
        vec![p("path\\"), b("x")],
        vec![b("x\\"), p(" y")],
        vec![p("a\\*b "), i("c\\\\")],
        vec![p("\\\\server\\share "), b("*star*")],
        vec![p("ends with \\")],
    ] {
        assert_eq!(parse(&write(&spans)), spans);
    }
}

#[test]
fn ordinary_backslashes_are_stored_as_typed() {
    assert_eq!(write(&[p(r"C:\Users\me and "), b("bold")]), r"C:\Users\me and **bold**");
    assert_eq!(strip(r"C:\Users\me"), r"C:\Users\me");
}

#[test]
fn write_merges_neighbours_and_keeps_spaces_outside_markers() {
    assert_eq!(write(&[p("say"), b(" hello"), b(" world "), p("now")]), "say **hello world** now");
}

#[test]
fn text_color_is_stored_as_tags_around_bold_and_italic() {
    let blue = span("blue", false, true, Some("blue"), false);
    let text = write(&[p("a "), colored("red", "red"), span(" bold", true, false, Some("red"), false), p(" "), blue.clone()]);
    assert_eq!(text, "a {red}red **bold**{/} {blue}*blue*{/}");
    // The space before "bold" moves outside the bold markers but stays red.
    assert_eq!(parse(&text), [p("a "), colored("red ", "red"), span("bold", true, false, Some("red"), false), p(" "), blue]);
    assert_eq!(strip(&text), "a red bold blue");
}

#[test]
fn text_color_unclosed_or_unknown_tags_stay_text() {
    for text in ["a {red} b", "set {x} and {/} and {pink}y{/}", r"C:\path\{x} and \{ }"] {
        assert_eq!(strip(text), text);
    }
}

#[test]
fn text_color_literal_tags_and_backslashes_round_trip() {
    for spans in [
        vec![p("type {red}x{/} to color")],
        vec![p("dir\\"), colored("x", "green")],
        vec![colored("end\\", "red"), p("after")],
        vec![colored("{/} inside", "purple")],
        vec![p(r"old \{ brace \\{red}")],
    ] {
        assert_eq!(parse(&write(&spans)), spans);
    }
}

#[test]
fn adjacent_styles_read_back_correctly() {
    for spans in [[b("a"), i("b")], [i("a"), b("b")]] {
        assert_eq!(parse(&write(&spans)), spans);
    }
}

#[test]
fn strip_removes_markers_for_titles_and_search() {
    let note = Note { text: "**Họp nhóm** lúc *7h*".into(), ..Default::default() };
    assert_eq!(note.title(), "Họp nhóm lúc 7h");
    assert!(note_search::matches(&note, "nhom luc 7h"));
}

#[test]
fn detects_vietnamese() {
    for (text, expected) in [
        ("xin chào các bạn", true),
        ("Đi học", true),
        ("I love the café", false),
        ("WS_EX_TOOLWINDOW, L\"MyWindowClass\"", false),
        ("résumé déjà", true), // two shared accents: treated as non-English, spell check stays off
    ] {
        assert_eq!(looks_vietnamese(text), expected, "{text}");
    }
}
