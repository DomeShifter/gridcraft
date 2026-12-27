//! How a number in a text file is written: its number format, so that it goes back the way it came.
use std::borrow::Cow;

/// Digits of a whole number that is still a number; a longer one is an account or a card, and would lose its last ones.
const MAX_DIGITS: usize = 15;
/// Decimals a number format can show.
const MAX_DECIMALS: usize = 30;

/// The number format that shows a number the way `text` writes it: `1.50` is `0.00`, `1,000` is `#,##0`, `($5.00)` is
/// `"$"0.00;("$"0.00)`, `3 7/16` is `# ?/??`. A guess from the shape alone: the caller checks that it gives `text`.
/// `None` for what isn't to be a number, whatever it would show: zeros in front, more than 15 digits, a plus sign, a
/// zero with a minus.
pub(super) fn number_form(text: &str) -> Option<Cow<'static, str>> {
    let in_brackets = text.strip_prefix('(').and_then(|t| t.strip_suffix(')'));
    let body = in_brackets.unwrap_or_else(|| text.strip_prefix('-').unwrap_or(text));
    let negative = body.len() < text.len();
    if negative && !body.bytes().any(|b| matches!(b, b'1'..=b'9')) {
        return None;
    }
    let digits = |s: &str| !s.is_empty() && s.bytes().all(|b| b.is_ascii_digit());
    let zero_in_front = |s: &str| s.len() > 1 && s.starts_with('0');
    if let Some((whole, part)) = body.split_once(' ') {
        let (a, b) = part.split_once('/')?;
        let fits = [whole, a, b].into_iter().all(|s| digits(s) && !zero_in_front(s)) && whole.len() <= MAX_DIGITS && a.len() <= 2 && b.len() <= 2;
        return (fits && in_brackets.is_none()).then(|| format!("# {}/{}", "?".repeat(a.len()), "?".repeat(b.len())).into());
    }
    let (dollar, body) = body.strip_prefix('$').map_or(("", body), |rest| ("\"$\"", rest));
    let (body, percent) = body.strip_suffix('%').map_or((body, ""), |rest| (rest, "%"));
    let (body, power) = body.split_once('E').map_or((body, None), |(n, power)| (n, Some(power)));
    let (whole, decimals) = body.split_once('.').map_or((body, None), |(whole, d)| (whole, Some(d)));
    let grouped = whole.contains(',');
    if !whole.bytes().all(|b| b.is_ascii_digit() || b == b',')
        || zero_in_front(whole)
        || whole.bytes().filter(u8::is_ascii_digit).count() > MAX_DIGITS
        || decimals.is_some_and(|d| !digits(d) || d.len() > MAX_DECIMALS)
        || whole.is_empty() && decimals.is_none()
    {
        return None;
    }
    let power = match power {
        None => String::new(),
        Some(p) => {
            let p = p.strip_prefix(['+', '-']).filter(|p| digits(p) && p.len() <= 3)?;
            format!("E+{}", "0".repeat(p.len()))
        }
    };
    let plain = dollar.is_empty() && percent.is_empty() && power.is_empty() && in_brackets.is_none() && !grouped && !whole.is_empty();
    if plain && decimals.is_none_or(|d| !d.ends_with('0')) {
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
