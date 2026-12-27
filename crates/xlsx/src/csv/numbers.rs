//! How a number in a text file is written: its number format, so that it goes back the way it came.
use std::borrow::Cow;

/// Digits of a whole number that is still a number; a longer one is an account or a card, and would lose its last ones.
const MAX_DIGITS: usize = 15;
/// Decimals a number format can show.
const MAX_DECIMALS: usize = 30;

/// How many different spellings of one file are remembered in formats ([`remembered`]); each needs a style of its own.
pub(super) const MAX_REMEMBERED: usize = 4000;
/// Stands before a remembered text in the text section of a format; no one types it.
const REMEMBERED: char = '\u{2060}';
/// What a format can't hold, and what stands for it there.
const MARKS: [(char, char); 3] = [('\t', '\u{2409}'), ('\n', '\u{240a}'), ('\r', '\u{240d}')];

/// Whether what reads as a number is a code all the same, and stays text: with zeros in front (`007`, but not `00.5`), or
/// with more digits than a number holds.
pub(super) fn is_code(text: &str) -> bool {
    let body = text.trim_matches(|c: char| c.is_whitespace() || "+-()$%".contains(c));
    let whole: String = body.chars().take_while(|c| c.is_ascii_digit() || *c == ',').filter(|c| *c != ',').collect();
    let point = body.contains('.') && !body.ends_with('.');
    whole.len() > 1 && whole.starts_with('0') && !point && !text.contains(['/', '$', '%'])
        || whole.len() > MAX_DIGITS && !point && !body.contains(['e', 'E'])
}

/// The number format that shows a number the way `text` writes it: `1.50` is `0.00`, `1,000` is `#,##0`, `($5.00)` is
/// `"$"0.00;("$"0.00)`, `+5` is `+0;-0`, `3 7/16` is `# ?/??`, `1 10/16` is `# ??/16`. A guess from the shape alone: the
/// caller checks that it gives `text`. `None` when there is none.
pub(super) fn number_form(text: &str) -> Option<Cow<'static, str>> {
    if let Some(rest) = text.strip_prefix('+') {
        let one = number_form(rest).filter(|one| !one.contains(';') && !rest.starts_with('-'))?;
        let one = if one == "General" { with_decimals(rest).unwrap_or_else(|| "0".into()).into() } else { one };
        return Some(format!("+{one};-{one}").into());
    }
    let in_brackets = text.strip_prefix('(').and_then(|t| t.strip_suffix(')'));
    let body = in_brackets.unwrap_or_else(|| text.strip_prefix('-').unwrap_or(text));
    let negative = body.len() < text.len();
    let zero = !body.bytes().any(|b| matches!(b, b'1'..=b'9'));
    if negative && zero && (in_brackets.is_some() || !body.contains('.')) {
        return None;
    }
    let digits = |s: &str| !s.is_empty() && s.bytes().all(|b| b.is_ascii_digit());
    let zero_in_front = |s: &str| s.len() > 1 && s.starts_with('0');
    if let Some((whole, part)) = body.split_once(' ').filter(|_| body.contains('/')) {
        let (a, b) = part.split_once('/')?;
        let fits = [whole, a, b].into_iter().all(|s| digits(s) && !zero_in_front(s)) && a.len() <= 2 && b.len() <= 2 && in_brackets.is_none();
        let (top, bottom): (u32, u32) = (a.parse().ok().filter(|_| fits)?, b.parse().ok()?);
        let shared = (2..=top.min(bottom)).any(|n| top.is_multiple_of(n) && bottom.is_multiple_of(n));
        let under = if shared { b.to_string() } else { "?".repeat(b.len()) };
        return Some(format!("{} {}/{under}", if whole == "0" { "0" } else { "#" }, "?".repeat(a.len())).into());
    }
    let (dollar, body) = match body.strip_prefix('$') {
        Some(rest) => rest.strip_prefix(' ').map_or(("\"$\"", rest), |rest| ("\"$ \"", rest)),
        None => ("", body),
    };
    let (body, percent) = match body.strip_suffix('%') {
        Some(rest) => rest.strip_suffix(' ').map_or((rest, "%"), |rest| (rest, " %")),
        None => (body, ""),
    };
    let (body, power) = body.split_once(['e', 'E']).map_or((body, None), |(n, power)| (n, Some((&body[n.len()..=n.len()], power))));
    let (whole, decimals) = body.split_once('.').map_or((body, None), |(whole, d)| (whole, Some(d)));
    let grouped = whole.contains(',');
    if !whole.bytes().all(|b| b.is_ascii_digit() || b == b',')
        || grouped && whole.starts_with('0')
        || whole.bytes().filter(u8::is_ascii_digit).count() > MAX_DIGITS && (decimals.is_none() || grouped)
        || decimals.is_some_and(|d| !d.bytes().all(|b| b.is_ascii_digit()) || d.len() > MAX_DECIMALS)
        || whole.is_empty() && !decimals.is_some_and(digits)
    {
        return None;
    }
    let power = match power {
        None => String::new(),
        Some((e, p)) => {
            let (sign, p) = p.strip_prefix(['+', '-']).map_or(('-', p), |rest| ('+', rest));
            if !digits(p) || p.len() > 3 {
                return None;
            }
            format!("{e}{sign}{}", "0".repeat(p.len()))
        }
    };
    let plain = dollar.is_empty() && percent.is_empty() && power.is_empty() && in_brackets.is_none() && !grouped;
    if plain && digits(whole) && !zero_in_front(whole) && decimals.is_none_or(|d| !d.is_empty() && !d.ends_with('0')) && !(negative && zero) {
        return Some(Cow::Borrowed("General"));
    }
    let whole = if grouped {
        "#,##0".to_string()
    } else if whole.is_empty() {
        "#".to_string()
    } else if zero_in_front(whole) {
        "0".repeat(whole.len())
    } else {
        "0".to_string()
    };
    let decimals = decimals.map_or(String::new(), |d| format!(".{}", "0".repeat(d.len())));
    let one = format!("{dollar}{whole}{decimals}{power}{percent}");
    Some(if in_brackets.is_some() { format!("{one};({one})") } else { one }.into())
}

/// `code` with `text` for its text section, which a number never uses: the cell shows and counts as without it, and only
/// the text file gets it. `None` when it is too much for a format.
fn with_text(code: &str, text: &str) -> Option<String> {
    let (more, less) = code.split_once(';').map_or_else(|| (code, format!("-{code}")), |(more, less)| (more, less.to_string()));
    let own = format!("{more};{less};{more};{text}");
    (own.chars().count() <= 255).then_some(own)
}

/// The format that [`with_text`] was given, and the text section.
fn text_section(code: &str) -> Option<(String, &str)> {
    let (rest, text) = code.rsplit_once(';')?;
    let [more, less, zero] = rest.split(';').collect::<Vec<_>>()[..] else { return None };
    let own = if less.strip_prefix('-') == Some(more) { more.to_string() } else { format!("{more};{less}") };
    (more == zero && text.len() > 1).then_some((own, text))
}

/// `code` for a number that has the spaces `before` and `after` around it in its file (`a, 1.5`): `General` with one in
/// front is `General;-General;General;" "@`. `None` for a tab or a line break; see [`remembered`].
pub(super) fn spaced(code: &str, before: &str, after: &str) -> Option<String> {
    let quoted = |s: &str| if s.is_empty() { String::new() } else { format!("\"{s}\"") };
    let fits = ![before, after].iter().any(|s| s.contains(char::is_control));
    with_text(code, &format!("{}@{}", quoted(before), quoted(after))).filter(|_| fits)
}

/// The format and the spaces before and after that [`spaced`] put together; `None` for any other format.
pub fn text_file_spaces(code: &str) -> Option<(String, &str, &str)> {
    let (own, text) = text_section(code)?;
    let (before, after) = text.split_once('@')?;
    let blank = |s: &str| s.is_empty() || s.len() > 2 && s.starts_with('"') && s.ends_with('"') && s.trim_matches('"').chars().all(char::is_whitespace);
    (blank(before) && blank(after)).then(|| (own, before.trim_matches('"'), after.trim_matches('"')))
}

/// `code` for a number that no format writes the way its file does (`- 5`, `12.5e-05`, a tab in front): it holds the
/// field's `text`, which goes back as long as the cell has that number (the writer checks). So the text goes wherever the
/// number goes with its format, and is gone with either.
pub(super) fn remembered(code: &str, text: &str) -> Option<String> {
    let text = MARKS.iter().fold(text.to_string(), |text, (from, to)| text.replace(*from, &to.to_string()));
    let fits = !text.contains(|c: char| c.is_control() || c == '"' || c == ';');
    with_text(code, &format!("\"{REMEMBERED}{text}\"@")).filter(|_| fits)
}

/// The format and the field's text that [`remembered`] put together; `None` for any other format.
pub fn text_file_spelling(code: &str) -> Option<(String, String)> {
    if !code.contains(REMEMBERED) {
        return None;
    }
    let (own, text) = text_section(code)?;
    let text = text.strip_prefix('"')?.strip_prefix(REMEMBERED)?.strip_suffix("\"@")?;
    Some((own, MARKS.iter().fold(text.to_string(), |text, (to, from)| text.replace(*from, &to.to_string()))))
}

/// The format alone, of one that also holds how a text file writes the number; `None` when it holds no such thing.
pub fn text_file_own(code: &str) -> Option<String> {
    text_file_spelling(code).map(|(own, _)| own).or_else(|| text_file_spaces(code).map(|(own, ..)| own))
}

/// The format with as many decimals as `text` has, for a plain number with more digits than it needs (`0.10000000000000001`).
pub(super) fn with_decimals(text: &str) -> Option<String> {
    let (_, decimals) = text.split_once('.')?;
    (decimals.len() <= MAX_DECIMALS).then(|| format!("0.{}", "0".repeat(decimals.len())))
}

/// The format nearest to how `text` is written, for a number whose text no format gives: a percentage or an amount of
/// dollars stays one. `None` for any other.
pub(super) fn nearest(text: &str) -> Option<String> {
    let digits = text.split_once('.').map_or(0, |(_, d)| d.bytes().take_while(u8::is_ascii_digit).count()).min(MAX_DECIMALS);
    let point = if digits > 0 { "." } else { "" };
    let number = format!("0{point}{}", "0".repeat(digits));
    match (text.contains('%'), text.contains('$')) {
        (true, _) => Some(format!("{number}%")),
        (_, true) => Some(format!("\"$\"{number}")),
        _ => None,
    }
}

/// The format of a number that has none of its own in a text file: General, or a power for a whole number of more than 15
/// digits (`0.602214E+24`), which in digits would be an account number, so text, at the next opening.
pub fn plain_form(n: f64) -> Cow<'static, str> {
    if !n.is_finite() || n.fract() != 0.0 || n.abs() < 1e15 {
        return Cow::Borrowed("General");
    }
    let text = format!("{:e}", n.abs());
    let decimals = text.split_once('e').map_or("", |(digits, _)| digits).len().saturating_sub(2);
    if decimals == 0 { Cow::Borrowed("0E+00") } else { format!("0.{}E+00", "0".repeat(decimals)).into() }
}
