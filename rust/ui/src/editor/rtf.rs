//! Rich text to and from other programs: bold, italic, strikethrough, the text colors and plain text.

use opennote_core::{checklist, palette, StyledSpan};
use windows::Win32::Globalization::{MultiByteToWideChar, MULTI_BYTE_TO_WIDE_CHAR_FLAGS};

type Rgb = (u8, u8, u8);

/// Text as RTF, in the note's font. `size` is in DIPs.
pub fn write(lines: &[Vec<StyledSpan>], font: &str, size: f32) -> String {
    let font = font.split(',').next().unwrap_or("Segoe UI").trim();
    let mut out = format!("{{\\rtf1\\ansi\\ansicpg1252\\uc1\\deff0{{\\fonttbl{{\\f0\\fnil {font};}}}}{{\\colortbl;");
    for c in &palette::TEXT_COLORS {
        let (r, g, b) = palette::parse_rgb(c.hex);
        out += &format!("\\red{r}\\green{g}\\blue{b};");
    }
    out += &format!("}}\\pard\\f0\\fs{} ", (size * 1.5).round());
    for (i, line) in lines.iter().enumerate() {
        if i > 0 {
            out += "\\par\r\n";
        }
        for s in line {
            out += "{";
            let start = out.len();
            for (on, word) in [(s.bold, "\\b"), (s.italic, "\\i"), (s.strike, "\\strike")] {
                if on {
                    out += word;
                }
            }
            if let Some(n) = palette::TEXT_COLORS.iter().position(|c| Some(c.tag) == s.color) {
                out += &format!("\\cf{}", n + 1);
            }
            if out.len() > start {
                out += " ";
            }
            for unit in s.text.encode_utf16() {
                match char::from_u32(unit as u32) {
                    Some(c @ ('\\' | '{' | '}')) => out.extend(['\\', c]),
                    Some('\t') => out += "\\tab ",
                    Some('\n') => out += "\\line ",
                    Some(c @ ' '..='~') => out.push(c),
                    _ => out += &format!("\\u{}?", unit as i16),
                }
            }
            out += "}";
        }
    }
    if lines.len() > 1 && lines.last().is_some_and(Vec::is_empty) {
        out += "\\par";
    }
    out + "}"
}

#[derive(Clone, Copy, Default)]
struct State {
    bold: bool,
    italic: bool,
    strike: bool,
    color: usize,
    font: i32,
    /// Units that stand in for a \u character where it isn't understood.
    stand_ins: usize,
    /// Not text: tables of fonts, pictures, comments…
    skip: bool,
    hidden: bool,
    table: Table,
}

#[derive(Clone, Copy, Default, PartialEq)]
enum Table {
    #[default]
    None,
    Fonts,
    Colors,
}

#[derive(Default)]
struct Reader {
    state: State,
    stack: Vec<State>,
    /// Lines of styled text.
    lines: Vec<Vec<StyledSpan>>,
    /// Text of the current style, and bytes of it not decoded yet.
    text: Vec<u16>,
    bytes: Vec<u8>,
    codepage: u32,
    fonts: Vec<(i32, u32)>,
    colors: Vec<Option<Rgb>>,
    color: Option<Rgb>,
    to_skip: usize,
}

/// The text of an RTF document, lines separated by CRLF. None when it isn't RTF.
pub fn read(rtf: &[u8]) -> Option<Vec<StyledSpan>> {
    if !rtf.starts_with(b"{\\rtf") {
        return None;
    }
    let mut r = Reader { codepage: 1252, lines: vec![vec![]], ..Default::default() };
    r.state.stand_ins = 1;
    r.parse(rtf);
    let mut lines = std::mem::take(&mut r.lines);
    if lines.len() > 1 && lines.last().is_some_and(|l| l.is_empty()) {
        lines.pop(); // the last \par ends a paragraph, it doesn't begin one
    }
    let mut spans = vec![];
    for (i, mut line) in lines.into_iter().enumerate() {
        if i > 0 {
            spans.push(StyledSpan { text: "\r\n".into(), ..Default::default() });
        }
        // The line through a ticked item comes from its box: it isn't the user's.
        let plain: String = line.iter().map(|s| s.text.as_str()).collect();
        if checklist::items(&plain).first().is_some_and(|i| i.2) {
            line.iter_mut().for_each(|s| s.strike = false);
        }
        spans.extend(line);
    }
    Some(spans)
}

impl Reader {
    fn parse(&mut self, rtf: &[u8]) {
        let mut i = 0;
        while let Some(&c) = rtf.get(i) {
            i += 1;
            match c {
                b'{' => {
                    self.flush();
                    if self.stack.len() > 500 {
                        return; // not a document anybody wrote
                    }
                    self.stack.push(self.state);
                    self.to_skip = 0;
                }
                b'}' => {
                    self.flush();
                    self.to_skip = 0;
                    match self.stack.pop() {
                        Some(before) => self.state = before,
                        None => return,
                    }
                }
                b'\r' | b'\n' | 0 => {}
                b'\\' => i = self.control(rtf, i),
                b';' if self.state.table == Table::Colors => {
                    self.colors.push(self.color.take());
                }
                _ => self.byte(c),
            }
        }
        self.flush();
    }

    fn control(&mut self, rtf: &[u8], mut i: usize) -> usize {
        let Some(&c) = rtf.get(i) else { return i };
        i += 1;
        if !c.is_ascii_alphabetic() {
            match c {
                b'\'' => {
                    let hex = rtf.get(i..i + 2).and_then(|h| std::str::from_utf8(h).ok()).and_then(|h| u8::from_str_radix(h, 16).ok());
                    if let Some(b) = hex {
                        self.byte(b);
                    }
                    return (i + 2).min(rtf.len());
                }
                b'*' => self.state.skip = true, // something optional; the few words wanted undo it
                b'~' => self.unit(0xA0),
                b'_' => self.unit(0x2011),
                b'\\' | b'{' | b'}' => self.byte(c),
                b'\r' | b'\n' => self.new_line(),
                _ => {}
            }
            return i;
        }
        let start = i - 1;
        while rtf.get(i).is_some_and(|c| c.is_ascii_alphabetic()) {
            i += 1;
        }
        let word = &rtf[start..i];
        let number_at = i;
        if rtf.get(i) == Some(&b'-') {
            i += 1;
        }
        while rtf.get(i).is_some_and(|c| c.is_ascii_digit()) {
            i += 1;
        }
        let number = std::str::from_utf8(&rtf[number_at..i]).ok().and_then(|n| n.parse::<i32>().ok());
        if number.is_none() {
            i = number_at;
        }
        if rtf.get(i) == Some(&b' ') {
            i += 1;
        }
        let on = number != Some(0);
        match word {
            b"bin" => return (i + number.unwrap_or(0).max(0) as usize).min(rtf.len()),
            b"u" => {
                self.decode();
                self.unit(number.unwrap_or(0) as u16);
                self.to_skip = self.state.stand_ins;
                return i;
            }
            b"uc" => self.state.stand_ins = number.unwrap_or(1).max(0) as usize,
            b"par" | b"row" | b"sect" | b"line" => self.new_line(),
            b"tab" | b"cell" => self.unit(b'\t' as u16),
            b"emdash" => self.unit(0x2014),
            b"endash" => self.unit(0x2013),
            b"bullet" => self.unit(0x2022),
            b"lquote" => self.unit(0x2018),
            b"rquote" => self.unit(0x2019),
            b"ldblquote" => self.unit(0x201C),
            b"rdblquote" => self.unit(0x201D),
            b"emspace" | b"enspace" => self.unit(b' ' as u16),
            b"b" | b"i" | b"strike" | b"striked" | b"cf" | b"plain" | b"v" | b"f" => {
                self.flush();
                let s = &mut self.state;
                match word {
                    b"b" => s.bold = on,
                    b"i" => s.italic = on,
                    b"strike" | b"striked" => s.strike = on,
                    b"cf" => s.color = number.unwrap_or(0).max(0) as usize,
                    b"v" => s.hidden = on,
                    b"f" => s.font = number.unwrap_or(0),
                    _ => (s.bold, s.italic, s.strike, s.color, s.hidden) = (false, false, false, 0, false),
                }
            }
            b"ansicpg" => self.codepage = number.unwrap_or(1252).max(0) as u32,
            b"fonttbl" => self.state = State { skip: true, table: Table::Fonts, ..self.state },
            b"colortbl" => self.state = State { skip: true, table: Table::Colors, ..self.state },
            b"fcharset" if self.state.table == Table::Fonts => {
                if let Some(page) = codepage_of(number.unwrap_or(0)) {
                    self.fonts.push((self.state.font, page));
                }
            }
            b"red" => self.color.get_or_insert_default().0 = number.unwrap_or(0) as u8,
            b"green" => self.color.get_or_insert_default().1 = number.unwrap_or(0) as u8,
            b"blue" => self.color.get_or_insert_default().2 = number.unwrap_or(0) as u8,
            // Bullets and numbers written out beside a list, and what isn't part of the text.
            b"stylesheet" | b"info" | b"pict" | b"object" | b"header" | b"headerl" | b"headerr" | b"headerf" | b"footer" | b"footerl" | b"footerr"
            | b"footerf" | b"footnote" | b"listtext" | b"pntext" | b"fldinst" | b"annotation" | b"xe" | b"tc" => self.state.skip = true,
            _ => {}
        }
        i
    }

    fn ignored(&mut self) -> bool {
        if self.to_skip > 0 {
            self.to_skip -= 1;
            return true;
        }
        self.state.skip || self.state.hidden
    }

    fn byte(&mut self, b: u8) {
        if !self.ignored() {
            self.bytes.push(b);
        }
    }

    fn unit(&mut self, u: u16) {
        if !self.ignored() {
            self.decode();
            self.text.push(u);
        }
    }

    /// Bytes become characters by the code page of their font.
    fn decode(&mut self) {
        if self.bytes.is_empty() {
            return;
        }
        let page = self.fonts.iter().find(|f| f.0 == self.state.font).map_or(self.codepage, |f| f.1);
        let bytes = std::mem::take(&mut self.bytes);
        if bytes.is_ascii() {
            self.text.extend(bytes.iter().map(|b| *b as u16));
            return;
        }
        let mut wide = vec![0; bytes.len() * 2];
        let n = unsafe { MultiByteToWideChar(page, MULTI_BYTE_TO_WIDE_CHAR_FLAGS(0), &bytes, Some(&mut wide)) };
        self.text.extend_from_slice(&wide[..n.max(0) as usize]);
    }

    fn flush(&mut self) {
        self.decode();
        if self.text.is_empty() {
            return;
        }
        let color = self.colors.get(self.state.color).copied().flatten().and_then(|rgb| {
            let is = |hex: &str| palette::parse_rgb(hex) == rgb;
            palette::TEXT_COLORS.iter().find(|c| is(c.hex) || is(c.dark_paper_hex)).map(|c| c.tag)
        });
        let s = self.state;
        let text = String::from_utf16_lossy(&std::mem::take(&mut self.text));
        self.lines.last_mut().expect("a line").push(StyledSpan { text, bold: s.bold, italic: s.italic, color, strike: s.strike });
    }

    fn new_line(&mut self) {
        if !self.state.skip {
            self.flush();
            self.lines.push(vec![]);
        }
    }
}

fn codepage_of(charset: i32) -> Option<u32> {
    Some(match charset {
        0 => 1252,
        128 => 932,
        129 => 949,
        134 => 936,
        136 => 950,
        161 => 1253,
        162 => 1254,
        163 => 1258,
        177 => 1255,
        178 => 1256,
        186 => 1257,
        204 => 1251,
        222 => 874,
        238 => 1250,
        _ => return None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn span(text: &str, look: &str) -> StyledSpan {
        let color = palette::TEXT_COLORS.iter().map(|c| c.tag).find(|t| look.contains(t));
        let has = |c| look.split(' ').any(|w| w == c);
        StyledSpan { text: text.into(), bold: has("b"), italic: has("i"), strike: has("s"), color }
    }

    #[test]
    fn what_is_written_reads_back() {
        let lines = vec![
            vec![span("Tiếng Việt {có} \\dấu\\ ", ""), span("đậm", "b"), span("\t😀", "b i s red")],
            vec![],
            vec![span("cuối", "i blue")],
        ];
        let rtf = write(&lines, "Consolas, Cascadia Mono", 14.0);
        assert!(rtf.contains("\\f0\\fnil Consolas;") && rtf.contains("\\fs21 ") && rtf.is_ascii());
        let mut want = vec![];
        for (i, l) in lines.into_iter().enumerate() {
            if i > 0 {
                want.push(span("\r\n", ""));
            }
            want.extend(l);
        }
        assert_eq!(read(rtf.as_bytes()).unwrap(), want);
    }

    #[test]
    fn rtf_only_ends_the_paragraph_when_the_selection_has_a_line_break() {
        let word = vec![span("word", "")];
        let fragment = write(std::slice::from_ref(&word), "Consolas", 14.0);
        assert!(!fragment.ends_with("\\par}"));
        assert_eq!(read(fragment.as_bytes()).unwrap(), word);
        let full_line = write(&[word, vec![]], "Consolas", 14.0);
        assert_eq!(read(full_line.as_bytes()).unwrap(), [span("word", ""), span("\r\n", "")]);
    }

    #[test]
    fn reads_what_word_and_wordpad_write() {
        let wordpad = br"{\rtf1\ansi\ansicpg1252\deff0\nouicompat{\fonttbl{\f0\fnil\fcharset0 Calibri;}{\f1\fnil\fcharset163 Calibri;}}
{\colortbl ;\red198\green40\blue40;\red1\green2\blue3;}
{\*\generator Riched20 10.0.26100}\viewkind4\uc1
\pard\sa200\sl276\slmult1\f0\fs22\lang9 plain \b bold\b0  \i it\i0  \strike gone\strike0\par
\cf1 red\cf2 other\cf0\f1  ti\'ea\'ecng \u7879?\f0\par
}";
        let want = [
            span("plain ", ""), span("bold", "b"), span(" ", ""), span("it", "i"), span(" ", ""), span("gone", "s"),
            span("\r\n", ""), span("red", "red"), span("other", ""), span(" ti\u{ea}\u{301}ng \u{1ec7}", ""),
        ];
        assert_eq!(read(wordpad).unwrap(), want);

        let word = br"{\rtf1\ansi\uc2{\stylesheet{\s0 Normal;}}{\info{\title Secret}}{\*\themedata 504b}{\listtext\'b7\tab}item{\pict\wmetafile8 0102}
{\field{\*\fldinst HYPERLINK \'22http://x\'22}{\fldrslt link}}{\v hidden}\u8211\'96\'96{\b\i both}\plain end\line next\'{91}quoted\par}";
        let text: String = read(word).unwrap().iter().map(|s| s.text.as_str()).collect();
        assert!(text.starts_with("itemlink\u{2013}bothend\r\nnext"), "{text}");
    }

    #[test]
    fn a_ticked_items_own_line_is_not_kept() {
        let rtf = write(&[vec![span("☑ ", ""), span("done", "s")], vec![span("mine", "s")]], "Consolas", 14.0);
        assert_eq!(read(rtf.as_bytes()).unwrap(), [span("☑ ", ""), span("done", ""), span("\r\n", ""), span("mine", "s")]);
    }

    #[test]
    fn broken_rtf_does_no_harm() {
        assert!(read(b"no").is_none());
        for bad in [&b"{\\rtf1"[..], b"{\\rtf1 a\\", b"{\\rtf1 a}}}} b", b"{\\rtf1\\bin99999 x", b"{\\rtf1\\'", b"{\\rtf1\\'zz\\u99999999999 x}"] {
            assert!(read(bad).is_some());
        }
        let deep = [&b"{\\rtf1 "[..], &b"{".repeat(100_000)].concat();
        assert!(read(&deep).is_some());
    }
}
