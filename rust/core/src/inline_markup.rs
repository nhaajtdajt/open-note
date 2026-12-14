//! Bold and italic stored inside plain text, Markdown-style: **bold**, *italic*, ***both***.
//! Text color wraps them: {red}**bold red**{/}, and strikethrough wraps all: {s}{red}gone{/}{/s}. A literal
//! asterisk is written as \*, a literal tag as \{red}, and backslashes right before an asterisk or a tag
//! are doubled (so "path\" next to bold text survives); other backslashes, as in C:\Users, are stored as is.
//! Notes stay readable plain text on disk and in search.
//!
//! Every character that means something here is ASCII, so the text is scanned as UTF-8 bytes.

use crate::palette::TEXT_COLORS;
use std::borrow::Cow;

/// A run of text with its emphasis, its text color (a `TextColor::tag`, None for the note's own ink) and whether it is struck through.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct StyledSpan {
    pub text: String,
    pub bold: bool,
    pub italic: bool,
    pub color: Option<&'static str>,
    pub strike: bool,
}

const CLOSE_TAG: &[u8] = b"{/}";
const STRIKE_OPEN: &[u8] = b"{s}";
const STRIKE_CLOSE: &[u8] = b"{/s}";

fn has_markup(text: &str) -> bool {
    text.bytes().any(|b| matches!(b, b'*' | b'\\' | b'{'))
}

pub fn parse(text: &str) -> Vec<StyledSpan> {
    // Most lines have no markup at all: only \, * and { can start any.
    if !has_markup(text) {
        return if text.is_empty() { vec![] } else { vec![StyledSpan { text: text.into(), ..Default::default() }] };
    }
    let b = text.as_bytes();
    let mut spans = Spans { b, list: vec![], color: None, strike: false };
    let (mut from, mut i) = (0, 0);
    let mut no_close_left = false; // see `Spans::colors`
    while i < b.len() {
        if b[i] == b'\\' {
            i = skip_backslashes(b, i);
            continue;
        }
        if !no_close_left && is_at(b, i, STRIKE_OPEN) {
            let start = i + STRIKE_OPEN.len();
            let close = find_tag(b, start, b.len(), STRIKE_CLOSE);
            no_close_left = close.is_none();
            if let Some(close) = close.filter(|&c| c > start) {
                spans.colors(from, i);
                spans.strike = true;
                spans.colors(start, close);
                spans.strike = false;
                i = close + STRIKE_CLOSE.len();
                from = i;
                continue;
            }
        }
        i += 1;
    }
    spans.colors(from, b.len());
    spans.list
}

struct Spans<'a> {
    b: &'a [u8],
    list: Vec<StyledSpan>,
    color: Option<&'static str>,
    strike: bool,
}

impl Spans<'_> {
    /// Text colors, bold and italic in b[from..end].
    fn colors(&mut self, mut from: usize, end: usize) {
        let b = self.b;
        let mut i = from;
        // Once no "{/}" is left after some point, none is after any later point either: stop looking,
        // or text full of unclosed tags (a pasted or imported note) would take quadratic time.
        let mut no_close_left = false;
        while i < end {
            if b[i] == b'\\' {
                i = skip_backslashes(b, i);
                continue;
            }
            if let Some(tag) = if no_close_left { None } else { open_tag_at(b, i) } {
                let start = i + tag.len() + 2;
                let close = find_tag(b, start, end, CLOSE_TAG);
                no_close_left = close.is_none();
                if let Some(close) = close.filter(|&c| c > start) {
                    self.emphasis(from, i);
                    self.color = Some(tag);
                    self.emphasis(start, close);
                    self.color = None;
                    i = close + CLOSE_TAG.len();
                    from = i;
                    continue;
                }
            }
            i += 1;
        }
        self.emphasis(from, end);
    }

    /// Bold and italic in b[start..end], all in one color.
    fn emphasis(&mut self, start: usize, end: usize) {
        let b = self.b;
        let mut plain = vec![];
        let mut i = start;
        while i < end {
            if b[i] == b'\\' {
                i = decode_backslashes(b, i, &mut plain);
                continue;
            }
            if b[i] == b'*' {
                let run = b[i..end].iter().take(3).take_while(|&&c| c == b'*').count();
                let content = i + run;
                if let Some(close) =
                    if content < end && !starts_with_space(&b[content..]) { find_marker(b, content, end, run) } else { None }
                {
                    self.push(&mut plain, 0);
                    let mut inner = vec![];
                    let mut k = content;
                    while k < close {
                        if b[k] == b'\\' {
                            k = decode_backslashes(b, k, &mut inner);
                        } else {
                            inner.push(b[k]);
                            k += 1;
                        }
                    }
                    self.push(&mut inner, run);
                    i = close + run;
                    continue;
                }
            }
            plain.push(b[i]);
            i += 1;
        }
        self.push(&mut plain, 0);
    }

    /// Adds a span that had this many asterisks on each side, and empties `text`.
    fn push(&mut self, text: &mut Vec<u8>, asterisks: usize) {
        if text.is_empty() {
            return;
        }
        // Cut only at ASCII characters, so it is valid UTF-8.
        let text = String::from_utf8(std::mem::take(text)).unwrap_or_else(|e| String::from_utf8_lossy(e.as_bytes()).into_owned());
        self.list.push(StyledSpan { text, bold: asterisks >= 2, italic: asterisks % 2 == 1, color: self.color, strike: self.strike });
    }
}

pub fn write(spans: &[StyledSpan]) -> String {
    // Text pieces and marker pieces in order; escaping needs to see what follows each backslash.
    let mut pieces: Vec<(Cow<str>, bool)> = vec![];
    let mut color = None; // the color tag left open
    let mut strike = false; // the {s} left open
    let text_of = |tag: &[u8]| Cow::from(String::from_utf8_lossy(tag).into_owned());
    let merged = merge(spans);
    for span in &merged {
        if span.strike != strike {
            if color.take().is_some() {
                pieces.push((text_of(CLOSE_TAG), true));
            }
            pieces.push((text_of(if span.strike { STRIKE_OPEN } else { STRIKE_CLOSE }), true));
            strike = span.strike;
        }
        if span.color != color {
            if color.is_some() {
                pieces.push((text_of(CLOSE_TAG), true));
            }
            if let Some(c) = span.color {
                pieces.push((format!("{{{c}}}").into(), true));
            }
            color = span.color;
        }
        let marker = match (span.bold, span.italic) {
            (true, true) => "***",
            (true, false) => "**",
            (false, true) => "*",
            (false, false) => "",
        };
        let core = if marker.is_empty() { "" } else { span.text.trim() };
        if core.is_empty() {
            pieces.push((span.text.as_str().into(), false));
            continue;
        }
        // Keep surrounding spaces outside the markers ("** a**" would not read back as bold).
        let lead = span.text.len() - span.text.trim_start().len();
        pieces.push((span.text[..lead].into(), false));
        pieces.push((marker.into(), true));
        pieces.push((core.into(), false));
        pieces.push((marker.into(), true));
        pieces.push((span.text[lead + core.len()..].into(), false));
    }
    if color.is_some() {
        pieces.push((text_of(CLOSE_TAG), true));
    }
    if strike {
        pieces.push((text_of(STRIKE_CLOSE), true));
    }

    let mut out = String::new();
    let mut backslashes = 0; // literal backslashes not written yet
    for (text, is_marker) in &pieces {
        for (k, c) in text.char_indices() {
            if c == '\\' && !is_marker {
                backslashes += 1;
                continue;
            }
            let special = c == '*' || (c == '{' && is_tag_at(text.as_bytes(), k));
            out.extend(std::iter::repeat_n('\\', if special { backslashes * 2 } else { backslashes }));
            backslashes = 0;
            if special && !is_marker {
                out.push('\\');
            }
            out.push(c);
        }
    }
    out.extend(std::iter::repeat_n('\\', backslashes));
    out
}

/// Text written before strikethrough existed (notes.json version 1), where "{s}" and "{/s}" were
/// just typed characters: escapes them, so they stay that.
pub fn from_version_1(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut backslashes = 0;
    for (i, c) in text.char_indices() {
        if c == '{' && [STRIKE_OPEN, STRIKE_CLOSE].iter().any(|tag| is_at(text.as_bytes(), i, tag)) {
            out.extend(std::iter::repeat_n('\\', backslashes + 1));
        }
        backslashes = if c == '\\' { backslashes + 1 } else { 0 };
        out.push(c);
    }
    out
}

/// The text without any markers, for titles, previews and search.
pub fn strip(text: &str) -> Cow<'_, str> {
    if has_markup(text) {
        parse(text).into_iter().map(|s| s.text).collect::<String>().into()
    } else {
        text.into()
    }
}

fn merge(spans: &[StyledSpan]) -> Vec<StyledSpan> {
    let mut merged: Vec<StyledSpan> = vec![];
    for s in spans.iter().filter(|s| !s.text.is_empty()) {
        match merged.last_mut() {
            Some(c) if (c.bold, c.italic, c.color, c.strike) == (s.bold, s.italic, s.color, s.strike) => c.text += &s.text,
            _ => merged.push(s.clone()),
        }
    }
    merged
}

fn starts_with_space(b: &[u8]) -> bool {
    let end = b.len().min(4);
    let text = match std::str::from_utf8(&b[..end]) {
        Ok(text) => text,
        Err(e) => std::str::from_utf8(&b[..e.valid_up_to()]).unwrap_or(""),
    };
    text.starts_with(char::is_whitespace)
}

/// Which color tag ("{red}"…) starts at `i`.
fn open_tag_at(b: &[u8], i: usize) -> Option<&'static str> {
    let rest = b.get(i..)?.strip_prefix(b"{")?;
    TEXT_COLORS.iter().map(|c| c.tag).find(|tag| rest.strip_prefix(tag.as_bytes()).is_some_and(|r| r.first() == Some(&b'}')))
}

fn is_at(b: &[u8], i: usize, tag: &[u8]) -> bool {
    b.get(i..).is_some_and(|rest| rest.starts_with(tag))
}

fn is_tag_at(b: &[u8], i: usize) -> bool {
    open_tag_at(b, i).is_some() || [CLOSE_TAG, STRIKE_OPEN, STRIKE_CLOSE].iter().any(|tag| is_at(b, i, tag))
}

/// Next unescaped `tag` ("{/}" or "{/s}") that starts before `end`.
fn find_tag(b: &[u8], from: usize, end: usize, tag: &[u8]) -> Option<usize> {
    let mut i = from;
    while i < end {
        if b[i] == b'\\' {
            i = skip_backslashes(b, i);
        } else if is_at(b, i, tag) {
            return Some(i);
        } else {
            i += 1;
        }
    }
    None
}

/// Steps over a run of backslashes, and over the tag's "{" when they escape it.
fn skip_backslashes(b: &[u8], i: usize) -> usize {
    let run = backslash_run(b, i);
    if run % 2 == 1 && is_tag_at(b, i + run) {
        i + run + 1
    } else {
        i + run
    }
}

/// Next unescaped run of exactly `count` asterisks' worth of marker, after `from` and before `end`.
fn find_marker(b: &[u8], from: usize, end: usize, count: usize) -> Option<usize> {
    let mut i = from;
    while i + count <= end {
        if b[i] == b'\\' {
            let run = backslash_run(b, i);
            i += run;
            if run % 2 == 1 && i < end && b[i] == b'*' {
                i += 1; // an escaped asterisk is text, not a marker
            }
            continue;
        }
        if i > from && b[i..i + count].iter().all(|&c| c == b'*') {
            return Some(i);
        }
        i += 1;
    }
    None
}

/// Decodes the backslashes starting at `i` and returns where decoding goes
/// on. Before an asterisk or a color tag, pairs stand for one backslash and an odd one out
/// escapes it; elsewhere backslashes are literal.
fn decode_backslashes(b: &[u8], i: usize, into: &mut Vec<u8>) -> usize {
    let run = backslash_run(b, i);
    let next = i + run;
    if next >= b.len() || (b[next] != b'*' && !is_tag_at(b, next)) {
        into.resize(into.len() + run, b'\\');
        return next;
    }
    into.resize(into.len() + run / 2, b'\\');
    if run.is_multiple_of(2) {
        return next; // the asterisk or tag is a marker (or plain text if nothing closes it)
    }
    into.push(b[next]);
    next + 1
}

fn backslash_run(b: &[u8], i: usize) -> usize {
    b[i..].iter().take_while(|&&c| c == b'\\').count()
}
