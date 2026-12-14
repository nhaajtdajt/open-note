use std::fmt;

/// A note's id. The bytes are in the order they are written in.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Default, PartialOrd, Ord)]
pub struct Guid(pub [u8; 16]);

impl Guid {
    pub fn new() -> Self {
        let mut b = crate::sys::new_guid();
        // Windows keeps the first three fields as little-endian numbers.
        b[..4].reverse();
        b[4..6].reverse();
        b[6..8].reverse();
        Guid(b)
    }

    /// "3f2a9c1b-0000-4000-8000-0123456789ab", the only form notes.json uses.
    pub fn parse(s: &str) -> Option<Self> {
        let s = s.as_bytes();
        if s.len() != 36 || [8, 13, 18, 23].iter().any(|&i| s[i] != b'-') {
            return None;
        }
        let digits: Vec<u8> =
            s.iter().filter(|&&c| c != b'-').map(|&c| (c as char).to_digit(16).map(|d| d as u8)).collect::<Option<_>>()?;
        let mut b = [0; 16];
        for (byte, pair) in b.iter_mut().zip(digits.chunks_exact(2)) {
            *byte = pair[0] << 4 | pair[1];
        }
        (digits.len() == 32).then_some(Guid(b))
    }

    /// 32 digits without dashes (`ToString("N")`).
    pub fn to_n(&self) -> String {
        self.0.iter().map(|b| format!("{b:02x}")).collect()
    }
}

impl fmt::Display for Guid {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let n = self.to_n();
        write!(f, "{}-{}-{}-{}-{}", &n[..8], &n[8..12], &n[12..16], &n[16..20], &n[20..])
    }
}

impl fmt::Debug for Guid {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{self}")
    }
}
