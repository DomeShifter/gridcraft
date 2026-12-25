//! Card 328 slice 2c-T2: awkward row and cell shapes against the reader with row reuse. Each case
//! reads the same package with row reuse (`read_xlsx`) and with a fresh list for every row
//! (`read_xlsx_fresh_rows`) through `same_book` (equal cells, row heights, merges, warnings), and
//! then asserts the EXPECTED cells outright: two readers can be wrong the same way.

use gridcraft_core::Value;
use gridcraft_model::StyleId;

use super::minimal;
use super::row_reuse::{at, package, row_cells, same_book, same_rows};
use crate::{ReadOptions, read_xlsx};

/// Style 1 is the built-in date format 14, style 2 a bold font.
const DATE_STYLES: &str = r#"<?xml version="1.0"?><styleSheet xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main"><fonts count="2"><font><sz val="11"/><name val="Calibri"/></font><font><b/><sz val="11"/><name val="Calibri"/></font></fonts><fills count="2"><fill><patternFill patternType="none"/></fill><fill><patternFill patternType="gray125"/></fill></fills><borders count="1"><border/></borders><cellStyleXfs count="1"><xf/></cellStyleXfs><cellXfs count="3"><xf/><xf numFmtId="14" applyNumberFormat="1"/><xf fontId="1" applyFont="1"/></cellXfs></styleSheet>"#;
const STYLES_REL: &str =
    r#"<Relationship Id="rIdS" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/styles" Target="styles.xml"/>"#;

#[test]
fn a_date_cell_with_a_style_keeps_its_number_and_its_date_style() {
    let body = r#"<sheetData><row r="1"><c r="A1" s="1"><v>45292</v></c><c r="B1" t="d" s="1"><v>2024-01-01T00:00:00</v></c><c r="C1" t="d"><v>2024-01-01T00:00:00</v></c><c r="D1" t="d" s="2"><v>not a date</v></c></row><row r="2"><c r="A2" s="1"/></row></sheetData>"#;
    let bytes = minimal(body, &[("xl/styles.xml", DATE_STYLES)], STYLES_REL, "");
    let (wb, n) = same_book(&bytes);
    let s = &wb.sheets[0];
    assert_eq!(n, 5, "A1 B1 C1 D1 (styled, empty) and A2");
    assert_eq!(s.value(at("A1")), Value::Number(45292.0));
    assert_eq!(s.value(at("B1")), Value::Number(45292.0));
    assert_eq!(s.value(at("C1")), Value::Number(45292.0));
    assert_eq!(s.value(at("D1")), Value::Empty, "a date that cannot be read is empty");
    let (a1, b1, c1) = (s.cell(at("A1")).unwrap().style, s.cell(at("B1")).unwrap().style, s.cell(at("C1")).unwrap().style);
    assert_ne!(a1, StyleId::DEFAULT);
    assert_eq!(a1, b1, "t=d with a style takes the same style as the number cell");
    assert_eq!(c1, StyleId::DEFAULT);
    assert_ne!(s.cell(at("D1")).unwrap().style, a1);
    assert_eq!(s.cell(at("A2")).unwrap().style, a1);
    let (_, warnings) = read_xlsx(&bytes).unwrap();
    assert!(warnings.warnings.iter().any(|w| w.contains("date cells could not be read")), "{:?}", warnings.warnings);
}

#[test]
fn cells_with_r_out_of_order_or_repeated_in_one_row_land_where_their_r_says() {
    let rows = [
        // C1, A1, B1, then A1 again (the later one wins), then a cell with no r: after A1 comes B1.
        r#"<row r="1"><c r="C1"><v>3</v></c><c r="A1"><v>1</v></c><c r="B1"><v>2</v></c><c r="A1"><v>9</v></c><c><v>7</v></c></row>"#,
        // The next row starts again from column A for a cell without r.
        r#"<row r="2"><c><v>20</v></c><c s="2"/><c r="E2"><v>25</v></c><c><v>26</v></c></row>"#,
    ];
    same_rows(&rows);
    let (wb, n) = same_book(&package(&rows, ""));
    let s = &wb.sheets[0];
    assert_eq!(n, 3 + 4);
    let r1: Vec<(String, Value)> = row_cells(&wb, 1).into_iter().map(|c| (c.0, c.1)).collect();
    assert_eq!(r1, vec![("A1".into(), Value::Number(9.0)), ("B1".into(), Value::Number(7.0)), ("C1".into(), Value::Number(3.0))]);
    let r2: Vec<(String, Value)> = row_cells(&wb, 2).into_iter().map(|c| (c.0, c.1)).collect();
    assert_eq!(
        r2,
        vec![("A2".into(), Value::Number(20.0)), ("B2".into(), Value::Empty), ("E2".into(), Value::Number(25.0)), ("F2".into(), Value::Number(26.0))]
    );
    assert_ne!(s.cell(at("B2")).unwrap().style, StyleId::DEFAULT);
}

#[test]
fn a_cell_whose_r_names_another_row_is_stored_in_that_row() {
    let rows = [
        r#"<row r="9"><c r="A1"><v>11</v></c><c r="B9"><v>99</v></c></row>"#,
        r#"<row r="2"><c r="A5"><v>55</v></c><c r="B2"><v>22</v></c><c r="C7" s="1"/></row>"#,
        r#"<row r="3"><c r="A3" s="2"/><c r="B1"><v>12</v></c></row>"#,
    ];
    same_rows(&rows);
    let (wb, n) = same_book(&package(&rows, ""));
    let s = &wb.sheets[0];
    assert_eq!(n, 7);
    assert_eq!(s.value(at("A1")), Value::Number(11.0));
    assert_eq!(s.value(at("B1")), Value::Number(12.0));
    assert_eq!(s.value(at("B2")), Value::Number(22.0));
    assert_eq!(s.value(at("A5")), Value::Number(55.0));
    assert_eq!(s.value(at("B9")), Value::Number(99.0));
    assert_ne!(s.cell(at("C7")).unwrap().style, StyleId::DEFAULT);
    assert_ne!(s.cell(at("A3")).unwrap().style, StyleId::DEFAULT);
    assert_eq!(row_cells(&wb, 5).len(), 1, "row 5 holds only the cell that named it");
    assert!(row_cells(&wb, 4).is_empty() && row_cells(&wb, 6).is_empty() && row_cells(&wb, 8).is_empty());
    assert_eq!(row_cells(&wb, 1).len(), 2);
}

#[test]
fn rows_out_of_order_or_repeated_read_into_their_own_row_numbers() {
    let rows = [
        r#"<row r="3"><c r="A3"><v>3</v></c><c r="B3" s="1"/></row>"#,
        r#"<row r="1"><c r="A1"><v>1</v></c></row>"#,
        r#"<row r="2" ht="30" customHeight="1" hidden="1"><c r="A2"><v>2</v></c><c r="B2"><v>20</v></c></row>"#,
        // The same row again: its own cell is replaced, the other cell stays, the first height stays.
        r#"<row r="2"><c r="A2"><v>22</v></c></row>"#,
        // No r: the row after the last one (row 3), which replaces A3.
        r#"<row><c><v>99</v></c></row>"#,
        // Back to the start, then no r again: row 2.
        r#"<row r="1"><c r="C1"><v>5</v></c></row>"#,
        r#"<row><c r="D2"><v>6</v></c></row>"#,
    ];
    same_rows(&rows);
    let (wb, n) = same_book(&package(&rows, ""));
    let s = &wb.sheets[0];
    assert_eq!(n, 7, "A1 C1 A2 B2 D2 A3 B3");
    assert_eq!(s.value(at("A1")), Value::Number(1.0));
    assert_eq!(s.value(at("C1")), Value::Number(5.0));
    assert_eq!(s.value(at("A2")), Value::Number(22.0));
    assert_eq!(s.value(at("B2")), Value::Number(20.0));
    assert_eq!(s.value(at("D2")), Value::Number(6.0));
    assert_eq!(s.value(at("A3")), Value::Number(99.0));
    assert!(s.cell(at("B3")).is_some());
    let h = s.rows.get(&1).expect("row 2's height and hidden flag");
    assert!(h.custom && h.hidden, "the repeated plain row 2 keeps the first row 2's height");
    assert!(s.rows.get(&0).is_none() && s.rows.get(&2).is_none());
}
