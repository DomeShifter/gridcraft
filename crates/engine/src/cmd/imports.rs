//! IMPORTRANGE's data (StarSheets 0112): the commands a host application uses to see which
//! imports a workbook's formulas ask for and to deliver their snapshots. See
//! `gridcraft_model::imports` for why a formula never fetches by itself.

use std::collections::BTreeMap;
use std::sync::Arc;

use gridcraft_core::{Array, CellError, Value};
use gridcraft_formula::Expr;
use gridcraft_model::{IMPORT_MAX_CELLS, ImportError, ImportKey, ImportState, Workbook};
use serde_json::{Value as Json, json};

use super::{CommandSpec, DocState, Key, Result, Session, bad, bool_param, cmd, commit, has_doc, str_param};

/// Longest text one imported cell may hold (as any cell).
const MAX_TEXT: usize = 32_767;
/// Most cells `imports.list` names per import.
const LIST_CELLS: usize = 20;

fn calls_importrange(e: &Expr) -> bool {
    let mut found = false;
    e.walk(&mut |x| found |= matches!(x, Expr::Call(n, _) if n.eq_ignore_ascii_case("IMPORTRANGE")));
    found
}

/// Every cell whose formula calls IMPORTRANGE.
pub(crate) fn import_cells(wb: &Workbook) -> Vec<Key> {
    let mut out = Vec::new();
    for (si, sheet) in wb.sheets.iter().enumerate() {
        for (c, cell) in sheet.cells.iter() {
            if cell.formula.as_ref().and_then(|f| f.with_expr(calls_importrange)) == Some(true) {
                out.push((si, c));
            }
        }
    }
    out
}

/// The imports the workbook's formulas ask for, each with the cells that ask. An argument that
/// is not plain text is worked out as the cell would (a reference to a cell holding the link).
/// A call whose arguments can never name an import (see `ImportKey::new`) asks for nothing.
pub(crate) fn wanted(wb: &Workbook) -> BTreeMap<ImportKey, Vec<Key>> {
    let mut out: BTreeMap<ImportKey, Vec<Key>> = BTreeMap::new();
    for (si, c) in import_cells(wb) {
        let Some(expr) = wb.sheet(si).and_then(|s| s.cell(c)).and_then(|cell| cell.formula.as_ref()).and_then(|f| f.expr_arc()) else { continue };
        expr.walk(&mut |x| {
            let Expr::Call(n, args) = x else { return };
            let [source, range] = args.as_slice() else { return };
            if !n.eq_ignore_ascii_case("IMPORTRANGE") {
                return;
            }
            let text = |e: &Expr| match gridcraft_calc::evaluate_expr(wb, si, c, e) {
                Value::Text(t) => Some(t),
                Value::Array(a) => match a.data.first() {
                    Some(Value::Text(t)) => Some(t.clone()),
                    _ => None,
                },
                _ => None,
            };
            if let (Some(s), Some(r)) = (text(source), text(range))
                && let Some(key) = ImportKey::new(&s, &r)
            {
                let cells = out.entry(key).or_default();
                if !cells.contains(&(si, c)) {
                    cells.push((si, c));
                }
            }
        });
    }
    out
}

/// `imports.list`: what the formulas ask for and what the workbook holds for each.
fn list(s: &mut Session, p: &Json) -> Result<Json> {
    let d = s.doc()?;
    let wb = &d.wb;
    let only_waiting = bool_param(p, "waiting").unwrap_or(false);
    let wanted = wanted(wb);
    let mut imports = Vec::new();
    for (key, cells) in &wanted {
        let state = wb.imports.get(key);
        if only_waiting && state.is_some() {
            continue;
        }
        let names: Vec<String> =
            cells.iter().take(LIST_CELLS).filter_map(|(si, c)| wb.sheet(*si).map(|sh| format!("{}!{}", sh.name, c.a1()))).collect();
        let mut o = json!({"source": key.source, "range": key.range, "cells": names});
        match state {
            None => o["state"] = json!("waiting"),
            Some(ImportState::Snapshot(a)) => {
                o["state"] = json!("ready");
                o["rows"] = json!(a.rows);
                o["cols"] = json!(a.cols);
            }
            Some(ImportState::Error(e)) => {
                o["state"] = json!("error");
                o["error"] = json!(e.name());
            }
        }
        imports.push(o);
    }
    // Held but no longer asked for (the formula was deleted or changed): the host may clear them.
    let unused: Vec<Json> =
        wb.imports.iter().filter(|i| !wanted.contains_key(&i.key)).map(|i| json!({"source": i.key.source, "range": i.key.range})).collect();
    Ok(json!({"imports": imports, "unused": unused}))
}

fn snapshot_value(v: &Json) -> std::result::Result<Value, String> {
    Ok(match v {
        Json::Null => Value::Empty,
        Json::Bool(b) => Value::Bool(*b),
        Json::Number(n) => n.as_f64().filter(|f| f.is_finite()).map(Value::number).ok_or("a number that is not finite")?,
        Json::String(t) if t.is_empty() => Value::Empty,
        Json::String(t) if t.chars().count() > MAX_TEXT => return Err(format!("a text longer than {MAX_TEXT} characters")),
        Json::String(t) => Value::text(t.as_str()),
        Json::Object(o) => match o.get("error").and_then(Json::as_str).and_then(CellError::parse) {
            Some(e) if o.len() == 1 => Value::Error(e),
            _ => return Err("an object that is not {\"error\": \"#N/A\"}".into()),
        },
        Json::Array(_) => return Err("a list inside a row".into()),
    })
}

/// The grid in `values` (a list of rows; short rows are filled with empty cells).
fn snapshot(values: &Json) -> std::result::Result<Array, String> {
    let rows = values.as_array().ok_or("values must be a list of rows")?;
    let mut cols = 0;
    for r in rows {
        cols = cols.max(r.as_array().ok_or("each row of values must be a list")?.len());
    }
    if rows.is_empty() || cols == 0 {
        return Err("values holds no cells".into());
    }
    let cells = rows.len().checked_mul(cols).filter(|n| *n <= IMPORT_MAX_CELLS);
    let Some(cells) = cells else {
        return Err(format!("an import holds at most {IMPORT_MAX_CELLS} cells; this one is {} rows by {cols} columns", rows.len()));
    };
    let mut data = Vec::with_capacity(cells);
    for r in rows {
        let r = r.as_array().map(Vec::as_slice).unwrap_or_default();
        for v in r {
            data.push(snapshot_value(v)?);
        }
        data.resize(data.len() + cols - r.len(), Value::Empty);
    }
    Array::new(rows.len(), cols, data).ok_or_else(|| "values is not a grid".to_string())
}

/// `imports.set`: stores a snapshot or an error for one import, or forgets it, and recalculates
/// the formulas that show it and what depends on them. Not an undo step (the data is another
/// file's, not an edit), and [`keep_imports`] carries it across undo and redo.
fn set(s: &mut Session, p: &Json) -> Result<Json> {
    const ID: &str = "imports.set";
    let (Some(source), Some(range)) = (str_param(p, "source"), str_param(p, "range")) else { return Err(bad(ID, "needs source and range")) };
    let key = ImportKey::new(source, range).ok_or_else(|| bad(ID, "source is empty or range is not a range such as Sheet1!A1:C10"))?;
    let given = [p.get("values").is_some(), p.get("error").is_some(), bool_param(p, "clear") == Some(true)];
    if given.iter().filter(|g| **g).count() != 1 {
        return Err(bad(ID, "needs exactly one of values, error and clear: true"));
    }
    let state = if let Some(values) = p.get("values") {
        Some(ImportState::Snapshot(Arc::new(snapshot(values).map_err(|m| bad(ID, m))?)))
    } else if let Some(e) = p.get("error") {
        let e = e.as_str().and_then(ImportError::parse);
        let names = ImportError::ALL.map(ImportError::name).join(", ");
        Some(ImportState::Error(e.ok_or_else(|| bad(ID, format!("error must be one of {names}")))?))
    } else {
        None
    };
    let d = s.doc_mut()?;
    let mut imports = d.wb.imports.clone();
    if !imports.set(key, state).map_err(|m| bad(ID, m))? {
        return Ok(json!({"changed": false}));
    }
    let cells = commit(d, None, |cx| {
        cx.wb.imports = imports;
        // The values come from the host, whatever protection the sheets showing them have.
        cx.protection_checked = true;
        cx.changed = import_cells(&cx.wb);
        Ok(cx.changed.len())
    })?;
    d.revision += 1;
    Ok(json!({"changed": true, "cells": cells}))
}

/// Undo and redo bring back an earlier workbook, but imports are not edits: the workbook keeps
/// the imports it has now, and the formulas showing them are recalculated if those differ from
/// what the earlier workbook held. Call after the graph was rebuilt for `d.wb`.
pub(crate) fn keep_imports(now: &Workbook, d: &mut DocState) {
    if now.imports == d.wb.imports {
        return;
    }
    let wb = Arc::make_mut(&mut d.wb);
    wb.imports = now.imports.clone();
    let cells = import_cells(wb);
    if !cells.is_empty() {
        d.calc.cells_changed(wb, &cells);
    }
}

pub fn specs() -> Vec<CommandSpec> {
    vec![
        cmd!(
            query "imports.list",
            "List Imports",
            [],
            None,
            "{waiting?: bool} (the imports IMPORTRANGE formulas ask for: source, range, state waiting|ready|error, the cells asking; waiting: true lists only those with no data yet)",
            has_doc,
            list
        ),
        cmd!(
            noundo "imports.set",
            "Set Import",
            [],
            None,
            "{source, range, values: [[…]] | error: needsAccess|notFound|badRange|tooLarge|circular | clear: true} (the data IMPORTRANGE(source, range) shows; a cell is null, a number, a text, true/false or {error: \"#N/A\"}; at most 50000 cells and 50 imports)",
            has_doc,
            set
        ),
    ]
}
