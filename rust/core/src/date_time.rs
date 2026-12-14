//! .NET's `DateTime`: 100 ns ticks since the year 1 and what they are relative to, read and written
//! as System.Text.Json does. Showing a date in the user's own format (the footer's "g") needs
//! Windows' locale functions and belongs to `platform`: give it `to_local_time().parts()`.

use crate::sys::{self, SystemTime};

const SECOND: i64 = 10_000_000;
const DAY: i64 = 86_400 * SECOND;
const MAX: i64 = 3_652_059 * DAY - 1;
const UNIX_EPOCH: i64 = 719_162 * DAY;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum DateTimeKind {
    /// No zone in the text it was read from.
    #[default]
    Unspecified,
    Utc,
    Local,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct DateTime {
    pub ticks: i64,
    pub kind: DateTimeKind,
}

/// The calendar fields of a [`DateTime`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DateParts {
    pub year: i32,
    pub month: u32,
    pub day: u32,
    pub hour: u32,
    pub minute: u32,
    pub second: u32,
}

impl DateTime {
    pub fn utc_now() -> Self {
        let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap_or_default();
        DateTime { ticks: UNIX_EPOCH + (now.as_nanos() / 100) as i64, kind: DateTimeKind::Utc }
    }

    pub fn parts(&self) -> DateParts {
        let (days, time) = (self.ticks / DAY, self.ticks % DAY / SECOND);
        // Days to a date in the Gregorian calendar, counting years from March.
        let z = days + 306;
        let era = z / 146_097;
        let doe = z % 146_097;
        let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
        let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
        let mp = (5 * doy + 2) / 153;
        let month = if mp < 10 { mp + 3 } else { mp - 9 };
        DateParts {
            year: (yoe + era * 400 + (month <= 2) as i64) as i32,
            month: month as u32,
            day: (doy - (153 * mp + 2) / 5 + 1) as u32,
            hour: (time / 3600) as u32,
            minute: (time / 60 % 60) as u32,
            second: (time % 60) as u32,
        }
    }

    /// This PC's local time (a time without a zone counts as UTC).
    pub fn to_local_time(&self) -> DateTime {
        if self.kind == DateTimeKind::Local {
            return *self;
        }
        let local = to_system_time(self.ticks).and_then(|utc| sys::utc_to_local(&utc)).map_or(self.ticks, |l| from_system_time(&l, self.ticks));
        DateTime { ticks: local.clamp(0, MAX), kind: DateTimeKind::Local }
    }

    /// "yyyy-MM-dd HH:mm".
    pub fn to_minute_string(&self) -> String {
        let p = self.parts();
        format!("{:04}-{:02}-{:02} {:02}:{:02}", p.year, p.month, p.day, p.hour, p.minute)
    }

    /// As in the JSON files: "2026-11-07T10:52:33.1234567Z", without zeros at the end of the fraction.
    pub fn to_iso(&self) -> String {
        let p = self.parts();
        let mut s = format!("{:04}-{:02}-{:02}T{:02}:{:02}:{:02}", p.year, p.month, p.day, p.hour, p.minute, p.second);
        let fraction = self.ticks % SECOND;
        if fraction != 0 {
            s += format!(".{fraction:07}").trim_end_matches('0');
        }
        match self.kind {
            DateTimeKind::Utc => s.push('Z'),
            DateTimeKind::Local => {
                let utc = to_system_time(self.ticks).and_then(|l| sys::local_to_utc(&l)).map_or(self.ticks, |u| from_system_time(&u, self.ticks));
                let minutes = (self.ticks - utc) / (60 * SECOND);
                s += &format!("{}{:02}:{:02}", if minutes < 0 { '-' } else { '+' }, minutes.abs() / 60, minutes.abs() % 60);
            }
            DateTimeKind::Unspecified => {}
        }
        s
    }

    /// The ISO 8601 forms System.Text.Json accepts. A time with an offset becomes this PC's local time.
    pub fn parse_iso(s: &str) -> Option<DateTime> {
        let b = s.as_bytes();
        if !(10..=42).contains(&b.len()) {
            return None;
        }
        let two = |at: usize| -> Option<i64> {
            let d = |i: usize| b.get(i).filter(|c| c.is_ascii_digit()).map(|c| (c - b'0') as i64);
            Some(d(at)? * 10 + d(at + 1)?)
        };
        let sep = |at: usize, c: u8| (b.get(at) == Some(&c)).then_some(());
        let year = two(0)? * 100 + two(2)?;
        sep(4, b'-')?;
        let month = two(5)?;
        sep(7, b'-')?;
        let day = two(8)?;
        let (mut hour, mut minute, mut second, mut fraction, mut at) = (0, 0, 0, 0, 10);
        if b.len() > 10 {
            sep(10, b'T')?;
            hour = two(11)?;
            sep(13, b':')?;
            minute = two(14)?;
            at = 16;
            if b.get(at) == Some(&b':') {
                second = two(17)?;
                at = 19;
                if b.get(at) == Some(&b'.') {
                    at += 1;
                    b.get(at)?;
                    let mut scale = SECOND / 10;
                    while at < 36 && b.get(at).is_some_and(u8::is_ascii_digit) {
                        fraction += (b[at] - b'0') as i64 * scale;
                        scale /= 10;
                        at += 1;
                    }
                }
            }
        }
        let leap = year % 4 == 0 && (year % 100 != 0 || year % 400 == 0);
        let month_days = [31, 28 + leap as i64, 31, 30, 31, 30, 31, 31, 30, 31, 30, 31];
        if year < 1 || !(1..=12).contains(&month) || day < 1 || day > month_days[month as usize - 1] || hour > 23 || minute > 59 || second > 59 {
            return None;
        }
        let y = year - 1;
        let days = y * 365 + y / 4 - y / 100 + y / 400 + month_days[..month as usize - 1].iter().sum::<i64>() + day - 1;
        let ticks = days * DAY + (hour * 3600 + minute * 60 + second) * SECOND + fraction;
        match b.get(at) {
            None => Some(DateTime { ticks, kind: DateTimeKind::Unspecified }),
            Some(b'Z') if b.len() == at + 1 => Some(DateTime { ticks, kind: DateTimeKind::Utc }),
            Some(&sign @ (b'+' | b'-')) => {
                let hours = two(at + 1)?;
                let minutes = match b.len() - at {
                    3 => 0,
                    6 => {
                        sep(at + 3, b':')?;
                        two(at + 4)?
                    }
                    _ => return None,
                };
                if minutes > 59 || hours * 60 + minutes > 14 * 60 {
                    return None;
                }
                let offset = (hours * 60 + minutes) * 60 * SECOND;
                let utc = if sign == b'-' { ticks + offset } else { ticks - offset };
                (0..=MAX).contains(&utc).then(|| DateTime { ticks: utc, kind: DateTimeKind::Utc }.to_local_time())
            }
            _ => None,
        }
    }
}

fn to_system_time(ticks: i64) -> Option<SystemTime> {
    let p = DateTime { ticks, kind: DateTimeKind::Utc }.parts();
    (p.year >= 1601).then(|| SystemTime {
        year: p.year as u16,
        month: p.month as u16,
        day: p.day as u16,
        hour: p.hour as u16,
        minute: p.minute as u16,
        second: p.second as u16,
        ..Default::default()
    })
}

/// Back to ticks, with the fraction of a second Windows' struct can't hold taken from `source`.
fn from_system_time(t: &SystemTime, source: i64) -> i64 {
    let text = format!("{:04}-{:02}-{:02}T{:02}:{:02}:{:02}", t.year, t.month, t.day, t.hour, t.minute, t.second);
    DateTime::parse_iso(&text).map_or(source, |d| d.ticks + source % SECOND)
}
