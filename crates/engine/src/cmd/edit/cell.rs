use super::{
    Cell, CellRef, EngineError, Formula, Json, MAX_ROWS, RangeRef, Result, Session, StyleId, Value, bad, bool_param, cell_param_on, edit, json,
    locked_cell_error, str_param, target_range, target_ranges, target_sheet,
};

// ---------------------------------------------------------------- entry

/// Typing `=PY(` doesn't make a Python cell; this says what does.
pub(crate) const PY_FORMULA: &str = "Python cells are made with the python.set command (the code as `code`), not by typing =PY(…).";

/// Whether typing `input` into a cell enters a formula: `=…`, or `+…`/`-…` followed by a name or
/// a parenthesis (not a number), as Excel takes `+SUM(1)`.
pub(crate) fn is_formula_input(input: &str) -> bool {
    input.starts_with('=')
        || (input.len() > 1
            && (input.starts_with('+') || input.starts_with('-'))
            && gridcraft_core::parse::parse_number_text(input).is_none()
            && input.chars().nth(1).is_some_and(|c| c.is_ascii_alphabetic() || c == '('))
}

/// What typing `input` into a cell produces (constant or formula, plus an automatic number
/// format). Inherits the destination's cell, row or column style, including its number
/// format, before parsing. Errors when the formula can't be parsed.
pub(crate) fn input_to_cell(input: &str, sheet: usize, at: CellRef, wb: &mut gridcraft_model::Workbook) -> Result<Option<Cell>> {
    let mut style = wb.sheet(sheet).map(|sh| sh.style_id(at)).unwrap_or_default();
    // The spaces around a number of a text file, and how it is written there, go with that number.
    if let Some(own) = gridcraft_xlsx::text_file_own(wb.styles.get(style).num_fmt.as_str()) {
        style = wb.styles.derive(style, |s| s.num_fmt = gridcraft_model::NumFmt::new(&own));
    }
    if input.is_empty() {
        let c = Cell { value: Value::Empty, formula: None, style, py: None };
        return Ok(if c.is_blank() { None } else { Some(c) });
    }
    let fmt_is_text = wb.styles.get(style).num_fmt.as_str() == "@";
    if fmt_is_text {
        return Ok(Some(Cell { value: Value::text(input), formula: None, style, py: None }));
    }
    let is_formula = is_formula_input(input);
    if is_formula && gridcraft_model::python::is_py_formula(input) {
        return Err(EngineError::Other(PY_FORMULA.into()));
    }
    if is_formula {
        style = formula_style(wb, sheet, at, style);
        let body = input.strip_prefix('=').unwrap_or(input);
        let expr = wb.name_call_case(parse_typed_formula(body)?);
        check_arg_counts(&expr)?;
        let mut cell = Cell::formula(Formula::from_expr(expr));
        cell.style = style;
        // Formulas whose result is a date/time get a format from functions like TODAY().
        if wb.styles.get(style).num_fmt.as_str() == "General" {
            let f = cell.formula.as_ref().map(|f| f.text.to_ascii_uppercase()).unwrap_or_default();
            let auto = if f.starts_with("TODAY(")
                || f.starts_with("DATE(")
                || f.starts_with("EDATE(")
                || f.starts_with("EOMONTH(")
                || f.starts_with("WORKDAY(")
            {
                Some("m/d/yyyy")
            } else if f.starts_with("NOW(") {
                Some("m/d/yyyy h:mm")
            } else if f.starts_with("TIME(") {
                Some("h:mm AM/PM")
            } else {
                None
            };
            if let Some(code) = auto {
                let own = text_file_date(wb, sheet, at, code, None);
                cell.style = wb.styles.derive(style, |s| s.num_fmt = gridcraft_model::NumFmt::new(own.as_deref().unwrap_or(code)));
            }
        }
        return Ok(Some(cell));
    }
    let mut parsed = gridcraft_core::parse::parse_input(input, wb.date_system);
    // Like Excel's automatic percent entry: a bare number of 1 or more typed into a cell already
    // formatted as a percentage is a percent (3 -> 3%); smaller numbers are taken as fractions.
    if parsed.format.is_none()
        && !input.contains('%')
        && wb.styles.get(style).num_fmt.as_str().ends_with('%')
        && let Value::Number(n) = parsed.value
        && n.abs() >= 1.0
    {
        parsed.value = Value::Number(n / 100.0);
    }
    if wb.csv_date.is_some() && input.trim().len() > 15 && input.trim().bytes().all(|b| b.is_ascii_digit()) {
        // An account number, as the file's own are: a number would lose its last digits.
        return Ok(Some(Cell { value: Value::text(input), formula: None, style, py: None }));
    }
    if let Some(code) = parsed.format {
        let cur = wb.styles.get(style).num_fmt.as_str().to_string();
        // In a text file the format only says how the field was written: a date, a percentage or an amount of money typed
        // over `1.50` is what it is.
        let other_kind = wb.csv_date.is_some()
            && (crate::display::parsed(code).is_date() && !crate::display::parsed(&cur).is_date() || code.contains(['%', '$']) && digits_only(&cur));
        if cur == "General" || other_kind {
            let own = text_file_date(wb, sheet, at, code, Some(&parsed.value));
            style = wb.styles.derive(style, |s| s.num_fmt = gridcraft_model::NumFmt::new(own.as_deref().unwrap_or(code)));
        }
    }
    if wb.csv_date.is_some()
        && let Value::Number(n) = parsed.value
    {
        // Typed without a power over `1.5e-05`, or over a number with more digits than a cell shows: as it is typed.
        let old = wb.styles.get(style).num_fmt.as_str();
        let power = old.contains("e+") || old.contains("e-") || old.contains("E+") || old.contains("E-");
        let other = power && !input.contains(['e', 'E']) || crate::display::every_digit(n, old).is_some();
        let mut form = text_file_format(n, if other { "General" } else { old }, wb.date_system);
        // Another fraction than the old one: in its own form.
        if let Some(own) = parsed.format.filter(|own| own.contains('/') && old.contains('/') && form.as_deref() == Some("General")) {
            form = text_file_format(n, own, wb.date_system);
        }
        match form {
            Some(code) if code != wb.styles.get(style).num_fmt.as_str() => {
                style = wb.styles.derive(style, |s| s.num_fmt = gridcraft_model::NumFmt::new(&code))
            }
            Some(_) => {}
            None => parsed.value = Value::text(input),
        }
    }
    // Wrap text automatically when the input has line breaks (Alt+Enter).
    if input.contains('\n') && !wb.styles.get(style).align.wrap {
        style = wb.styles.derive(style, |s| s.align.wrap = true);
    }
    Ok(Some(Cell { value: parsed.value, formula: None, style, py: None }))
}

/// The format of a new date in a workbook read from a text file, where typed input would give it `code`: the form of
/// the nearest date above in its column, else below, else the file's own (`Workbook::csv_date`). Not the one of
/// whoever types: the file keeps only the text, and `3/4/2026` in a file of day-first dates is read back as 3 April.
/// `None` for anything but a date with a day, and for other workbooks.
fn text_file_date(wb: &gridcraft_model::Workbook, sheet: usize, at: CellRef, code: &str, value: Option<&Value>) -> Option<String> {
    let region = wb.csv_date.as_deref()?;
    if !code.contains('d') {
        return None;
    }
    let sh = wb.sheet(sheet)?;
    let date_at = |row: u32| {
        let cell = sh.cells.get(CellRef::new(row, at.col)).filter(|c| matches!(c.value, Value::Number(_)))?;
        let code = wb.styles.get(cell.style).num_fmt.as_str();
        gridcraft_xlsx::text_date_form(code).map(|date| (date.to_string(), code.to_string()))
    };
    let last = sh.used_range().map_or(0, |r| r.end.row);
    let (date, whole) = (0..at.row)
        .rev()
        .find_map(date_at)
        .or_else(|| (at.row.saturating_add(1)..=last).find_map(date_at))
        .unwrap_or_else(|| (region.to_string(), region.to_string()));
    if !code.contains('h') {
        return Some(date);
    }
    // With a time: as the column writes it, unless that would leave out seconds that were typed.
    let seconds = matches!(value, Some(Value::Number(n)) if (n * 1440.0 - (n * 1440.0).round()).abs() > 1e-3);
    if whole.contains('h') && (whole.contains("ss") || !seconds) {
        return Some(whole);
    }
    Some(format!("{date} {}", if seconds { "hh:mm:ss" } else { "hh:mm" }))
}

/// Whether a format gives digits only (`0.00`, `#,##0`, `# ?/?`, `# ??/16`, `0.0e-00`): no unit, date or words.
fn digits_only(code: &str) -> bool {
    code != "General" && code.bytes().all(|b| b"0#?,./ ()-;+eE".contains(&b) || b.is_ascii_digit() && code.contains('/'))
}

/// The format that a formula, a word or an empty cell has in place of a number of a text file: General where the old one only said
/// how many digits stood there (a third over `1.50` isn't `0.33`). A unit stays, and so does a format that hides digits of
/// the old number: that one a person chose.
pub(crate) fn formula_style(wb: &mut gridcraft_model::Workbook, sheet: usize, at: CellRef, style: StyleId) -> StyleId {
    let old = wb.sheet(sheet).and_then(|sh| sh.cell(at)).cloned();
    old.map_or(style, |old| after_number(wb, &old, style))
}

fn after_number(wb: &mut gridcraft_model::Workbook, old: &Cell, style: StyleId) -> StyleId {
    if wb.csv_date.is_none() || old.formula.is_some() || old.py.is_some() {
        return style;
    }
    let Value::Number(n) = old.value else { return style };
    let bare = |style: StyleId| {
        let code = wb.styles.get(style).num_fmt.as_str();
        gridcraft_xlsx::text_file_own(code).unwrap_or_else(|| code.to_string())
    };
    let code = bare(old.style);
    if bare(style) != code {
        return style;
    }
    let given = digits_only(&code) && text_file_format(n, &code, wb.date_system).as_ref() == Some(&code);
    let own = if given { "General" } else { code.as_str() };
    wb.styles.derive(style, |s| s.num_fmt = gridcraft_model::NumFmt::new(own))
}

/// A text file keeps what is shown, so a number that an edit wrote into a cell is shown whole, whichever command wrote it
/// (`2.555` pasted as a value over `1.50`): see [`text_file_format`]. A number that a cell of `old` already showed that way
/// was only moved or copied, with a format that a person chose, and stays.
pub(crate) fn show_written_numbers(old: &gridcraft_model::Workbook, wb: &mut gridcraft_model::Workbook) {
    if wb.csv_date.is_none() {
        return;
    }
    let mut writes: Vec<(usize, CellRef, StyleId, String, Option<u64>)> = Vec::new();
    for si in 0..wb.sheets.len() {
        let Some(after) = wb.sheets.get(si).cloned() else { continue };
        let Some(before) = old.sheet_index(&after.name).and_then(|i| old.sheets.get(i)) else { continue };
        if std::sync::Arc::ptr_eq(before, &after) {
            continue;
        }
        for c in before.cells.diff(&after.cells) {
            let Some(cell) = after.cell(c) else { continue };
            let was = before.cell(c);
            let code = wb.styles.get(cell.style).num_fmt.as_str().to_string();
            let bare = gridcraft_xlsx::text_file_own(&code);
            if cell.formula.is_some() || cell.py.is_some() {
                // Its result can be a word, which would show what the format holds.
                if let Some(own) = bare {
                    writes.push((si, c, cell.style, own, None));
                }
                continue;
            }
            let same = was.is_some_and(|was| was.formula.is_none() && was.value == cell.value);
            if same && (bare.is_none() || matches!(cell.value, Value::Number(_))) {
                continue;
            }
            let (own, moved) = match cell.value {
                Value::Number(n) => {
                    // What a text file has around or for a number goes with that number.
                    let form = bare.unwrap_or_else(|| code.clone());
                    (text_file_format(n, &form, wb.date_system).unwrap_or(form), Some(n.to_bits()))
                }
                _ => {
                    let style = was.map_or(cell.style, |was| after_number(wb, was, cell.style));
                    let own = wb.styles.get(style).num_fmt.as_str();
                    (gridcraft_xlsx::text_file_own(own).unwrap_or_else(|| own.to_string()), None)
                }
            };
            if own != code {
                writes.push((si, c, cell.style, own, moved));
            }
        }
    }
    if writes.iter().any(|w| w.4.is_some()) {
        let shown: std::collections::HashSet<(u64, &str)> = old
            .sheets
            .iter()
            .flat_map(|sh| sh.cells.iter())
            .filter_map(|(_, cell)| match cell.value {
                Value::Number(n) => Some((n.to_bits(), old.styles.get(cell.style).num_fmt.as_str())),
                _ => None,
            })
            .collect();
        writes.retain(|(_, _, style, _, moved)| moved.is_none_or(|n| !shown.contains(&(n, wb.styles.get(*style).num_fmt.as_str()))));
    }
    for (si, c, style, own, _) in writes {
        let style = wb.styles.derive(style, |s| s.num_fmt = gridcraft_model::NumFmt::new(&own));
        if let Some(cell) = wb.sheet_mut(si).and_then(|sh| sh.cells.get_mut(c)) {
            cell.style = style;
        }
    }
}

/// `wb` read from a text file, for a place that isn't one: without what its formats hold of how that file writes a number.
/// `None` when they hold nothing.
pub(crate) fn without_text_file_forms(wb: &gridcraft_model::Workbook) -> Option<gridcraft_model::Workbook> {
    let holds = |style: &gridcraft_model::Style| gridcraft_xlsx::text_file_own(style.num_fmt.as_str()).is_some();
    if wb.csv_date.is_none() || !wb.styles.iter().any(|(_, style)| holds(style)) {
        return None;
    }
    let mut plain = wb.clone();
    plain.styles.change_number_formats(gridcraft_xlsx::text_file_own);
    Some(plain)
}

/// The format a typed number gets in a workbook read from a text file, which keeps only what is shown: `code` when that
/// shows the whole number, else the same with more decimals (2.555 typed over `1.50`), else General. A time gets seconds
/// and three decimals of them when it has them; `None` when it has more, and only the text itself keeps them.
fn text_file_format(n: f64, code: &str, sys: gridcraft_core::DateSystem) -> Option<String> {
    let _scope = gridcraft_core::parse::LocaleScope::text_file();
    if crate::display::parsed(code).is_date() {
        let ms = n * 86_400_000.0;
        let has_part_of = |unit: f64| (ms / unit - (ms / unit).round()).abs() * unit > 0.05;
        let mut own = code.to_string();
        if has_part_of(60_000.0) && !own.contains("ss") {
            own = own.replacen(":mm", ":mm:ss", 1);
        }
        if has_part_of(1000.0) && !own.contains(".0") {
            own = own.replacen("ss", "ss.000", 1);
        }
        return (!has_part_of(1.0) || !own.contains("ss")).then_some(own);
    }
    // Whether it is read back as another number, in the 15 digits that a cell shows (0.1 + 0.2 is 0.30); a format that doesn't show a number at all is somebody's own.
    let loses = |code: &str| {
        let shown = crate::display::text_file_text(&Value::Number(n), code, sys);
        // Text in the file: a fraction shorter than its format, which has spaces in and around it, and a whole number of
        // more than 15 digits, with commas (`1,000`) or without decimals (`12%`).
        let whole = shown.split('.').next().unwrap_or_default().bytes().filter(u8::is_ascii_digit).count();
        code.contains('/') && (shown.trim() != shown || shown.contains("  "))
            || whole > 15 && !shown.contains(['e', 'E']) && (shown.contains(',') || !shown.contains('.') || shown.ends_with('.'))
            || matches!(gridcraft_core::parse::parse_input(&shown, sys).value, Value::Number(m) if format!("{m:.14e}") != format!("{n:.14e}"))
    };
    if code == "General" {
        return Some(gridcraft_xlsx::plain_form(n).into());
    }
    let mut own = code.to_string();
    for _ in 0..15 {
        if !loses(&own) {
            return Some(own);
        }
        if own.contains('/') {
            break;
        }
        own = crate::cmd::format::adjust_decimals(&own, &Value::Number(n), 1);
    }
    Some(gridcraft_xlsx::plain_form(n).into())
}

/// Like [`input_to_cell`] for what a person types into a cell: a formula that can't be entered
/// (it doesn't parse, or a function has the wrong number of arguments) is kept as typed and shows
/// `#ERROR!`, as in Google Sheets, instead of being refused. Paste, find and replace and the other
/// callers of `input_to_cell` still refuse it.
pub(crate) fn typed_input_to_cell(input: &str, sheet: usize, at: CellRef, wb: &mut gridcraft_model::Workbook) -> Result<Option<Cell>> {
    match input_to_cell(input, sheet, at, wb) {
        // Only text starting with `=` is kept as a broken formula. A leading `+`/`-` that is
        // neither a formula nor a number ("-don't do it") stays the plain text it was typed as.
        Err(_) if input.starts_with('+') || input.starts_with('-') => {
            let style = wb.sheet(sheet).map(|sh| sh.style_id(at)).unwrap_or_default();
            Ok(Some(Cell { value: Value::text(input), formula: None, style, py: None }))
        }
        Err(_) if is_formula_input(input) && !gridcraft_model::python::is_py_formula(input) => {
            let style = wb.sheet(sheet).map(|sh| sh.style_id(at)).unwrap_or_default();
            let mut cell = Cell::formula(Formula::new(input.strip_prefix('=').unwrap_or(input)));
            cell.style = style;
            Ok(Some(cell))
        }
        r => r,
    }
}

/// Why a formula can't be entered, in Sheets' words (`Formula parse error.` plus the reason), or
/// `None` when it can. `formula` is the cell's formula text, with or without the `=`.
pub fn formula_problem(formula: &str) -> Option<String> {
    let body = formula.strip_prefix('=').unwrap_or(formula);
    match parse_typed_formula(body) {
        Err(EngineError::Other(m)) => {
            Some(format!("Formula parse error. {}.", m.strip_prefix("There's a problem with this formula: ").unwrap_or(&m).trim_end_matches('.')))
        }
        Err(e) => Some(format!("Formula parse error. {e}")),
        Ok(expr) => check_arg_counts(&expr).err().map(|e| format!("Wrong number of arguments. {e}.")),
    }
}

/// Parses a formula as it is typed (without the `=`). Excel closes missing parentheses for you,
/// and refuses a formula that still doesn't parse.
pub(crate) fn parse_typed_formula(body: &str) -> Result<gridcraft_formula::Expr> {
    // Excel closes missing parentheses for you.
    let parsed = gridcraft_formula::parse_closing_parens(body, gridcraft_formula::parse);
    parsed.map_err(|e| EngineError::Other(format!("There's a problem with this formula: {e}")))
}

/// Like Excel, a formula that calls a built-in function with too few or too many arguments is
/// refused when it's entered, rather than stored to show `#VALUE!`. Functions the registry doesn't
/// hold (special forms like LET, LAMBDA, OFFSET, INDIRECT, SUBTOTAL), defined LAMBDA names and
/// unknown functions are skipped.
pub(crate) fn check_arg_counts(expr: &gridcraft_formula::Expr) -> Result<()> {
    let mut bad = None;
    expr.walk(&mut |e| {
        if bad.is_none()
            && let gridcraft_formula::Expr::Call(name, args) = e
            && let Some(spec) = gridcraft_functions::lookup(name)
            && !spec.accepts(args.len())
        {
            let few = args.len() < spec.min_args;
            bad = Some(format!("{} has too {} arguments. Use {}", spec.name, if few { "few" } else { "many" }, spec.signature));
        }
    });
    match bad {
        Some(msg) => Err(EngineError::Other(msg)),
        None => Ok(()),
    }
}

pub(super) fn cell_set(s: &mut Session, p: &Json) -> Result<Json> {
    let sheet = target_sheet(s, p)?;
    let at = match cell_param_on(s, p, "cell", sheet)? {
        Some(c) => c,
        None => s.doc()?.selection.active,
    };
    // Both spellings take a string, number or boolean, as typed (#697).
    let input = p.get("input").or_else(|| p.get("value")).map(json_to_input).ok_or_else(|| bad("cell.set", "missing `input` (or `value`)"))?;
    let array = bool_param(p, "array").unwrap_or(false);
    // Typed into a cell by a person: a formula that can't be read is kept (`#ERROR!`), not refused.
    let keep_broken = bool_param(p, "keepBroken").unwrap_or(false);
    let enter = |input: &str, sheet, at, wb: &mut gridcraft_model::Workbook| {
        if keep_broken { typed_input_to_cell(input, sheet, at, wb) } else { input_to_cell(input, sheet, at, wb) }
    };
    let d = s.doc()?;
    if let Some(sh) = d.wb.sheet(sheet)
        && sh.is_protected()
        && d.wb.styles.get(sh.style_id(at)).protection.locked
        && let Some(m) = locked_cell_error(sh, at, &d.unlocked_ranges)
    {
        return Err(EngineError::Other(m));
    }
    let active_sheet = s.doc()?.wb.active_sheet();
    edit(s, |cx| {
        if array {
            // Legacy Ctrl+Shift+Enter array formula over the selection, when the selection holds
            // the cell; a cell elsewhere (or on another sheet) gets a one-cell array.
            let selected = cx.sel.current();
            let range = if sheet == active_sheet && selected.contains(at) { selected } else { RangeRef::cell(at) };
            // A table header can't hold an array's value, and a table resizes under it.
            if !range.is_single() && cx.wb.sheet(sheet).is_some_and(|sh| sh.tables.iter().any(|t| t.range.intersects(&range))) {
                return Err(EngineError::Other("Multi-cell array formulas aren't allowed in tables.".into()));
            }
            let mut cell = enter(&input, sheet, range.start, &mut cx.wb)?.unwrap_or_default();
            if let Some(f) = cell.formula.as_mut() {
                std::sync::Arc::make_mut(f).array = Some(range);
            }
            let sh = cx.sheet_mut(sheet)?;
            // The array takes the whole range: other cells in it lose their contents.
            for c in range.iter().skip(1).take(1_000_000) {
                if let Some(old) = sh.cells.get(c).filter(|x| x.has_content()) {
                    let style = old.style;
                    sh.set_cell(c, Cell { style, ..Cell::default() });
                }
            }
            sh.set_cell(range.start, cell);
            cx.touch(sheet, range.start);
            return Ok(Json::Null);
        }
        let cell = enter(&input, sheet, at, &mut cx.wb)?;
        let sh = cx.sheet_mut(sheet)?;
        match cell {
            Some(c) => sh.set_cell(at, c),
            None => {
                sh.remove_cell(at);
            }
        }
        crate::cmd::data::grow_autofilter(sh, at);
        cx.touch(sheet, at);
        Ok(Json::Null)
    })?;
    let v = s.doc()?.wb.sheet(sheet).map(|sh| sh.value(at)).unwrap_or_default();
    Ok(json!({"cell": at.a1(), "value": v.display()}))
}

pub(crate) fn json_to_input(v: &Json) -> String {
    match v {
        Json::Null => String::new(),
        Json::Bool(b) => {
            if *b {
                "TRUE".into()
            } else {
                "FALSE".into()
            }
        }
        Json::Number(n) => n.to_string(),
        Json::String(s) => s.clone(),
        other => other.to_string(),
    }
}

/// How many converted strings `range.setValues` reports back, and how much of each input and
/// stored text: the report is a diagnostic, so a big write must not put a second copy of its data
/// in the result.
const MAX_REPORTED_CONVERSIONS: usize = 20;
const MAX_REPORTED_CHARS: usize = 32;

/// `text` cut to [`MAX_REPORTED_CHARS`] characters for the conversion report, with `…` when it was
/// cut. Counting characters keeps a multi-byte input whole.
fn clipped(text: &str) -> String {
    let mut out: String = text.chars().take(MAX_REPORTED_CHARS).collect();
    if out.len() < text.len() {
        out.push('…');
    }
    out
}

pub(super) fn range_set_values(s: &mut Session, p: &Json) -> Result<Json> {
    let sheet = target_sheet(s, p)?;
    let start = target_range(s, p)?.start;
    let Some(rows) = p.get("values").and_then(Json::as_array) else { return Err(bad("range.setValues", "missing `values` (array of rows)")) };
    // A string is run through typed input by default, which reads it with en-US rules: a caller
    // sending "05.04.2026" from a dd.mm.yyyy export got 4 May, and "2.500" became 2.5, in silence
    // (#2255). `parse: false` stores a string as the text it is; numbers, booleans and formulas
    // are unaffected either way.
    let parse = match p.get("parse") {
        None | Some(Json::Null) => true,
        Some(Json::Bool(b)) => *b,
        Some(other) => return Err(bad("range.setValues", format!("parse {other}: true or false"))),
    };
    if rows.len() > MAX_ROWS as usize {
        return Err(bad("range.setValues", "too many rows"));
    }
    let mut count = 0;
    // The strings typed input read as something other than the text given, for the result: a
    // caller can notice a "05.04.2026" that became a date without reading the file back (#2255).
    let mut converted: Vec<(CellRef, String)> = Vec::new();
    let mut converted_count = 0;
    edit(s, |cx| {
        for (ri, row) in rows.iter().enumerate() {
            let cols: Vec<&Json> = match row.as_array() {
                Some(a) => a.iter().collect(),
                None => vec![row],
            };
            for (ci, v) in cols.iter().enumerate() {
                let Some(at) = start.offset(ri as i64, ci as i64) else { continue };
                let input = json_to_input(v);
                let cell = match v {
                    Json::Number(n) => Some(Cell {
                        value: Value::number(n.as_f64().unwrap_or(0.0)),
                        formula: None,
                        style: cx.wb.sheet(sheet).map(|sh| sh.style_id(at)).unwrap_or_default(),
                        py: None,
                    }),
                    Json::Bool(b) => Some(Cell {
                        value: Value::Bool(*b),
                        formula: None,
                        style: cx.wb.sheet(sheet).map(|sh| sh.style_id(at)).unwrap_or_default(),
                        py: None,
                    }),
                    // Text as given: no date or number reading, and a leading `'` is part of the
                    // text rather than the marker that makes it text. A formula is still a
                    // formula, which is what the ticket asks for and what `=` means in a cell.
                    Json::String(text) if !parse && !text.starts_with('=') => {
                        if text.is_empty() {
                            // An empty string clears the cell, as `null` and the default path do:
                            // an empty text cell is not blank, and a script clearing cells with
                            // `""` would leave cells `COUNTA` counts. The cell keeps its formatting.
                            input_to_cell("", sheet, at, &mut cx.wb)?
                        } else {
                            let mut style = cx.wb.sheet(sheet).map(|sh| sh.style_id(at)).unwrap_or_default();
                            // Line breaks still turn on Wrap Text, as typed input does.
                            if text.contains('\n') && !cx.wb.styles.get(style).align.wrap {
                                style = cx.wb.styles.derive(style, |s| s.align.wrap = true);
                            }
                            Some(Cell { value: Value::Text(text.as_str().into()), formula: None, style, py: None })
                        }
                    }
                    _ => input_to_cell(&input, sheet, at, &mut cx.wb)?,
                };
                // A string that became a formula was written as one (`=`), which is deliberate;
                // only a number (dates and times included), boolean or error is a reading of the
                // string and worth reporting.
                if let Some(c) = &cell
                    && matches!(v, Json::String(_))
                    && c.formula.is_none()
                    && matches!(c.value, Value::Number(_) | Value::Bool(_) | Value::Error(_))
                {
                    converted_count += 1;
                    if converted.len() < MAX_REPORTED_CONVERSIONS {
                        converted.push((at, input.clone()));
                    }
                }
                let sh = cx.sheet_mut(sheet)?;
                match cell {
                    Some(c) => sh.set_cell(at, c),
                    None => {
                        sh.remove_cell(at);
                    }
                }
                crate::cmd::data::grow_autofilter(sh, at);
                cx.touch(sheet, at);
                count += 1;
            }
        }
        Ok(())
    })?;
    let d = s.doc()?;
    let reported: Vec<Json> =
        d.wb.sheet(sheet)
            .map(|sh| {
                converted
                .iter()
                .map(|(at, input)| json!({"cell": at.a1(), "input": clipped(input), "stored": clipped(&crate::display::cell_text(&d.wb, sh, *at))}))
                .collect()
            })
            .unwrap_or_default();
    Ok(json!({"cells": count, "convertedCount": converted_count, "converted": reported}))
}

pub(super) fn range_fill(s: &mut Session, p: &Json) -> Result<Json> {
    let sheet = target_sheet(s, p)?;
    let ranges = target_ranges(s, p)?;
    let input = str_param(p, "input").unwrap_or("").to_string();
    let origin = s.doc()?.selection.active;
    edit(s, |cx| {
        // Each cell gets what typing the input there gives: the automatic number format where
        // it's General, its own format otherwise, text where it's Text. That depends only on
        // the cell's style, so the input is parsed once per style.
        let mut by_style: std::collections::HashMap<StyleId, Option<Cell>> = std::collections::HashMap::new();
        for r in &ranges {
            if r.count() > 2_000_000 {
                return Err(bad("range.fill", "range too large"));
            }
            let skip = cx.wb.sheet(sheet).map(|sh| super::filtered_rows(sh, *r)).unwrap_or_default();
            for at in r.iter() {
                if skip.contains(&at.row) {
                    continue;
                }
                let style = cx.wb.sheet(sheet).map(|sh| sh.style_id(at)).unwrap_or_default();
                let base = match by_style.get(&style) {
                    Some(c) => c.clone(),
                    None => {
                        let c = input_to_cell(&input, sheet, at, &mut cx.wb)?;
                        by_style.insert(style, c.clone());
                        c
                    }
                };
                let mut cell = base.unwrap_or_default();
                if let Some(f) = &cell.formula
                    && let Some(e) = f.expr()
                {
                    let shifted = gridcraft_formula::adjust::shift_relative(e, at.row as i64 - origin.row as i64, at.col as i64 - origin.col as i64);
                    cell.formula = Some(std::sync::Arc::new(Formula::from_expr(shifted)));
                }
                let sh = cx.sheet_mut(sheet)?;
                sh.set_cell(at, cell);
                crate::cmd::data::grow_autofilter(sh, at);
                cx.touch(sheet, at);
            }
        }
        Ok(Json::Null)
    })
}
