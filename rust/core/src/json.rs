//! Reads and writes JSON exactly as System.Text.Json does in the C# app: what is accepted, what is
//! refused and with which message (it is shown for a broken settings.json), the indentation with
//! CRLF, which characters are escaped, how numbers look. serde_json differs in each of these.

use crate::date_time::DateTime;
use crate::guid::Guid;
use crate::json_ranges::AS_IS;

/// .NET's `JsonException`, with its message.
#[derive(Debug, Clone, PartialEq)]
pub struct JsonError(pub String);

type Result<T> = std::result::Result<T, JsonError>;

const MAX_DEPTH: usize = 64;
const DEPTH_NOT_ZERO: &str =
    "Expected depth to be zero at the end of the JSON payload. There is an open JSON object or array that should be closed.";
const END_OF_STRING: &str = "Expected end of string, but instead reached end of data.";
const DIGIT_AT_END: &str = "Expected a digit ('0'-'9'), but instead reached end of data.";

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Token {
    /// Before the first token and after the last one.
    None,
    StartObject,
    EndObject,
    StartArray,
    EndArray,
    Name,
    Str,
    Num,
    True,
    False,
    Null,
}

enum Step {
    Name(String),
    Index(usize),
}

pub struct Reader<'a> {
    bytes: &'a [u8],
    at: usize,
    pub token: Token,
    /// The current name, string or number, as written (without the quotes).
    raw: &'a [u8],
    /// What is open: true for an object, false for an array.
    open: Vec<bool>,
    /// Comments and trailing commas are allowed.
    lenient: bool,
    path: Vec<Step>,
    /// Where a comment ended with a lone \r, which .NET counts as a new line there (and nowhere else).
    comment_returns: Vec<usize>,
    /// Properties of the current object that were null where C# has a string (see `String::read_property`).
    nulls: Vec<&'static str>,
}

impl<'a> Reader<'a> {
    pub fn new(bytes: &'a [u8], lenient: bool) -> Self {
        Reader { bytes, at: 0, token: Token::None, raw: &[], open: vec![], lenient, path: vec![], comment_returns: vec![], nulls: vec![] }
    }

    /// The error, with where it is: the path to the value and the line and byte of `at`.
    fn fail<T>(&self, at: usize, message: impl AsRef<str>) -> Result<T> {
        const QUOTED: [char; 18] =
            ['.', ' ', '\'', '/', '"', '[', ']', '(', ')', '\t', '\n', '\r', '\u{c}', '\u{8}', '\\', '\u{85}', '\u{2028}', '\u{2029}'];
        let line_ends = (0..at).filter(|i| self.bytes[*i] == b'\n' || self.comment_returns.contains(i));
        let (line, start) = line_ends.fold((0, 0), |(line, _), end| (line + 1, end + 1));
        let byte = at - start;
        let path: String = self
            .path
            .iter()
            .map(|step| match step {
                Step::Index(i) => format!("[{i}]"),
                Step::Name(n) if n.contains(QUOTED) => format!("['{n}']"),
                Step::Name(n) => format!(".{n}"),
            })
            .collect();
        Err(JsonError(format!("{} Path: ${path} | LineNumber: {line} | BytePositionInLine: {byte}.", message.as_ref())))
    }

    fn fail_at_byte<T>(&self, at: usize, message: &str) -> Result<T> {
        let b = self.bytes[at];
        let shown = if (0x20..0x7f).contains(&b) { (b as char).to_string() } else { format!("0x{b:02X}") };
        self.fail(at, format!("'{shown}' {message}"))
    }

    /// The value isn't what `V` is read from.
    pub fn wrong_type<T, V: Json>(&self) -> Result<T> {
        self.fail(self.at, format!("The JSON value could not be converted to {}.", V::type_name()))
    }

    fn peek(&self) -> Option<u8> {
        self.bytes.get(self.at).copied()
    }

    fn skip_space(&mut self) {
        while matches!(self.peek(), Some(b' ' | b'\t' | b'\n' | b'\r')) {
            self.at += 1;
        }
    }

    fn skip_space_and_comments(&mut self) -> Result<()> {
        loop {
            self.skip_space();
            if !self.lenient || self.peek() != Some(b'/') {
                return Ok(());
            }
            let rest = &self.bytes[self.at + 1..];
            match rest.first() {
                Some(b'/') => {
                    let len = rest.iter().position(|&b| b == b'\n' || b == b'\r').unwrap_or(rest.len());
                    if rest[..len].windows(3).any(|w| w == "\u{2028}".as_bytes() || w == "\u{2029}".as_bytes()) {
                        return self.fail(self.at, "Found invalid line or paragraph separator character while reading a comment.");
                    }
                    self.at += 1 + len;
                    if rest[len..].starts_with(b"\r") && !rest[len..].starts_with(b"\r\n") {
                        self.comment_returns.push(self.at);
                    }
                }
                Some(b'*') => match rest[1..].windows(2).position(|w| w == b"*/") {
                    Some(len) => self.at += len + 4,
                    None => return self.fail(self.at, "Expected end of comment, but instead reached end of data."),
                },
                _ => return self.fail_at_byte(self.at, "is an invalid start of a value."),
            }
        }
    }

    /// Moves to the next token; `Token::None` at the end of the text.
    pub fn read(&mut self) -> Result<Token> {
        self.token = self.next()?;
        Ok(self.token)
    }

    fn next(&mut self) -> Result<Token> {
        self.skip_space_and_comments()?;
        let Some(c) = self.peek() else {
            return match self.token {
                Token::None => self.fail(
                    self.at,
                    "The input does not contain any JSON tokens. Expected the input to start with a valid JSON token, when isFinalBlock is true.",
                ),
                _ if self.open.is_empty() => Ok(Token::None),
                _ => self.fail(self.at, DEPTH_NOT_ZERO),
            };
        };
        match self.token {
            Token::None | Token::Name => self.value(c),
            Token::StartObject if c == b'}' => self.close(c),
            Token::StartObject => self.name(c),
            Token::StartArray if c == b']' => self.close(c),
            Token::StartArray => self.value(c),
            _ if self.open.is_empty() => self.fail_at_byte(self.at, "is invalid after a single JSON value. Expected end of data."),
            _ if c == b',' => self.after_comma(),
            _ if c == b'}' || c == b']' => self.close(c),
            _ => self.fail_at_byte(self.at, "is invalid after a value. Expected either ',', '}', or ']'."),
        }
    }

    fn after_comma(&mut self) -> Result<Token> {
        const NOTHING_LEFT: &str = "Expected start of a property name or value, but instead reached end of data.";
        if self.at + 1 == self.bytes.len() {
            return self.fail(self.at, NOTHING_LEFT);
        }
        self.at += 1;
        self.skip_space_and_comments()?;
        let in_object = self.open.last() == Some(&true);
        match self.peek() {
            None => self.fail(self.at, NOTHING_LEFT),
            Some(c @ (b'}' | b']')) if in_object == (c == b'}') => {
                if self.lenient {
                    return self.close(c);
                }
                let kind = if in_object { "object" } else { "array" };
                self.fail(self.at, format!("The JSON {kind} contains a trailing comma at the end which is not supported in this mode. Change the reader options."))
            }
            Some(c) if in_object => self.name(c),
            Some(c) => self.value(c),
        }
    }

    fn close(&mut self, c: u8) -> Result<Token> {
        let object = c == b'}';
        if self.open.last() != Some(&object) {
            return self.fail_at_byte(self.at, "is invalid without a matching open.");
        }
        self.open.pop();
        self.at += 1;
        Ok(if object { Token::EndObject } else { Token::EndArray })
    }

    fn name(&mut self, c: u8) -> Result<Token> {
        if c != b'"' {
            return self.fail_at_byte(self.at, "is an invalid start of a property name. Expected a '\"'.");
        }
        self.string()?;
        self.skip_space();
        match self.peek() {
            Some(b':') => self.at += 1,
            Some(_) => return self.fail_at_byte(self.at, "is invalid after a property name. Expected a ':'."),
            None => return self.fail(self.at, "Expected a value, but instead reached end of data."),
        }
        Ok(Token::Name)
    }

    fn value(&mut self, c: u8) -> Result<Token> {
        match c {
            b'{' | b'[' => {
                let object = c == b'{';
                if self.open.len() == MAX_DEPTH {
                    let kind = if object { "object" } else { "array" };
                    return self.fail(
                        self.at,
                        format!("The maximum configured depth of {MAX_DEPTH} has been exceeded. Cannot read next JSON {kind}."),
                    );
                }
                self.open.push(object);
                self.at += 1;
                Ok(if object { Token::StartObject } else { Token::StartArray })
            }
            b'"' => self.string().map(|()| Token::Str),
            b'0'..=b'9' | b'-' => self.number().map(|()| Token::Num),
            b't' => self.literal("true", Token::True),
            b'f' => self.literal("false", Token::False),
            b'n' => self.literal("null", Token::Null),
            _ => self.fail_at_byte(self.at, "is an invalid start of a value."),
        }
    }

    fn literal(&mut self, word: &str, token: Token) -> Result<Token> {
        let rest = &self.bytes[self.at..];
        let same = rest.iter().zip(word.as_bytes()).take_while(|(a, b)| a == b).count();
        if same < word.len() {
            // The whole rest of the text is in the message: that is what .NET says.
            let rest = String::from_utf8_lossy(rest);
            return self.fail(self.at + same, format!("'{rest}' is an invalid JSON literal. Expected the literal '{word}'."));
        }
        self.at += same;
        Ok(token)
    }

    fn string(&mut self) -> Result<()> {
        let start = self.at + 1;
        let end = self.bytes.len();
        let mut i = start;
        loop {
            match self.bytes.get(i) {
                None => return self.fail(end, END_OF_STRING),
                Some(b'"') => break,
                Some(b'\\') => {
                    i += 1;
                    match self.bytes.get(i) {
                        None => return self.fail(end, END_OF_STRING),
                        Some(b'"' | b'\\' | b'/' | b'b' | b'f' | b'n' | b'r' | b't') => {}
                        Some(b'u') => {
                            for _ in 0..4 {
                                i += 1;
                                match self.bytes.get(i) {
                                    None => return self.fail(end, END_OF_STRING),
                                    Some(d) if d.is_ascii_hexdigit() => {}
                                    Some(_) => return self.fail_at_byte(
                                        i,
                                        "is not a hex digit following '\\u' within a JSON string. The string should be correctly escaped.",
                                    ),
                                }
                            }
                        }
                        Some(_) => {
                            return self.fail_at_byte(
                                i,
                                "is an invalid escapable character within a JSON string. The string should be correctly escaped.",
                            )
                        }
                    }
                }
                Some(0..=0x1f) => return self.fail_at_byte(i, "is invalid within a JSON string. The string should be correctly escaped."),
                Some(_) => {}
            }
            i += 1;
        }
        self.raw = &self.bytes[start..i];
        self.at = i + 1;
        Ok(())
    }

    fn number(&mut self) -> Result<()> {
        const NOT_A_DELIMITER: &str = "is an invalid end of a number. Expected a delimiter.";
        const AFTER_SIGN: &str = "is invalid within a number, immediately after a sign character ('+' or '-'). Expected a digit ('0'-'9').";
        let (b, start) = (self.bytes, self.at);
        let is_digit = |i: usize| b.get(i).is_some_and(u8::is_ascii_digit);
        let digits = |mut i: usize| {
            while is_digit(i) {
                i += 1;
            }
            i
        };
        let needs_digit = |i: usize, otherwise: &str| match b.get(i) {
            None => self.fail(i, DIGIT_AT_END),
            Some(_) if is_digit(i) => Ok(()),
            Some(_) => self.fail_at_byte(i, otherwise),
        };
        let ends = |i: usize| matches!(b.get(i), None | Some(b',' | b'}' | b']' | b' ' | b'\n' | b'\r' | b'\t' | b'/'));

        let mut i = start;
        if b[i] == b'-' {
            i += 1;
            needs_digit(i, AFTER_SIGN)?;
        }
        let zero = b[i] == b'0';
        i = if zero { i + 1 } else { digits(i) };
        if !ends(i) && !matches!(b[i], b'.' | b'e' | b'E') {
            if is_digit(i) {
                return self.fail(i, format!("Invalid leading zero before '{}'.", b[i] as char));
            }
            return self.fail_at_byte(i, NOT_A_DELIMITER);
        }
        if b.get(i) == Some(&b'.') {
            i += 1;
            needs_digit(i, "is invalid within a number, immediately after a decimal point ('.'). Expected a digit ('0'-'9').")?;
            i = digits(i);
            if !ends(i) && !matches!(b[i], b'e' | b'E') {
                return self.fail_at_byte(i, "is an invalid end of a number. Expected 'E' or 'e'.");
            }
        }
        if matches!(b.get(i), Some(b'e' | b'E')) {
            i += 1;
            if matches!(b.get(i), Some(b'+' | b'-')) {
                i += 1;
            }
            needs_digit(i, AFTER_SIGN)?;
            i = digits(i);
            if !ends(i) {
                return self.fail_at_byte(i, NOT_A_DELIMITER);
            }
        }
        if i == b.len() && !self.open.is_empty() {
            return self.fail(i, format!("'{}' {NOT_A_DELIMITER}", b[i - 1] as char));
        }
        self.raw = &b[start..i];
        self.at = i;
        Ok(())
    }

    /// The current name or string, decoded; None when it isn't valid Unicode (half an emoji, broken UTF-8).
    pub fn text(&self) -> Option<String> {
        let mut out = Vec::with_capacity(self.raw.len());
        let mut i = 0;
        while i < self.raw.len() {
            if self.raw[i] != b'\\' {
                out.push(self.raw[i]);
                i += 1;
                continue;
            }
            out.push(match self.raw[i + 1] {
                b'b' => 8,
                b'f' => 12,
                b'n' => b'\n',
                b'r' => b'\r',
                b't' => b'\t',
                b'u' => {
                    let unit = |at: usize| u16::from_str_radix(std::str::from_utf8(self.raw.get(at..at + 4)?).ok()?, 16).ok();
                    let mut units = vec![unit(i + 2)?];
                    if (0xD800..0xDC00).contains(&units[0]) && self.raw.get(i + 6..i + 8) == Some(b"\\u") {
                        units.push(unit(i + 8)?);
                    }
                    i += 6 * units.len();
                    out.extend(String::from_utf16(&units).ok()?.as_bytes());
                    continue;
                }
                c => c,
            });
            i += 2;
        }
        String::from_utf8(out).ok()
    }

    /// The current number, when it fits the type.
    fn parse_number<T: std::str::FromStr>(&self) -> Option<T> {
        (self.token == Token::Num).then(|| std::str::from_utf8(self.raw).ok()?.parse().ok()).flatten()
    }

    /// Steps over the current value, whatever it is.
    pub(crate) fn skip(&mut self) -> Result<()> {
        if matches!(self.token, Token::StartObject | Token::StartArray) {
            let depth = self.open.len();
            while self.open.len() >= depth {
                self.read()?;
            }
        }
        Ok(())
    }

    /// Reads the object the reader is at, calling `property` with the reader at each value; returns
    /// the names of the strings that were null.
    pub(crate) fn object<T: Json>(&mut self, mut property: impl FnMut(&mut Self, &str) -> Result<()>) -> Result<Vec<&'static str>> {
        if self.token != Token::StartObject {
            return self.wrong_type::<_, T>();
        }
        let outer = std::mem::take(&mut self.nulls);
        while self.read()? == Token::Name {
            let name = self.text().unwrap_or_default();
            self.path.push(Step::Name(name.clone()));
            self.read()?;
            property(self, &name)?;
            self.path.pop();
        }
        Ok(std::mem::replace(&mut self.nulls, outer))
    }
}

/// Reads a whole text as one value (`JsonSerializer.Deserialize`); None for `null`.
pub fn deserialize<T: Json>(bytes: &[u8], lenient: bool) -> Result<Option<T>> {
    let mut r = Reader::new(bytes, lenient);
    r.read()?;
    let value = Option::<T>::read(&mut r)?;
    r.read()?;
    Ok(value)
}

/// The indented UTF-8 text of a value (`JsonSerializer.Serialize` with the app's options).
pub fn serialize<T: Json>(value: &T) -> Result<Vec<u8>> {
    let mut w = Writer { indented: true, ..Default::default() };
    value.write(&mut w);
    w.finish()
}

#[derive(Default)]
pub struct Writer {
    pub(crate) out: Vec<u8>,
    indented: bool,
    /// The stricter escaping of .NET's default encoder, used for web requests.
    ascii_only: bool,
    depth: usize,
    /// Nothing written yet in the innermost object or array.
    empty: bool,
    after_name: bool,
    not_finite: bool,
    /// Properties of the current object to write as null when empty.
    pub(crate) nulls: Vec<&'static str>,
}

impl Writer {
    /// For the body of a web request (`JsonNode.ToJsonString`): one line, only ASCII.
    pub(crate) fn compact() -> Self {
        Writer { ascii_only: true, ..Default::default() }
    }

    fn finish(self) -> Result<Vec<u8>> {
        if self.not_finite {
            return Err(JsonError(
                ".NET number values such as positive and negative infinity cannot be written as valid JSON. To make it work when using 'JsonSerializer', consider specifying 'JsonNumberHandling.AllowNamedFloatingPointLiterals' (see https://learn.microsoft.com/dotnet/api/system.text.json.serialization.jsonnumberhandling).".into(),
            ));
        }
        Ok(self.out)
    }

    fn new_line(&mut self) {
        if self.indented {
            self.out.extend(b"\r\n");
            self.out.resize(self.out.len() + self.depth * 2, b' ');
        }
    }

    fn before_value(&mut self) {
        if self.depth > 0 && !std::mem::take(&mut self.after_name) {
            if !std::mem::take(&mut self.empty) {
                self.out.push(b',');
            }
            self.new_line();
        }
    }

    fn raw(&mut self, text: &str) {
        self.before_value();
        self.out.extend(text.as_bytes());
    }

    fn container(&mut self, brackets: [u8; 2], content: impl FnOnce(&mut Self)) {
        self.before_value();
        self.out.push(brackets[0]);
        self.depth += 1;
        self.empty = true;
        content(self);
        self.depth -= 1;
        if !std::mem::take(&mut self.empty) {
            self.new_line();
        }
        self.out.push(brackets[1]);
    }

    pub(crate) fn object(&mut self, content: impl FnOnce(&mut Self)) {
        self.container(*b"{}", content);
    }

    pub(crate) fn array(&mut self, content: impl FnOnce(&mut Self)) {
        self.container(*b"[]", content);
    }

    pub(crate) fn name(&mut self, name: &str) -> &mut Self {
        self.string(name);
        self.out.extend(if self.indented { &b": "[..] } else { b":" });
        self.after_name = true;
        self
    }

    pub(crate) fn string(&mut self, text: &str) {
        self.before_value();
        self.out.push(b'"');
        for c in text.chars() {
            let as_is = if self.ascii_only {
                (' '..='~').contains(&c) && !matches!(c, '"' | '&' | '\'' | '+' | '<' | '>' | '\\' | '`')
            } else {
                is_written_as_is(c)
            };
            if as_is {
                self.out.extend(c.encode_utf8(&mut [0; 4]).as_bytes());
                continue;
            }
            match c {
                '"' if !self.ascii_only => self.out.extend(b"\\\""),
                '\\' => self.out.extend(b"\\\\"),
                '\u{8}' => self.out.extend(b"\\b"),
                '\t' => self.out.extend(b"\\t"),
                '\n' => self.out.extend(b"\\n"),
                '\u{c}' => self.out.extend(b"\\f"),
                '\r' => self.out.extend(b"\\r"),
                _ => {
                    for unit in c.encode_utf16(&mut [0; 2]) {
                        self.out.extend(format!("\\u{unit:04X}").as_bytes());
                    }
                }
            }
        }
        self.out.push(b'"');
    }

    pub(crate) fn number(&mut self, value: f64) {
        self.not_finite |= !value.is_finite();
        self.raw(&double_to_string(value));
    }
}

/// `double.ToString()` in the invariant culture: 0.9, 14, 1E-05, 1E+17.
pub fn double_to_string(value: f64) -> String {
    let scientific = format!("{value:e}"); // the shortest digits that read back the same, as in .NET
    match scientific.split_once('e').and_then(|(digits, e)| Some((digits, e.parse::<i32>().ok()?))) {
        Some((digits, e)) if !(-4..=16).contains(&e) => format!("{digits}E{}{:02}", if e < 0 { '-' } else { '+' }, e.abs()),
        _ => value.to_string(),
    }
}

/// Whether .NET's `UnsafeRelaxedJsonEscaping` keeps a character.
fn is_written_as_is(c: char) -> bool {
    let Ok(c) = u16::try_from(c as u32) else { return false };
    let i = AS_IS.partition_point(|&(first, _)| first <= c);
    i > 0 && c <= AS_IS[i - 1].1
}

/// A type the app keeps in JSON.
pub trait Json: Sized {
    /// Null items in a list of these are dropped, as the C# app does after reading; else they are an error.
    const DROP_NULL_ITEMS: bool = false;

    /// Its .NET name, for error messages.
    fn type_name() -> String;

    /// Reads the value the reader is at.
    fn read(r: &mut Reader) -> Result<Self>;
    fn write(&self, w: &mut Writer);

    fn read_property(&mut self, r: &mut Reader, _name: &'static str) -> Result<()> {
        *self = Self::read(r)?;
        Ok(())
    }

    fn write_property(&self, w: &mut Writer, name: &'static str) {
        self.write(w.name(name));
    }
}

impl Json for bool {
    fn type_name() -> String {
        "System.Boolean".into()
    }
    fn read(r: &mut Reader) -> Result<Self> {
        match r.token {
            Token::True => Ok(true),
            Token::False => Ok(false),
            _ => r.wrong_type::<_, Self>(),
        }
    }
    fn write(&self, w: &mut Writer) {
        w.raw(if *self { "true" } else { "false" });
    }
}

impl Json for i32 {
    fn type_name() -> String {
        "System.Int32".into()
    }
    fn read(r: &mut Reader) -> Result<Self> {
        r.parse_number().map_or_else(|| r.wrong_type::<_, Self>(), Ok)
    }
    fn write(&self, w: &mut Writer) {
        w.raw(&self.to_string());
    }
}

impl Json for f64 {
    fn type_name() -> String {
        "System.Double".into()
    }
    fn read(r: &mut Reader) -> Result<Self> {
        r.parse_number().map_or_else(|| r.wrong_type::<_, Self>(), Ok)
    }
    fn write(&self, w: &mut Writer) {
        w.number(*self);
    }
}

impl Json for String {
    const DROP_NULL_ITEMS: bool = true;

    fn type_name() -> String {
        "System.String".into()
    }
    fn read(r: &mut Reader) -> Result<Self> {
        let text = if r.token == Token::Str { r.text() } else { None };
        text.map_or_else(|| r.wrong_type::<_, Self>(), Ok)
    }
    fn write(&self, w: &mut Writer) {
        w.string(self);
    }

    /// A null someone wrote by hand counts as empty here, and is remembered to be written back as null, as in C#.
    fn read_property(&mut self, r: &mut Reader, name: &'static str) -> Result<()> {
        r.nulls.retain(|&n| n != name);
        if r.token == Token::Null {
            r.nulls.push(name);
            self.clear();
        } else {
            *self = Self::read(r)?;
        }
        Ok(())
    }

    fn write_property(&self, w: &mut Writer, name: &'static str) {
        if self.is_empty() && w.nulls.contains(&name) {
            w.name(name).raw("null");
        } else {
            w.name(name).string(self);
        }
    }
}

impl<T: Json> Json for Option<T> {
    fn type_name() -> String {
        T::type_name()
    }
    fn read(r: &mut Reader) -> Result<Self> {
        if r.token == Token::Null {
            Ok(None)
        } else {
            T::read(r).map(Some)
        }
    }
    fn write(&self, w: &mut Writer) {
        match self {
            Some(value) => value.write(w),
            None => w.raw("null"),
        }
    }
}

/// A list; null counts as empty, which is what the C# app makes of it after reading.
impl<T: Json> Json for Vec<T> {
    fn type_name() -> String {
        format!("System.Collections.Generic.List`1[{}]", T::type_name())
    }
    fn read(r: &mut Reader) -> Result<Self> {
        let mut list = vec![];
        match r.token {
            Token::Null => return Ok(list),
            Token::StartArray => r.path.push(Step::Index(0)),
            _ => return r.wrong_type::<_, Self>(),
        }
        while r.read()? != Token::EndArray {
            if r.token != Token::Null || !T::DROP_NULL_ITEMS {
                list.push(T::read(r)?);
            }
            if let Some(Step::Index(i)) = r.path.last_mut() {
                *i += 1;
            }
        }
        r.path.pop();
        Ok(list)
    }
    fn write(&self, w: &mut Writer) {
        w.array(|w| self.iter().for_each(|item| item.write(w)));
    }
}

impl Json for Guid {
    fn type_name() -> String {
        "System.Guid".into()
    }
    fn read(r: &mut Reader) -> Result<Self> {
        let text = if r.token == Token::Str { r.text() } else { None };
        text.and_then(|t| Guid::parse(&t)).map_or_else(|| r.wrong_type::<_, Self>(), Ok)
    }
    fn write(&self, w: &mut Writer) {
        w.string(&self.to_string());
    }
}

impl Json for DateTime {
    fn type_name() -> String {
        "System.DateTime".into()
    }
    fn read(r: &mut Reader) -> Result<Self> {
        let text = if r.token == Token::Str { r.text() } else { None };
        text.and_then(|t| DateTime::parse_iso(&t)).map_or_else(|| r.wrong_type::<_, Self>(), Ok)
    }
    fn write(&self, w: &mut Writer) {
        w.string(&self.to_iso());
    }
}

/// The number of an enum value, written as its name (any case), as names joined by commas, or as a number.
pub(crate) fn read_enum<T: Json>(r: &mut Reader, names: &[&str]) -> Result<i32> {
    let parse = |text: &str| -> Option<i32> {
        let number = text.trim();
        let digits = number.strip_prefix(['+', '-']).unwrap_or(number);
        if !digits.is_empty() && digits.bytes().all(|b| b.is_ascii_digit()) {
            return number.parse().ok();
        }
        // "Hand," is accepted: nothing after the last comma isn't taken for a name.
        text.strip_suffix(',').unwrap_or(text).split(',').try_fold(0, |all, name| {
            let i = names.iter().position(|n| n.eq_ignore_ascii_case(name.trim()))?;
            Some(all | i as i32)
        })
    };
    let value = if r.token == Token::Str { r.text().and_then(|t| parse(&t)) } else { r.parse_number() };
    value.map_or_else(|| r.wrong_type::<_, T>(), Ok)
}

/// Implements [`Json`] for a struct with defaults: each property's name and field, in the order they
/// are written. The third argument is the field that remembers null strings, `_` when there is none.
macro_rules! json_object {
    ($type:ident, $name:literal, $nulls:tt, { $($key:literal => $field:ident),* $(,)? }) => {
        impl $crate::json::Json for $type {
            const DROP_NULL_ITEMS: bool = true;

            fn type_name() -> String {
                $name.into()
            }
            fn read(r: &mut $crate::json::Reader) -> Result<Self, $crate::json::JsonError> {
                let mut o = Self::default();
                let _nulls = r.object::<Self>(|r, name| match name {
                    $($key => o.$field.read_property(r, $key),)*
                    _ => r.skip(),
                })?;
                $crate::json::json_object!(@read $nulls, o, _nulls);
                Ok(o)
            }
            fn write(&self, w: &mut $crate::json::Writer) {
                let mut nulls = $crate::json::json_object!(@write $nulls, self);
                std::mem::swap(&mut w.nulls, &mut nulls);
                w.object(|w| {
                    $(self.$field.write_property(w, $key);)*
                });
                w.nulls = nulls;
            }
        }
    };
    (@read _, $o:ident, $n:ident) => {};
    (@read $f:ident, $o:ident, $n:ident) => { $o.$f = $n; };
    (@write _, $o:ident) => { vec![] };
    (@write $f:ident, $o:ident) => { $o.$f.clone() };
}
pub(crate) use json_object;

/// A value of unknown shape (`JsonNode`).
#[derive(Debug, Clone, PartialEq)]
pub enum Node {
    Null,
    Bool(bool),
    Number(f64),
    /// None: not valid Unicode, which only fails when it is asked for.
    Str(Option<String>),
    Array(Vec<Node>),
    Object(Vec<(String, Node)>),
}

impl Node {
    pub fn parse(text: &str) -> Result<Node> {
        let mut r = Reader::new(text.as_bytes(), false);
        r.read()?;
        let node = Self::read_node(&mut r)?;
        r.read()?;
        Ok(node)
    }

    fn read_node(r: &mut Reader) -> Result<Node> {
        Ok(match r.token {
            Token::True => Node::Bool(true),
            Token::False => Node::Bool(false),
            Token::Num => Node::Number(r.parse_number().unwrap_or(f64::NAN)),
            Token::Str => Node::Str(r.text()),
            Token::StartArray => {
                let mut items = vec![];
                while r.read()? != Token::EndArray {
                    items.push(Self::read_node(r)?);
                }
                Node::Array(items)
            }
            Token::StartObject => {
                let mut items = vec![];
                while r.read()? != Token::EndObject {
                    let name = r.text().unwrap_or_default();
                    r.read()?;
                    items.push((name, Self::read_node(r)?));
                }
                Node::Object(items)
            }
            _ => Node::Null,
        })
    }
}
