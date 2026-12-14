/// A global shortcut such as "Ctrl+Alt+N", in the form RegisterHotKey expects.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub struct HotkeyGesture {
    pub modifiers: u32,
    pub virtual_key: u32,
}

static NAMED_KEYS: [(&str, u32); 28] = [
    ("Space", 0x20),
    ("Enter", 0x0D),
    ("Tab", 0x09),
    ("Esc", 0x1B),
    ("Escape", 0x1B),
    ("Backspace", 0x08),
    ("Insert", 0x2D),
    ("Delete", 0x2E),
    ("Del", 0x2E),
    ("Home", 0x24),
    ("End", 0x23),
    ("PageUp", 0x21),
    ("PageDown", 0x22),
    ("Left", 0x25),
    ("Up", 0x26),
    ("Right", 0x27),
    ("Down", 0x28),
    ("Pause", 0x13),
    ("`", 0xC0),
    ("-", 0xBD),
    ("=", 0xBB),
    (";", 0xBA),
    ("/", 0xBF),
    ("[", 0xDB),
    ("]", 0xDD),
    ("'", 0xDE),
    (",", 0xBC),
    (".", 0xBE),
];

impl HotkeyGesture {
    pub const MOD_ALT: u32 = 0x1;
    pub const MOD_CONTROL: u32 = 0x2;
    pub const MOD_SHIFT: u32 = 0x4;
    pub const MOD_WIN: u32 = 0x8;

    /// Parses "Ctrl+Alt+N" style text. At least one modifier is required so a global
    /// shortcut can never swallow a plain key you type in other apps.
    pub fn try_parse(text: &str) -> Option<HotkeyGesture> {
        let parts: Vec<&str> = text.split('+').map(str::trim).filter(|p| !p.is_empty()).collect();
        let (key, names) = parts.split_last()?;
        let mut modifiers = 0;
        for name in names {
            let m = match name.to_ascii_lowercase().as_str() {
                "ctrl" | "control" => Self::MOD_CONTROL,
                "alt" => Self::MOD_ALT,
                "shift" => Self::MOD_SHIFT,
                "win" | "windows" => Self::MOD_WIN,
                _ => return None,
            };
            if modifiers & m != 0 {
                return None;
            }
            modifiers |= m;
        }
        if modifiers == 0 {
            return None;
        }
        Some(HotkeyGesture { modifiers, virtual_key: parse_key(key)? })
    }
}

fn parse_key(key: &str) -> Option<u32> {
    if let [c] = key.as_bytes() {
        if c.is_ascii_alphanumeric() {
            return Some(c.to_ascii_uppercase() as u32);
        }
    }
    if let Some(number) = key.strip_prefix(['F', 'f']).filter(|n| matches!(n.len(), 1 | 2)) {
        // int.TryParse allows spaces before the number.
        if let Ok(f @ 1..=24) = number.trim_start_matches(|c| matches!(c, '\t'..='\r' | ' ')).parse::<u32>() {
            return Some(0x70 + f - 1);
        }
    }
    NAMED_KEYS.iter().find(|k| k.0.eq_ignore_ascii_case(key)).map(|k| k.1)
}
