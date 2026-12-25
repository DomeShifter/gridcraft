//! Card 328 slice 2c-A: the worksheet reader keeps ONE list of a row's children and reuses it for
//! every row, and tells the cell store how big each row will be. A row must never see the
//! previous row's children, and the workbook must be the same as the one read with a fresh list
//! for every row and no hint (`read_xlsx_fresh_rows`).

use gridcraft_core::{CellRef, RangeRef, Value};
use gridcraft_model::{StyleId, Workbook};

use super::minimal;
use crate::sheet_read::HINTS;
use crate::xml::{El, RowItem, parse_rows};
use crate::{ReadOptions, read_xlsx, read_xlsx_fresh_rows, read_xlsx_reference};

fn rows(xml: &str) -> Vec<(String, Vec<RowItem>)> {
    rows_with(xml, true).into_iter().map(|(el, items)| (el.attr("r").unwrap_or("").to_string(), items)).collect()
}

/// Every streamed row (its element and its children in order), with or without the reused list.
fn rows_with(xml: &str, reuse: bool) -> Vec<(El, Vec<RowItem>)> {
    let mut out = Vec::new();
    parse_rows(xml.as_bytes(), true, reuse, &mut |el, items| {
        out.push((el, items.map(<[RowItem]>::to_vec).unwrap_or_default()));
        Ok(())
    })
    .unwrap();
    out
}

#[test]
fn each_row_gets_only_its_own_children() {
    let xml = r#"<worksheet><sheetData>
        <row r="1"><c r="A1" s="1"/><c r="B1" s="2"/><c r="C1" s="3"/></row>
        <row r="2"><c r="A2" s="4"/></row>
        <row r="3"/>
        <row r="4"><c r="A4" s="1"/><c r="B4" t="s"><v>0</v></c></row>
    </sheetData></worksheet>"#;
    let got = rows(xml);
    assert_eq!(got.len(), 4);
    let lens: Vec<usize> = got.iter().map(|(_, i)| i.len()).collect();
    assert_eq!(lens, vec![3, 1, 0, 2]);
    assert!(got[0].1.iter().all(|i| matches!(i, RowItem::Bare(_))));
    assert!(matches!(got[3].1[0], RowItem::Bare(_)));
    assert!(matches!(got[3].1[1], RowItem::Kid(0)));
    // Each row's items equal those of the same row parsed alone.
    for (r, items) in &got {
        let alone = format!(
            r#"<worksheet><sheetData>{}</sheetData></worksheet>"#,
            xml.split("<row ")
                .filter(|p| p.starts_with(&format!("r=\"{r}\"")))
                .map(|p| format!("<row {}", p.split("</sheetData>").next().unwrap().trim()))
                .collect::<String>()
        );
        assert_eq!(&rows(&alone)[0].1, items, "row {r}");
    }
}

const RELS: &str = r#"<Relationship Id="rIdS" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/styles" Target="styles.xml"/><Relationship Id="rIdT" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/sharedStrings" Target="sharedStrings.xml"/>"#;
/// Four cell formats that differ, so a style carried into the wrong cell shows.
const STYLES: &str = r#"<?xml version="1.0"?><styleSheet xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main"><numFmts count="1"><numFmt numFmtId="164" formatCode="0.000"/></numFmts><fonts count="3"><font><sz val="11"/><name val="Calibri"/></font><font><b/><sz val="11"/><name val="Calibri"/></font><font><i/><sz val="9"/><name val="Arial"/></font></fonts><fills count="3"><fill><patternFill patternType="none"/></fill><fill><patternFill patternType="gray125"/></fill><fill><patternFill patternType="solid"><fgColor rgb="FFFFFF00"/></patternFill></fill></fills><borders count="1"><border/></borders><cellStyleXfs count="1"><xf/></cellStyleXfs><cellXfs count="5"><xf/><xf fontId="1" applyFont="1"/><xf fillId="2" applyFill="1"/><xf numFmtId="164" applyNumberFormat="1"/><xf fontId="2" applyFont="1"><alignment horizontal="right"/></xf></cellXfs></styleSheet>"#;
const SST: &str = r#"<?xml version="1.0"?><sst xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main" count="2" uniqueCount="2"><si><t>shared one</t></si><si><r><t>shared </t></r><r><rPr><b/></rPr><t>two</t></r></si></sst>"#;

pub(super) fn package(rows: &[&str], after: &str) -> Vec<u8> {
    let body = format!("<sheetData>{}</sheetData>{after}", rows.concat());
    minimal(&body, &[("xl/styles.xml", STYLES), ("xl/sharedStrings.xml", SST)], RELS, "")
}

/// Asserts the rows parse to the same elements and children with and without the reused list,
/// and that each row equals the same row parsed alone; returns the rows.
pub(super) fn same_rows(rows: &[&str]) -> Vec<(El, Vec<RowItem>)> {
    let xml = format!("<worksheet><sheetData>{}</sheetData></worksheet>", rows.concat());
    let reused = rows_with(&xml, true);
    assert_eq!(reused, rows_with(&xml, false), "reused list vs fresh lists");
    assert_eq!(reused.len(), rows.len());
    for (row, got) in rows.iter().zip(&reused) {
        let alone = rows_with(&format!("<worksheet><sheetData>{row}</sheetData></worksheet>"), false);
        assert_eq!(alone.len(), 1);
        assert_eq!(&alone[0], got, "{row}");
    }
    reused
}

/// Reads the package with row reuse and with fresh rows; asserts the same warnings and the same
/// workbook, cell by cell (values, formulas, styles), row heights, merged cells and as a whole.
/// Returns the workbook and how many cells were compared.
pub(super) fn same_book(bytes: &[u8]) -> (Workbook, usize) {
    let (a, ra) = read_xlsx(bytes).unwrap();
    let (b, rb) = read_xlsx_fresh_rows(bytes, ReadOptions::default()).unwrap();
    assert_eq!(ra.warnings, rb.warnings, "warnings");
    assert_eq!(a.sheets.len(), b.sheets.len());
    let mut n = 0;
    for (sa, sb) in a.sheets.iter().zip(&b.sheets) {
        assert_eq!(sa.cells.len(), sb.cells.len(), "cell count of {}", sa.name);
        for ((pa, ca), (pb, cb)) in sa.cells.iter().zip(sb.cells.iter()) {
            assert_eq!(pa, pb, "cell order of {}", sa.name);
            assert_eq!(ca, cb, "cell {} of {}", pa.a1(), sa.name);
            n += 1;
        }
        assert_eq!(sa.rows, sb.rows, "row heights of {}", sa.name);
        assert_eq!(sa.merges, sb.merges, "merged cells of {}", sa.name);
    }
    assert!(a == b, "the workbooks differ outside their cells");
    (a, n)
}

pub(super) fn at(a: &str) -> CellRef {
    CellRef::parse(a).unwrap()
}

/// The cells of row `r` (1-based), as (A1, value, style).
pub(super) fn row_cells(wb: &Workbook, r: u32) -> Vec<(String, Value, StyleId)> {
    wb.sheets[0].cells.iter().filter(|(p, _)| p.row + 1 == r).map(|(p, c)| (p.a1(), c.value.clone(), c.style)).collect()
}

#[test]
fn a_nested_inline_string_cell_keeps_its_runs_and_the_next_row_starts_clean() {
    let rows = [
        r#"<row r="1"><c r="A1" s="1"/><c r="B1" t="inlineStr" s="2"><is><r><t>rich </t></r><r><rPr><b/></rPr><t>runs</t></r><rPh><t>x</t></rPh></is></c><c r="C1" s="3"/></row>"#,
        r#"<row r="2"><c r="A2" s="4"/></row>"#,
        r#"<row r="3"><c r="A3" t="inlineStr"><is><t>plain</t></is></c></row>"#,
    ];
    let got = same_rows(&rows);
    let lens: Vec<usize> = got.iter().map(|(_, i)| i.len()).collect();
    assert_eq!(lens, vec![3, 1, 1]);
    assert!(matches!(got[0].1[1], RowItem::Kid(0)));
    // The inline string's two levels (<is><r><t>) are kept inside its own element.
    let is = &got[0].0.children[0].children[0];
    assert_eq!(is.name, "is");
    assert_eq!(is.children.iter().filter(|k| k.name == "r").count(), 2);
    assert!(got[1].0.children.is_empty(), "row 2 has no element of row 1");
    let (wb, n) = same_book(&package(&rows, ""));
    assert_eq!(n, 5);
    assert_eq!(wb.sheets[0].value(at("B1")), Value::text("rich runs"));
    assert_eq!(wb.sheets[0].value(at("A3")), Value::text("plain"));
    assert_eq!(row_cells(&wb, 2).len(), 1);
}

#[test]
fn an_open_and_closed_empty_row_carries_nothing_into_the_next_row() {
    let rows = [
        r#"<row r="1"><c r="A1" s="1"/><c r="B1" s="2"/><c r="C1" s="3"/><c r="D1"><v>4</v></c></row>"#,
        r#"<row r="2"></row>"#,
        r#"<row r="3" ht="30" customHeight="1"><c r="E3" s="4"/></row>"#,
        r#"<row r="4">  </row>"#,
        r#"<row r="5"><c r="B5" s="1"/></row>"#,
    ];
    let got = same_rows(&rows);
    let lens: Vec<usize> = got.iter().map(|(_, i)| i.len()).collect();
    assert_eq!(lens, vec![4, 0, 1, 0, 1]);
    let (wb, n) = same_book(&package(&rows, r#"<mergeCells count="1"><mergeCell ref="A1:B1"/></mergeCells>"#));
    assert_eq!(n, 6);
    assert!(row_cells(&wb, 2).is_empty() && row_cells(&wb, 4).is_empty());
    let r3: Vec<String> = row_cells(&wb, 3).into_iter().map(|c| c.0).collect();
    assert_eq!(r3, vec!["E3"]);
    let r5: Vec<String> = row_cells(&wb, 5).into_iter().map(|c| c.0).collect();
    assert_eq!(r5, vec!["B5"]);
    assert!(wb.sheets[0].rows.get(&2).is_some_and(|i| i.custom), "row 3's height");
    assert_eq!(wb.sheets[0].merges, vec![RangeRef::parse("A1:B1").unwrap()]);
}

#[test]
fn a_shorter_row_after_a_longer_one_gets_only_its_own_cells() {
    let long: String = (0..20).map(|c| format!(r#"<c r="{}1" s="{}"/>"#, (b'A' + c) as char, 1 + c % 4)).collect();
    let rows = [
        format!(r#"<row r="1">{long}</row>"#),
        r#"<row r="2"><c r="C2" s="2"/><c r="D2" s="3"/></row>"#.to_string(),
        r#"<row r="3"><c s="1"/></row>"#.to_string(),
        r#"<row r="4"><c r="A4"><v>1</v></c><c r="B4" s="1"/><c r="C4" s="2"/><c r="D4" s="3"/><c r="E4" s="4"/></row>"#.to_string(),
        r#"<row r="5"><c r="A5"><v>2</v></c></row>"#.to_string(),
    ];
    let refs: Vec<&str> = rows.iter().map(String::as_str).collect();
    let got = same_rows(&refs);
    let lens: Vec<usize> = got.iter().map(|(_, i)| i.len()).collect();
    assert_eq!(lens, vec![20, 2, 1, 5, 1]);
    let (wb, n) = same_book(&package(&refs, ""));
    assert_eq!(n, 20 + 2 + 1 + 5 + 1);
    let r2: Vec<String> = row_cells(&wb, 2).into_iter().map(|c| c.0).collect();
    assert_eq!(r2, vec!["C2", "D2"]);
    let r3: Vec<String> = row_cells(&wb, 3).into_iter().map(|c| c.0).collect();
    assert_eq!(r3, vec!["A3"], "a cell without r takes the first column, not row 2's next one");
    let r5 = row_cells(&wb, 5);
    assert_eq!(r5, vec![("A5".to_string(), Value::Number(2.0), StyleId::default())]);
}

#[test]
fn a_row_of_every_cell_type_after_a_row_of_formulas() {
    let rows = [
        r#"<row r="1"><c r="A1"><f>1+1</f><v>2</v></c><c r="B1"><f t="shared" ref="B1:C1" si="0">A1*2</f><v>4</v></c><c r="C1"><f t="shared" si="0"/><v>8</v></c><c r="D1" t="str"><f>"a"&amp;"b"</f><v>ab</v></c></row>"#,
        concat!(
            r#"<row r="2" ht="22" customHeight="1">"#,
            r#"<c r="A2"><v>3.5</v></c><c r="B2" t="s"><v>0</v></c><c r="C2" t="s" s="1"><v>1</v></c><c r="D2" t="str"><v>txt</v></c>"#,
            r#"<c r="E2" t="inlineStr"><is><r><t>in</t></r><r><t>line</t></r></is></c><c r="F2" t="b"><v>1</v></c><c r="G2" t="e"><v>#N/A</v></c>"#,
            r#"<c r="H2" t="d"><v>2024-01-01T00:00:00</v></c><c r="I2" s="2"/><c r="J2"/><c r="K2" s="3"><v>7</v></c></row>"#,
        ),
        r#"<row r="3"><c r="A3" s="4"/></row>"#,
    ];
    same_rows(&rows);
    let (wb, n) = same_book(&package(&rows, ""));
    assert_eq!(n, 4 + 10 + 1, "J2 (blank) is not stored");
    let s = &wb.sheets[0];
    assert_eq!(s.cell(at("A1")).unwrap().formula.as_ref().unwrap().text, "1+1");
    assert_eq!(s.cell(at("C1")).unwrap().formula.as_ref().unwrap().text, "B1*2");
    assert!(s.cell(at("A2")).unwrap().formula.is_none(), "row 2 holds no formula of row 1");
    assert!(row_cells(&wb, 2).iter().all(|(a, ..)| s.cell(at(a)).unwrap().formula.is_none()));
    assert_eq!(s.value(at("A2")), Value::Number(3.5));
    assert_eq!(s.value(at("B2")), Value::text("shared one"));
    assert_eq!(s.value(at("C2")), Value::text("shared two"));
    assert_eq!(s.value(at("D2")), Value::text("txt"));
    assert_eq!(s.value(at("E2")), Value::text("inline"));
    assert_eq!(s.value(at("F2")), Value::Bool(true));
    assert!(matches!(s.value(at("G2")), Value::Error(_)));
    assert_eq!(s.value(at("H2")), Value::Number(45292.0));
    assert_ne!(s.cell(at("I2")).unwrap().style, StyleId::default());
    assert!(s.cell(at("J2")).is_none());
    assert_eq!(s.value(at("K2")), Value::Number(7.0));
    let r3 = row_cells(&wb, 3);
    assert_eq!(r3.len(), 1);
    assert_eq!(r3[0].1, Value::Empty);
}

/// Each room hint the reader gives must be the number of cells the row really stores: blank
/// `<c/>` cells (no style, or the default style, nothing inside) are not stored and get no room.
#[test]
fn the_room_hint_counts_only_cells_that_are_stored() {
    let rows = [
        // Bare cells: four blank, two styled.
        r#"<row r="1"><c r="A1"/><c r="B1"/><c r="C1" s="0"/><c r="D1" s="1"/><c r="E1"/><c r="F1" s="2"/></row>"#,
        // Full elements: a blank one (attribute t, nothing inside), a value, a styled empty one.
        r#"<row r="2"><c r="A2" t="n"/><c r="B2"><v>1</v></c><c r="C2" t="n" s="3"/><c r="D2" s="0"/></row>"#,
        // Only blanks: no room at all.
        r#"<row r="3"><c r="A3"/><c r="B3" s="0"/><c r="C3" t="n"/></row>"#,
        // Mixed with formulas and an inline string.
        r#"<row r="4"><c r="A4"><f>1+2</f></c><c r="B4"/><c r="C4" t="inlineStr"><is><t>x</t></is></c><c r="D4" s="4"/></row>"#,
        // A child that is no cell gets no room.
        r#"<row r="5"><c r="A5" s="1"/><extLst><ext uri="x"><y/></ext></extLst></row>"#,
    ];
    let bytes = package(&rows, "");
    for (path, wb) in [
        ("fast", read_xlsx_hints(&bytes, |b| read_xlsx(b).unwrap().0)),
        ("reference", read_xlsx_hints(&bytes, |b| read_xlsx_reference(b, ReadOptions::default()).unwrap().0)),
    ] {
        let (wb, hints) = wb;
        assert_eq!(hints.len(), rows.len(), "{path}: one hint per row");
        let mut stored_total = 0;
        for (r, n) in &hints {
            let stored = wb.sheets[0].cells.iter().filter(|(p, _)| p.row == *r).count();
            assert_eq!(*n, stored, "{path}: hint for row {} vs cells it stores", r + 1);
            stored_total += stored;
        }
        assert_eq!(stored_total, 2 + 2 + 0 + 3 + 1, "{path}: cells stored");
    }
    // The fresh-row reader gives no hint at all.
    let (_, none) = read_xlsx_hints(&bytes, |b| read_xlsx_fresh_rows(b, ReadOptions::default()).unwrap().0);
    assert!(none.is_empty());
}

fn read_xlsx_hints(bytes: &[u8], read: impl Fn(&[u8]) -> Workbook) -> (Workbook, Vec<(u32, usize)>) {
    HINTS.with(|h| h.borrow_mut().clear());
    let wb = read(bytes);
    (wb, HINTS.with(|h| std::mem::take(&mut *h.borrow_mut())))
}
