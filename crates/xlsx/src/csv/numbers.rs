//! How a number in a text file is written: its number format, so that it goes back the way it came.
use std::borrow::Cow;

/// Digits of a whole number that is still a number; a longer one is an account or a card, and would lose its last ones.
const MAX_DIGITS: usize = 15;
/// Decimals a number format can show.
const MAX_DECIMALS: usize = 30;

/// The number format that shows a number the way `text` writes it: `1.50` is `0.00`, `1,000` is `#,##0`, `($5.00)` is
/// `"$"0.00;("$"0.00)`, `3 7/16` is `# ?/??`. A guess from the shape alone: the caller checks that it gives `text`.
/// `None` for what isn't to be a number, whatever it would show: zeros in front, a whole number of more than 15 digits, a
/// plus sign, a zero with a minus and no decimals, a power without a sign or decimals (`1e5` is a code or a name).
pub(super) fn number_form(text: &str) -> Option<Cow<'static, str>> {
    let in_brackets = text.strip_prefix('(').and_then(|t| t.strip_suffix(')'));
    let body = in_brackets.unwrap_or_else(|| text.strip_prefix('-').unwrap_or(text));
    let negative = body.len() < text.len();
    if negative && (in_brackets.is_some() || !body.contains('.')) && !body.bytes().any(|b| matches!(b, b'1'..=b'9')) {
        return None;
    }
    let zero = !body.bytes().any(|b| matches!(b, b'1'..=b'9'));
    let digits = |s: &str| !s.is_empty() && s.bytes().all(|b| b.is_ascii_digit());
    let zero_in_front = |s: &str| s.len() > 1 && s.starts_with('0');
    if let Some((whole, part)) = body.split_once(' ') {
        let (a, b) = part.split_once('/')?;
        let fits = [whole, a, b].into_iter().all(|s| digits(s) && !zero_in_front(s)) && whole.len() <= MAX_DIGITS && a.len() <= 2 && b.len() <= 2;
        return (fits && in_brackets.is_none()).then(|| format!("# {}/{}", "?".repeat(a.len()), "?".repeat(b.len())).into());
    }
    let (dollar, body) = body.strip_prefix('$').map_or(("", body), |rest| ("\"$\"", rest));
    let (body, percent) = body.strip_suffix('%').map_or((body, ""), |rest| (rest, "%"));
    let (body, power) = body.split_once(['e', 'E']).map_or((body, None), |(n, power)| (n, Some((&body[n.len()..=n.len()], power))));
    let (whole, decimals) = body.split_once('.').map_or((body, None), |(whole, d)| (whole, Some(d)));
    let grouped = whole.contains(',');
    if !whole.bytes().all(|b| b.is_ascii_digit() || b == b',')
        || zero_in_front(whole)
        || whole.bytes().filter(u8::is_ascii_digit).count() > MAX_DIGITS && (decimals.is_none() || grouped)
        || decimals.is_some_and(|d| !digits(d) || d.len() > MAX_DECIMALS)
        || whole.is_empty() && decimals.is_none()
    {
        return None;
    }
    let power = match power {
        None => String::new(),
        Some((e, p)) => {
            let (sign, p) = match p.strip_prefix(['+', '-']) {
                Some(rest) => ('+', rest),
                None if decimals.is_some() => ('-', p),
                None => return None,
            };
            if !digits(p) || p.len() > 3 {
                return None;
            }
            format!("{e}{sign}{}", "0".repeat(p.len()))
        }
    };
    let plain = dollar.is_empty() && percent.is_empty() && power.is_empty() && in_brackets.is_none() && !grouped && !whole.is_empty();
    if plain && decimals.is_none_or(|d| !d.ends_with('0')) && !(negative && zero) {
        return Some(Cow::Borrowed("General"));
    }
    let whole = if grouped {
        "#,##0"
    } else if whole.is_empty() {
        "#"
    } else {
        "0"
    };
    let decimals = decimals.map_or(String::new(), |d| format!(".{}", "0".repeat(d.len())));
    let one = format!("{dollar}{whole}{decimals}{power}{percent}");
    Some(if in_brackets.is_some() { format!("{one};({one})") } else { one }.into())
}

/// `code` for a number that has `before` and `after` around it in its file (`a, 1.5`). They stand in the section for text,
/// which a number never uses: the cell shows and counts as without them, and only the text file gets them back.
/// `General` with a space in front is `General;-General;General;" "@`. As it was when the code would be too long.
pub(super) fn spaced(code: &str, before: &str, after: &str) -> String {
    let (more, less) = code.split_once(';').map_or_else(|| (code, format!("-{code}")), |(more, less)| (more, less.to_string()));
    let quoted = |s: &str| if s.is_empty() { String::new() } else { format!("\"{s}\"") };
    let own = format!("{more};{less};{more};{}@{}", quoted(before), quoted(after));
    if own.chars().count() > 255 || [before, after].iter().any(|s| s.contains(char::is_control)) { code.to_string() } else { own }
}

/// The format and the spaces before and after that [`spaced`] put together; `None` for any other format.
pub fn text_file_spaces(code: &str) -> Option<(String, &str, &str)> {
    let (rest, text) = code.rsplit_once(';')?;
    let (before, after) = text.split_once('@').filter(|_| text.len() > 1)?;
    let blank = |s: &str| s.is_empty() || s.len() > 2 && s.starts_with('"') && s.ends_with('"') && s.trim_matches('"').chars().all(char::is_whitespace);
    let [more, less, zero] = rest.split(';').collect::<Vec<_>>()[..] else { return None };
    if !blank(before) || !blank(after) || more != zero {
        return None;
    }
    let own = if less.strip_prefix('-') == Some(more) { more.to_string() } else { format!("{more};{less}") };
    Some((own, before.trim_matches('"'), after.trim_matches('"')))
}

/// The format with as many decimals as `text` has, for a plain number with more digits than it needs (`0.10000000000000001`).
pub(super) fn with_decimals(text: &str) -> Option<String> {
    let (_, decimals) = text.split_once('.')?;
    (decimals.len() <= MAX_DECIMALS).then(|| format!("0.{}", "0".repeat(decimals.len())))
}

/// The format of a measurement that no format writes back digit for digit, or `None` when `text` isn't clearly one: then
/// it stays text. A sum leaves out text without a word, so a number with decimals or a signed power stays the number it
/// is, and only its form changes: General, which has every digit the number holds (`12.5e-05` is `0.000125`).
pub(super) fn measured(text: &str, n: f64) -> Option<Cow<'static, str>> {
    let body = text.strip_prefix('-').unwrap_or(text);
    let (body, percent) = body.strip_suffix('%').map_or((body, false), |rest| (rest, true));
    let (number, power) = body.split_once(['e', 'E']).map_or((body, None), |(n, p)| (n, Some(p)));
    let (whole, decimals) = number.split_once('.').map_or((number, None), |(whole, d)| (whole, Some(d)));
    let digits = |s: &str| !s.is_empty() && s.bytes().all(|b| b.is_ascii_digit());
    let signed = power.is_some_and(|p| p.starts_with(['+', '-']));
    let clear = n.is_finite()
        && (digits(whole) || whole.is_empty() && decimals.is_some())
        && (whole.len() < 2 || !whole.starts_with('0'))
        && decimals.is_none_or(digits)
        && power.is_none_or(|p| digits(p.strip_prefix(['+', '-']).unwrap_or(p)))
        && (decimals.is_some() || signed)
        // Too small for a number: a zero would be another value.
        && (n != 0.0 || !number.bytes().any(|b| matches!(b, b'1'..=b'9')));
    if !clear {
        return None;
    }
    let shown = decimals.map_or(0, str::len).min(MAX_DECIMALS);
    Some(if percent && power.is_none() { format!("0.{}%", "0".repeat(shown)).into() } else { Cow::Borrowed("General") })
}
