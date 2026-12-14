pub type Rgb = (u8, u8, u8);

/// A note color: the paper itself and the slightly deeper "adhesive strip" across its top.
#[derive(Debug, PartialEq)]
pub struct NoteColor {
    pub name: &'static str,
    pub hex: &'static str,
    pub strip_hex: &'static str,
}

/// A text color: one shade for light papers and a lighter one for dark papers (both stay readable).
#[derive(Debug, PartialEq)]
pub struct TextColor {
    pub name: &'static str,
    /// The name stored in the note text: {red}…{/}.
    pub tag: &'static str,
    pub hex: &'static str,
    pub dark_paper_hex: &'static str,
}

const fn paper(name: &'static str, hex: &'static str, strip_hex: &'static str) -> NoteColor {
    NoteColor { name, hex, strip_hex }
}

const fn ink_color(name: &'static str, tag: &'static str, hex: &'static str, dark_paper_hex: &'static str) -> TextColor {
    TextColor { name, tag, hex, dark_paper_hex }
}

// Soft, paper-like tones in the spirit of real sticky-note pads; the strip is the same hue, a step deeper.
pub static COLORS: [NoteColor; 8] = [
    paper("Canary", "#FFF1A6", "#FBE07A"),
    paper("Apricot", "#FFDDB8", "#FBC690"),
    paper("Rose", "#FFD5E2", "#F9B7CC"),
    paper("Lilac", "#E7DDFF", "#D3C3FB"),
    paper("Sky", "#D2E9FF", "#B2D6FA"),
    paper("Mint", "#D4F2DA", "#B3E4BF"),
    paper("Index card", "#FBFBF8", "#E8E8E1"),
    paper("Graphite", "#3B3F46", "#4B5059"),
];

pub static TEXT_COLORS: [TextColor; 5] = [
    ink_color("Red", "red", "#C62828", "#FF8A80"),
    ink_color("Orange", "orange", "#D84315", "#FFB74D"),
    ink_color("Green", "green", "#2E7D32", "#81C784"),
    ink_color("Blue", "blue", "#1565C0", "#82B1FF"),
    ink_color("Purple", "purple", "#7B1FA2", "#CE93D8"),
];

/// Canary (`Palette.Default`).
pub fn default_color() -> &'static NoteColor {
    &COLORS[0]
}

/// Parses #RRGGBB; anything unparsable falls back to the default canary.
pub fn parse_rgb(hex: &str) -> Rgb {
    // uint.TryParse also takes zeros typed as whitespace around fewer digits.
    let s = hex.trim().trim_start_matches('#');
    let digits = s.trim_matches(|c| matches!(c, '\t'..='\r' | ' ')).trim_end_matches('\0');
    if crate::text::len16(s) == 6 && !digits.is_empty() && digits.bytes().all(|b| b.is_ascii_hexdigit()) {
        let v = u32::from_str_radix(digits, 16).unwrap_or(0);
        return ((v >> 16) as u8, (v >> 8) as u8, v as u8);
    }
    (0xFF, 0xF1, 0xA6)
}

/// True when light text reads better than dark text on this background.
pub fn is_dark(hex: &str) -> bool {
    let (r, g, b) = parse_rgb(hex);
    0.2126 * r as f64 + 0.7152 * g as f64 + 0.0722 * (b as f64) < 140.0
}

/// Strip color: the palette's tuned one, else derived (a little deeper than the paper).
pub fn strip(hex: &str) -> Rgb {
    if let Some(known) = COLORS.iter().find(|c| c.hex.eq_ignore_ascii_case(hex)) {
        return parse_rgb(known.strip_hex);
    }
    // Dark papers get a lighter strip (a darker one would vanish), light papers a deeper one.
    if is_dark(hex) {
        mix(parse_rgb(hex), (255, 255, 255), 0.1)
    } else {
        mix(parse_rgb(hex), (0, 0, 0), 0.07)
    }
}

/// "Ink": text color mixed from the paper's own hue, so text sits on the note naturally.
pub fn ink(hex: &str) -> Rgb {
    if is_dark(hex) {
        mix(parse_rgb(hex), (255, 255, 255), 0.9)
    } else {
        mix(parse_rgb(hex), (0, 0, 0), 0.84)
    }
}

/// Linear blend from `a` (t = 0) to `b` (t = 1).
pub fn mix(a: Rgb, b: Rgb, t: f64) -> Rgb {
    let t = t.clamp(0.0, 1.0);
    let lerp = |from: u8, to: u8| (from as f64 + (to as f64 - from as f64) * t).round_ties_even() as u8;
    (lerp(a.0, b.0), lerp(a.1, b.1), lerp(a.2, b.2))
}
