//! IMPORTRANGE (StarSheets 0112): the function shows what `imports.set` delivered; nothing is
//! fetched by the engine.

use gridcraft_core::{CellError, Value};
use gridcraft_model::{IMPORT_MAX_CELLS, IMPORT_MAX_COUNT, ImportError};
use serde_json::{Value as Json, json};

use super::{s, v};
use crate::Session;

const FILE: &str = "https://example.org/?file=abc123";
fn ref_err() -> Value {
    Value::Error(CellError::Ref)
}

fn set(s: &mut Session, cell: &str, input: &str) {
    s.execute("cell.set", json!({"cell": cell, "input": input})).unwrap();
}

fn list(s: &mut Session, p: Json) -> Json {
    s.execute("imports.list", p).unwrap()
}

fn deliver(s: &mut Session, range: &str, values: Json) -> Json {
    s.execute("imports.set", json!({"source": FILE, "range": range, "values": values})).unwrap()
}

#[test]
fn a_waiting_import_shows_ref_and_is_listed_as_waiting() {
    let mut s = s();
    set(&mut s, "A1", &format!("=IMPORTRANGE(\"{FILE}\", \"Sheet1!A1:B2\")"));
    set(&mut s, "D1", "=SUM(A1:B2)");
    assert_eq!(v(&s, "A1"), ref_err());
    assert_eq!(v(&s, "D1"), ref_err());
    let l = list(&mut s, json!({"waiting": true}));
    assert_eq!(l["imports"], json!([{"source": FILE, "range": "Sheet1!A1:B2", "state": "waiting", "cells": ["Sheet1!A1"]}]));
    assert_eq!(l["unused"], json!([]));
}

#[test]
fn a_snapshot_fills_the_cells_and_recalculates_what_depends_on_them() {
    let mut s = s();
    set(&mut s, "A1", &format!("=IMPORTRANGE(\"{FILE}\", \"Sheet1!A1:B2\")"));
    set(&mut s, "D1", "=SUM(A1:B2)");
    set(&mut s, "D2", "=D1*2");
    set(&mut s, "D3", "=COUNTBLANK(A1:B2)");
    let r = deliver(&mut s, "Sheet1!A1:B2", json!([[1, "two"], [3.5]]));
    assert_eq!(r, json!({"changed": true, "cells": 1}));
    assert_eq!(v(&s, "A1"), Value::number(1.0));
    assert_eq!(v(&s, "B1"), Value::text("two"));
    assert_eq!(v(&s, "A2"), Value::number(3.5));
    assert!(v(&s, "B2").is_empty(), "a short row is filled with empty cells, which stay blank");
    assert_eq!(v(&s, "D1"), Value::number(4.5));
    assert_eq!(v(&s, "D2"), Value::number(9.0));
    assert_eq!(v(&s, "D3"), Value::number(1.0));
    assert_eq!(list(&mut s, json!({"waiting": true}))["imports"], json!([]));
    assert_eq!(list(&mut s, json!({}))["imports"][0]["state"], json!("ready"));
    assert_eq!(list(&mut s, json!({}))["imports"][0]["rows"], json!(2));

    // A refresh with other values (and another shape) replaces the block and its dependents.
    deliver(&mut s, "Sheet1!A1:B2", json!([[10], [20], [true], [{"error": "#DIV/0!"}]]));
    assert_eq!(v(&s, "A2"), Value::number(20.0));
    assert_eq!(v(&s, "A3"), Value::Bool(true));
    assert_eq!(v(&s, "A4"), Value::Error(CellError::Div0));
    assert!(v(&s, "B1").is_empty(), "the old second column is gone");
    assert_eq!(v(&s, "D1"), Value::number(30.0));
    assert_eq!(v(&s, "D2"), Value::number(60.0));
    // The same values again change nothing.
    assert_eq!(deliver(&mut s, "Sheet1!A1:B2", json!([[10], [20], [true], [{"error": "#DIV/0!"}]])), json!({"changed": false}));
    // Forgetting the import makes it wait again.
    s.execute("imports.set", json!({"source": FILE, "range": "Sheet1!A1:B2", "clear": true})).unwrap();
    assert_eq!(v(&s, "A1"), ref_err());
    assert_eq!(v(&s, "D2"), ref_err());
    assert_eq!(list(&mut s, json!({"waiting": true}))["imports"].as_array().unwrap().len(), 1);
}

#[test]
fn one_cell_imports_and_arguments_from_cells_work() {
    let mut s = s();
    set(&mut s, "F1", FILE);
    set(&mut s, "F2", "Data!C3");
    set(&mut s, "A1", "=IMPORTRANGE(F1, F2)+1");
    assert_eq!(list(&mut s, json!({}))["imports"], json!([{"source": FILE, "range": "Data!C3", "state": "waiting", "cells": ["Sheet1!A1"]}]));
    deliver(&mut s, "Data!C3", json!([[41]]));
    assert_eq!(v(&s, "A1"), Value::number(42.0));
    // Two formulas asking for the same import are one entry; a key nobody asks for is unused.
    set(&mut s, "B5", "=IMPORTRANGE(F1, \" Data!C3 \")");
    assert_eq!(v(&s, "B5"), Value::number(41.0));
    set(&mut s, "F2", "Data!C4");
    let l = list(&mut s, json!({}));
    assert_eq!(l["imports"].as_array().unwrap().len(), 2);
    assert_eq!(l["imports"][0]["cells"], json!(["Sheet1!B5"]));
    assert_eq!(l["imports"][1], json!({"source": FILE, "range": "Data!C4", "state": "waiting", "cells": ["Sheet1!A1"]}));
    assert_eq!(v(&s, "A1"), ref_err(), "the formula follows its arguments to an import that is still waiting");
    set(&mut s, "B5", "");
    assert_eq!(list(&mut s, json!({}))["unused"], json!([{"source": FILE, "range": "Data!C3"}]));
}

#[test]
fn a_named_range_is_asked_for_like_a_range() {
    let mut s = s();
    set(&mut s, "A1", &format!("=IMPORTRANGE(\"{FILE}\", \"cityPop\")"));
    assert_eq!(v(&s, "A1"), ref_err(), "waiting until the host delivers");
    let l = list(&mut s, json!({"waiting": true}));
    assert_eq!(l["imports"], json!([{"source": FILE, "range": "cityPop", "state": "waiting", "cells": ["Sheet1!A1"]}]));
    let r = deliver(&mut s, "cityPop", json!([[10], [20]]));
    assert_eq!(r["changed"], json!(true));
    assert_eq!(v(&s, "A2"), Value::number(20.0));
}

#[test]
fn a_bad_range_or_source_is_an_error_and_asks_for_nothing() {
    let mut s = s();
    let bad = [
        format!("=IMPORTRANGE(\"{FILE}\", \"not a range\")"),
        format!("=IMPORTRANGE(\"{FILE}\", \"Sheet1!\")"),
        format!("=IMPORTRANGE(\"{FILE}\", \"\")"),
        "=IMPORTRANGE(\"\", \"A1:B2\")".to_string(),
        "=IMPORTRANGE(5, \"A1:B2\")".to_string(),
        format!("=IMPORTRANGE(\"{FILE}\", 7)"),
    ];
    for (i, f) in bad.iter().enumerate() {
        set(&mut s, &format!("A{}", i + 1), f);
        assert_eq!(v(&s, &format!("A{}", i + 1)), ref_err(), "{f}");
    }
    set(&mut s, "C1", "=NA()");
    set(&mut s, "C2", "=IMPORTRANGE(C1, \"A1\")");
    assert_eq!(v(&s, "C2"), Value::Error(CellError::NA), "an error in an argument stays that error");
    assert_eq!(list(&mut s, json!({})), json!({"imports": [], "unused": []}));
    for p in [
        json!({"source": FILE, "range": "no pe", "values": [[1]]}),
        json!({"source": "", "range": "A1", "values": [[1]]}),
        json!({"range": "A1", "values": [[1]]}),
        json!({"source": FILE, "range": "A1"}),
        json!({"source": FILE, "range": "A1", "values": [[1]], "error": "notFound"}),
        json!({"source": FILE, "range": "A1", "values": []}),
        json!({"source": FILE, "range": "A1", "values": [[]]}),
        json!({"source": FILE, "range": "A1", "values": [[[1]]]}),
        json!({"source": FILE, "range": "A1", "values": [[{"error": "boo"}]]}),
        json!({"source": FILE, "range": "A1", "values": "text"}),
        json!({"source": FILE, "range": "A1", "error": "somethingElse"}),
    ] {
        assert!(s.execute("imports.set", p.clone()).is_err(), "{p}");
    }
    assert!(s.doc().unwrap().wb.imports.is_empty());
}

#[test]
fn every_delivered_error_shows_ref_and_is_listed_by_name() {
    let mut s = s();
    set(&mut s, "A1", &format!("=IMPORTRANGE(\"{FILE}\", \"A:C\")"));
    set(&mut s, "E1", "=IFERROR(A1, \"none\")");
    for e in ImportError::ALL {
        deliver(&mut s, "A:C", json!([[1, 2, 3]]));
        assert_eq!(v(&s, "E1"), Value::number(1.0));
        s.execute("imports.set", json!({"source": FILE, "range": "A:C", "error": e.name()})).unwrap();
        assert_eq!(v(&s, "A1"), ref_err(), "{}", e.name());
        assert!(v(&s, "B1").is_empty(), "{}: the old block is gone", e.name());
        assert_eq!(v(&s, "E1"), Value::text("none"));
        let l = list(&mut s, json!({}));
        assert_eq!(l["imports"][0]["state"], json!("error"));
        assert_eq!(l["imports"][0]["error"], json!(e.name()));
        assert_eq!(list(&mut s, json!({"waiting": true}))["imports"], json!([]), "an error is an answer, not waiting");
    }
}

#[test]
fn the_cell_and_import_limits_are_enforced() {
    let mut s = s();
    set(&mut s, "A1", &format!("=IMPORTRANGE(\"{FILE}\", \"A:A\")"));
    set(&mut s, "C1", "=COUNT(A:A)");
    let column = |n: usize| Json::Array((0..n).map(|i| json!([i])).collect());
    deliver(&mut s, "A:A", column(IMPORT_MAX_CELLS));
    assert_eq!(v(&s, "C1"), Value::number(IMPORT_MAX_CELLS as f64));
    let e = s.execute("imports.set", json!({"source": FILE, "range": "A:A", "values": column(IMPORT_MAX_CELLS + 1)}));
    assert!(e.unwrap_err().to_string().contains("at most 50000 cells"));
    // Rows by columns counts, not the cells written: one long row makes every row that long.
    let mut rows = vec![json!([1]); 2];
    rows.push(Json::Array(vec![json!(1); IMPORT_MAX_CELLS / 2]));
    assert!(s.execute("imports.set", json!({"source": FILE, "range": "A:A", "values": rows})).is_err());
    assert_eq!(v(&s, "C1"), Value::number(IMPORT_MAX_CELLS as f64), "a refused snapshot leaves the last one");
    let long = "x".repeat(32_768);
    assert!(s.execute("imports.set", json!({"source": FILE, "range": "A:A", "values": [[long]]})).is_err());

    deliver(&mut s, "A:A", json!([[1]]));
    for i in 1..IMPORT_MAX_COUNT {
        deliver(&mut s, &format!("A{i}"), json!([[i]]));
    }
    let e = s.execute("imports.set", json!({"source": FILE, "range": "Z9", "error": "notFound"}));
    assert!(e.unwrap_err().to_string().contains("at most 50 imports"));
    deliver(&mut s, "A1", json!([[77]]));
    assert_eq!(s.doc().unwrap().wb.imports.len(), IMPORT_MAX_COUNT);
}

#[test]
fn an_import_is_no_undo_step_and_survives_undo_and_redo() {
    let mut s = s();
    set(&mut s, "A1", &format!("=IMPORTRANGE(\"{FILE}\", \"A1:A2\")"));
    set(&mut s, "C1", "=SUM(A1:A2)");
    set(&mut s, "E1", "typed");
    let steps = s.doc().unwrap().undo.len();
    deliver(&mut s, "A1:A2", json!([[1], [2]]));
    assert_eq!(s.doc().unwrap().undo.len(), steps, "delivering data adds no undo step");
    assert_eq!(v(&s, "C1"), Value::number(3.0));
    // Undo takes back the typing, not the import.
    s.execute("edit.undo", json!({})).unwrap();
    assert!(v(&s, "E1").is_empty());
    assert_eq!(v(&s, "A2"), Value::number(2.0));
    assert_eq!(v(&s, "C1"), Value::number(3.0));
    // A refresh while a step is undone is what redo shows too.
    deliver(&mut s, "A1:A2", json!([[5], [6]]));
    s.execute("edit.redo", json!({})).unwrap();
    assert_eq!(v(&s, "E1"), Value::text("typed"));
    assert_eq!(v(&s, "C1"), Value::number(11.0));
    // Undoing the formula itself leaves the data held for when it comes back.
    s.execute("edit.undo", json!({"steps": 3})).unwrap();
    assert!(v(&s, "A1").is_empty());
    assert_eq!(s.doc().unwrap().wb.imports.len(), 1);
    s.execute("edit.redo", json!({"steps": 3})).unwrap();
    assert_eq!(v(&s, "C1"), Value::number(11.0));
}

#[test]
fn imports_are_kept_in_the_json_file_and_a_block_in_the_way_is_a_spill_error() {
    let mut s = s();
    set(&mut s, "A1", &format!("=IMPORTRANGE(\"{FILE}\", \"A1:B1\")"));
    deliver(&mut s, "A1:B1", json!([["x", "y"]]));
    let json = serde_json::to_string(&*s.doc().unwrap().wb).unwrap();
    let back: gridcraft_model::Workbook = serde_json::from_str(&json).unwrap();
    assert_eq!(back.imports, s.doc().unwrap().wb.imports);
    set(&mut s, "B1", "in the way");
    assert_eq!(v(&s, "A1"), Value::Error(CellError::Spill));
    set(&mut s, "B1", "");
    assert_eq!(v(&s, "B1"), Value::text("y"));
}
