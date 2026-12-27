//! The way a text file writes its dates and times, as number format codes: a date shown in the form it was read in
//! is written back letter for letter, whichever region read it.

use gridcraft_core::date::MONTHS;

/// How a column writes days, months and hours below ten, by their place in the date: `5/06` is short, then padded.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) struct Digits {
    short: [bool; 2],
    padded: [bool; 2],
    short_hour: bool,
    padded_hour: bool,
    /// Between the parts, and whether the year has two digits, of the first plain date.
    first: Option<(char, bool)>,
}

/// `(day or month, day or month, year)` as they stand in the text, year last.
struct Plain<'a> {
    parts: [&'a str; 3],
    sep: char,
    rest: &'a str,
}

fn digits(s: &str) -> usize {
    s.bytes().take_while(u8::is_ascii_digit).count()
}

/// `d/m/y` with one kind of separator (`/`, `-` or `.`), then nothing or one space and a time.
fn plain(text: &str) -> Option<Plain<'_>> {
    let (a, rest) = text.split_at(digits(text));
    let sep = rest.chars().next().filter(|c| matches!(c, '/' | '-' | '.'))?;
    let rest = rest.strip_prefix(sep)?;
    let (b, rest) = rest.split_at(digits(rest));
    let rest = rest.strip_prefix(sep)?;
    let (c, rest) = rest.split_at(digits(rest));
    let sized = matches!(a.len(), 1 | 2) && matches!(b.len(), 1 | 2) && matches!(c.len(), 2 | 4);
    let rest = if rest.is_empty() { rest } else { rest.strip_prefix(' ').filter(|r| !r.is_empty())? };
    sized.then_some(Plain { parts: [a, b, c], sep, rest })
}

/// Three numbers whose year has one digit (`1.2.3`, `1-10-0`): a version or a section, which no date form gives back.
pub(super) fn is_code(text: &str) -> bool {
    let mut parts = text.split(['/', '-', '.']).map(str::trim);
    // How many digits; nothing when it isn't a number.
    let mut number = || parts.next().filter(|s| !s.is_empty() && s.bytes().all(|b| b.is_ascii_digit())).map(str::len);
    let (a, b, c) = (number(), number(), number());
    parts.next().is_none() && a.is_some_and(|a| a < 4) && b.is_some() && c == Some(1)
}

impl Digits {
    /// Takes in one date of the column.
    pub(super) fn see(&mut self, text: &str) {
        let Some(p) = plain(text.trim()) else { return };
        for (i, part) in p.parts.iter().take(2).enumerate() {
            let Some((short, padded)) = self.short.get_mut(i).zip(self.padded.get_mut(i)) else { continue };
            *short |= part.len() == 1;
            *padded |= part.len() == 2 && part.starts_with('0');
        }
        let hour = p.rest.split(':').next().unwrap_or_default();
        self.short_hour |= hour.len() == 1;
        self.padded_hour |= hour.len() == 2 && hour.starts_with('0');
        self.first.get_or_insert((p.sep, p.parts.last().is_some_and(|y| y.len() == 2)));
    }

    /// Whether a day or month in place `i` is written without a leading zero, as far as the column says.
    fn is_short(&self, i: usize) -> Option<bool> {
        let at = |i: usize| match (self.short.get(i), self.padded.get(i)) {
            (_, Some(true)) => Some(false),
            (Some(true), _) => Some(true),
            _ => None,
        };
        at(i).or_else(|| at(1 - i.min(1)))
    }

    /// `d` or `dd` (`m` or `mm`) for the digits `part` in place `i`; `short`: where nothing in the column says.
    fn letters(&self, part: &str, i: usize, letter: char, short: bool) -> String {
        let one = part.len() == 1 || (!part.starts_with('0') && self.is_short(i).unwrap_or(short));
        letter.to_string().repeat(if one { 1 } else { 2 })
    }

    /// The code of the numeric date `text`, read in the order given. A date no code writes exactly like this
    /// (`3 / 4 / 2026`) gets the column's usual form.
    pub(super) fn numeric(&self, text: &str, day_first: bool) -> String {
        let text = text.trim();
        let (one, two) = if day_first { ('d', 'm') } else { ('m', 'd') };
        let exact = plain(text).and_then(|p| {
            let [a, b, c] = p.parts;
            let time = if p.rest.is_empty() { String::new() } else { format!(" {}", self.time(p.rest)?) };
            let (a, b) = (self.letters(a, 0, one, !day_first), self.letters(b, 1, two, !day_first));
            Some(format!("{a}{sep}{b}{sep}{}{time}", if c.len() == 2 { "yy" } else { "yyyy" }, sep = p.sep))
        });
        exact.unwrap_or_else(|| {
            let (sep, short_year) = self.first.unwrap_or(('/', false));
            let (a, b) = (self.letters("10", 0, one, !day_first), self.letters("10", 1, two, !day_first));
            let time = match (text.contains(':'), text.matches(':').count() > 1) {
                (false, _) => "",
                (_, false) => " hh:mm",
                (_, true) => " hh:mm:ss",
            };
            format!("{a}{sep}{b}{sep}{}{time}", if short_year { "yy" } else { "yyyy" })
        })
    }

    /// The code of a time of day or a duration: `h:mm`, seconds, their fraction, ` AM`.
    fn time(&self, text: &str) -> Option<String> {
        let (clock, half) = match text.strip_suffix("AM").or_else(|| text.strip_suffix("PM")) {
            Some(t) if t.ends_with(' ') => (t.strip_suffix(' ')?, " AM/PM"),
            Some(t) => (t, "AM/PM"),
            None => (text, ""),
        };
        let mut parts = clock.split(':');
        let (h, m, s) = (parts.next()?, parts.next()?, parts.next());
        let two = |t: &str| t.len() == 2 && digits(t) == 2;
        if parts.next().is_some() || digits(h) != h.len() || !two(m) {
            return None;
        }
        let hour = match h.len() {
            1 => "h",
            2 if h.starts_with('0') => "hh",
            2 if h >= "24" => "[h]",
            2 if self.short_hour && !self.padded_hour => "h",
            2 => "hh",
            3.. if !h.starts_with('0') => "[h]",
            _ => return None,
        };
        let seconds = match s.map(|s| s.split_once('.').unwrap_or((s, ""))) {
            None => String::new(),
            Some((s, "")) if two(s) && clock.ends_with(s) => ":ss".to_string(),
            Some((s, f)) if two(s) && matches!(f.len(), 1..=3) && digits(f) == f.len() => format!(":ss.{}", "0".repeat(f.len())),
            Some(_) => return None,
        };
        Some(format!("{hour}:mm{seconds}{half}"))
    }

    /// The code of any other date or time typed input reads: `2026-03-04`, `4-Mar-26`, `March 4, 2026`, `3/4`, `10:30`,
    /// with a time after it. `None`: no code gives this very text back.
    pub(super) fn other(&self, text: &str, day_first: bool) -> Option<String> {
        let text = text.trim();
        if let Some(code) = self.time(text) {
            return Some(code);
        }
        // The time stands after the last space, or before it when ` AM` follows.
        for (at, _) in text.match_indices(' ') {
            let (date, rest) = (text.get(..at)?, text.get(at + 1..)?);
            if rest.contains(':')
                && let (Some(date), Some(time)) = (self.date(date, day_first), self.time(rest).filter(|t| !t.starts_with('[')))
            {
                return Some(format!("{date} {time}"));
            }
        }
        self.date(text, day_first)
    }

    fn date(&self, text: &str, day_first: bool) -> Option<String> {
        // Runs of digits, runs of letters, and what is between them.
        let mut runs: Vec<&str> = Vec::new();
        let kind = |c: char| if c.is_ascii_digit() { 0 } else if c.is_ascii_alphabetic() { 1 } else { 2 };
        let mut start = 0;
        let mut before = None;
        for (i, c) in text.char_indices() {
            if before.is_some_and(|k| k != kind(c)) {
                runs.push(text.get(start..i)?);
                start = i;
            }
            before = Some(kind(c));
        }
        runs.push(text.get(start..)?);
        let number = |s: &str| s.starts_with(|c: char| c.is_ascii_digit());
        let word = |s: &str| s.starts_with(|c: char| c.is_ascii_alphabetic());
        let day = |s: &str| match s.len() {
            1 => Some("d"),
            2 if s.starts_with('0') || self.is_short(0) != Some(true) => Some("dd"),
            2 => Some("d"),
            _ => None,
        };
        let year = |s: &str| match s.len() {
            2 => Some("yy"),
            4 => Some("yyyy"),
            _ => None,
        };
        let month = |s: &str| {
            MONTHS.iter().find_map(|m| if *m == s && s.len() > 3 { Some("mmmm") } else { (m.get(..3) == Some(s)).then_some("mmm") })
        };
        let between = |s: &str| s.chars().all(|c| matches!(c, ' ' | ',' | '-' | '/' | '.')).then_some(s.to_string());
        let code: Vec<String> = match runs.as_slice() {
            [y, s1, m, s2, d] if y.len() == 4 && number(y) && number(m) && number(d) && s1 == s2 && s1.len() == 1 && m.len() < 3 && d.len() < 3 => {
                // Two digits, or both one: `2026-3-14` has a short month, so its days below ten are short as well.
                let short = m.len() == 1 || d.len() == 1;
                let letters = |s: &str, l: &str| if s.len() == 1 || (short && !s.starts_with('0')) { l.to_string() } else { l.repeat(2) };
                vec!["yyyy".into(), between(s1)?, letters(m, "m"), between(s2)?, letters(d, "d")]
            }
            [a, s, y] if number(a) && number(y) && y.len() == 4 && a.len() < 3 => vec!["m".repeat(a.len()), between(s)?, "yyyy".into()],
            [a, s, b] if number(a) && number(b) && a.len() < 3 && b.len() < 3 => {
                let (one, two) = if day_first { ("d", "m") } else { ("m", "d") };
                vec![one.repeat(a.len()), between(s)?, two.repeat(b.len())]
            }
            [d, s, m] if number(d) && word(m) => vec![day(d)?.into(), between(s)?, month(m)?.into()],
            [m, s, y] if word(m) && number(y) => vec![month(m)?.into(), between(s)?, year(y)?.into()],
            [d, s1, m, s2, y] if number(d) && word(m) && number(y) => {
                vec![day(d)?.into(), between(s1)?, month(m)?.into(), between(s2)?, year(y)?.into()]
            }
            [m, s1, d, s2, y] if word(m) && number(d) && number(y) => {
                vec![month(m)?.into(), between(s1)?, day(d)?.into(), between(s2)?, year(y)?.into()]
            }
            _ => return None,
        };
        Some(code.concat())
    }
}

/// The calendar part of `code` when a text file can hold dates in it: a day, a month and a year, once each, and nothing
/// that isn't read back (no weekday). The time after it is left off.
pub fn text_date_form(code: &str) -> Option<&str> {
    let date = code.split_once(" h").map_or(code, |(date, _)| date);
    let lower = date.to_ascii_lowercase();
    let mut seen: Vec<&str> = lower.split(['/', '-', '.', ' ', ',']).filter(|p| !p.is_empty()).collect();
    seen.sort_unstable();
    matches!(seen.as_slice(), ["d" | "dd", "m" | "mm" | "mmm" | "mmmm", "yy" | "yyyy"]).then_some(date)
}

/// How a region writes a new date into a text file: its own format `wanted` when it is read back as the same day in
/// that region, else the region's plain one.
pub(super) fn region_form(wanted: Option<&str>, day_first: bool) -> String {
    let safe = wanted.filter(|w| text_date_form(w) == Some(w)).filter(|w| {
        let lower = w.to_ascii_lowercase();
        lower.contains("yyyy") && (lower.starts_with('y') && !lower.contains("mmm") || lower.contains("mmm") && !lower.starts_with('y') || lower.starts_with(if day_first { 'd' } else { 'm' }))
    });
    safe.unwrap_or(if day_first { "dd/mm/yyyy" } else { "m/d/yyyy" }).to_string()
}
