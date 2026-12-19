//! Formatting-only cells (`<c r="A1" s="3"/>`) written twice at one place, or out of column
//! order: the reader's short-cut for them must give what the full element path gives (the later
//! cell replaces the earlier, as `CellStore::set` does) and keep each cell's style.

use gridcraft_core::CellRef;
use gridcraft_model::{Sheet, StyleId};

use super::minimal;
use crate::{read_xlsx, read_xlsx_reference};

const STYLES_REL: &str =
    r#"<Relationship Id="rIdS" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/styles" Target="styles.xml"/>"#;
const STYLES: &str = r#"<?xml version="1.0"?><styleSheet xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main"><fonts count="2"><font><sz val="11"/><name val="Calibri"/></font><font><b/><sz val="11"/><name val="Calibri"/></font></fonts><fills count="4"><fill><patternFill patternType="none"/></fill><fill><patternFill patternType="gray125"/></fill><fill><patternFill patternType="solid"><fgColor rgb="FFFFFF00"/></patternFill></fill><fill><patternFill patternType="solid"><fgColor rgb="FF00FF00"/></patternFill></fill></fills><borders count="1"><border/></borders><cellStyleXfs count="1"><xf/></cellStyleXfs><cellXfs count="4"><xf/><xf fontId="1" applyFont="1"/><xf fillId="2" applyFill="1"/><xf fillId="3" applyFill="1"/></cellXfs></styleSheet>"#;

/// Reads the one-row sheet both ways, asserts the cells are equal, returns the fast path's sheet.
fn read(row: &str) -> Sheet {
    let body = format!(r#"<sheetData><row r="1">{row}</row></sheetData>"#);
    let bytes = minimal(&body, &[("xl/styles.xml", STYLES)], STYLES_REL, "");
    let (fast, _) = read_xlsx(&bytes).unwrap();
    let (full, _) = read_xlsx_reference(&bytes, crate::ReadOptions::default()).unwrap();
    let a: Vec<_> = fast.sheet(0).unwrap().cells.iter().collect();
    let b: Vec<_> = full.sheet(0).unwrap().cells.iter().collect();
    assert_eq!(a, b, "fast and full path differ");
    fast.sheet(0).unwrap().clone()
}

fn style(s: &Sheet, a: &str) -> Option<StyleId> {
    s.cell(CellRef::parse(a).unwrap()).map(|c| c.style)
}

#[test]
fn the_same_column_twice_keeps_the_later_cell() {
    let s = read(r#"<c r="B1" s="1"/><c r="B1" s="2"/>"#);
    assert_eq!(s.cells.iter().count(), 1);
    let second = read(r#"<c r="B1" s="2"/>"#);
    assert_eq!(style(&s, "B1"), style(&second, "B1"));
    assert!(style(&s, "B1").is_some_and(|x| x != StyleId::default()));
    let first = read(r#"<c r="B1" s="1"/>"#);
    assert_ne!(style(&s, "B1"), style(&first, "B1"), "the earlier style survived");
}

#[test]
fn a_later_cell_with_the_default_style_clears_the_earlier_one() {
    let s = read(r#"<c r="B1" s="1"/><c r="B1" s="0"/><c r="C1" s="2"/>"#);
    assert_eq!(s.cells.iter().count(), 1);
    assert_eq!(style(&s, "B1"), None);
    assert!(style(&s, "C1").is_some());
}

#[test]
fn cells_out_of_column_order_each_keep_their_own_style() {
    let s = read(r#"<c r="C1" s="3"/><c r="A1" s="1"/><c r="B1" s="2"/><c r="A1" s="3"/>"#);
    assert_eq!(s.cells.iter().count(), 3);
    let one = |a: &str, n: u32| style(&read(&format!(r#"<c r="{a}" s="{n}"/>"#)), a);
    assert_eq!(style(&s, "C1"), one("C1", 3));
    assert_eq!(style(&s, "B1"), one("B1", 2));
    assert_eq!(style(&s, "A1"), one("A1", 3), "A1 was written twice: the later one wins");
    let cols: Vec<u32> = s.cells.iter().map(|(p, _)| p.col).collect();
    assert_eq!(cols, [0, 1, 2], "cells come out in column order");
}

#[test]
fn a_bare_cell_after_a_valued_one_replaces_it_and_a_valued_one_after_a_bare_one_wins() {
    let s = read(r#"<c r="A1"><v>5</v></c><c r="A1" s="1"/><c r="B1" s="1"/><c r="B1"><v>7</v></c>"#);
    assert!(s.value(CellRef::parse("A1").unwrap()).is_empty());
    assert_eq!(s.value(CellRef::parse("B1").unwrap()), gridcraft_core::Value::Number(7.0));
}

#[test]
fn formatting_only_cells_under_a_python_spill_read_the_same_both_ways() {
    // A Python cell (`PY("code",0)` as an array formula over A1:A4) with formatted empty cells
    // inside its spill range: while a dynamic-array range is recorded the reader leaves those
    // cells to the full path, which records the Python cell's spill range. Both ways give the
    // same sheet.
    let at = |a: &str| CellRef::parse(a).unwrap();
    let body = r#"<sheetData><row r="1"><c r="A1"><f t="array" ref="A1:A4">PY("[1, 2, 3, 4]",0)</f><v>1</v></c><c r="B1" s="1"/></row><row r="2"><c r="A2" s="1"/><c r="B2" s="2"/></row><row r="3"><c r="A3" s="2"/></row><row r="4"><c r="A4" s="3"/></row></sheetData>"#;
    let bytes = minimal(body, &[("xl/styles.xml", STYLES)], STYLES_REL, "");
    let (fast, _) = read_xlsx(&bytes).unwrap();
    let (full, _) = read_xlsx_reference(&bytes, crate::ReadOptions::default()).unwrap();
    let (f, g) = (fast.sheet(0).unwrap(), full.sheet(0).unwrap());
    assert_eq!(f.cells.iter().collect::<Vec<_>>(), g.cells.iter().collect::<Vec<_>>());
    assert_eq!(f.spill_ranges, g.spill_ranges);
    assert_eq!(f.spill, g.spill);
    assert!(f.cells.get(at("A1")).is_some_and(|c| c.py.is_some()), "the Python cell was read (positive control)");
    assert!(f.spill_ranges.contains_key(&at("A1")), "the Python spill range was read (positive control)");
    assert!(f.cells.get(at("B1")).is_some() && f.cells.get(at("B2")).is_some(), "the formatted cells beside the spill were kept");
}

#[test]
fn formatting_only_cells_keep_counting_toward_the_spill_scan_limit() {
    // Every cell read while array ranges are recorded is scanned against them and charged to a
    // limit (MAX_DYNAMIC_CHECKS = 16,000,000, i.e. 8,000 cells against 2,000 ranges). Formatting-only
    // cells are charged too, so a cell inside a range that comes after them is read as a plain
    // value, as it always was. With no filler B1's value is dropped (the control); with the filler
    // it is kept; both ways of reading agree.
    let at = |a: &str| CellRef::parse(a).unwrap();
    let body = |filler: usize| {
        let mut b = String::from("<sheetData>");
        for i in 1..=2000 {
            b.push_str(&format!(r#"<row r="{i}"><c r="A{i}"><f t="array" ref="A{i}:B{i}">1</f><v>1</v></c></row>"#));
        }
        b.push_str(r#"<row r="3000">"#);
        for i in 0..filler {
            b.push_str(&format!(r#"<c r="{}3000" s="1"/>"#, super::bare_cells::col(3 + i as u32)));
        }
        b.push_str(r#"<c r="B1"><v>9</v></c></row></sheetData>"#);
        b
    };
    let read = |filler: usize| {
        let bytes = minimal(&body(filler), &[("xl/styles.xml", STYLES)], STYLES_REL, "");
        let (fast, _) = read_xlsx(&bytes).unwrap();
        let (full, _) = read_xlsx_reference(&bytes, crate::ReadOptions::default()).unwrap();
        let (f, g) = (fast.sheet(0).unwrap().clone(), full.sheet(0).unwrap().clone());
        assert_eq!(f.cells.iter().collect::<Vec<_>>(), g.cells.iter().collect::<Vec<_>>(), "fast and full path differ (filler {filler})");
        f
    };
    assert!(read(0).value(at("B1")).is_empty(), "control: a value inside an array range is dropped");
    assert_eq!(read(9_000).value(at("B1")), gridcraft_core::Value::Number(9.0), "after the limit the value is kept");
}
