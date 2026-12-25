//! The worksheet reader's fast path for plain formatting-only cells (`<c r="A1" s="3"/>`, read
//! as a `BareCell` instead of an element) against the full element path it replaces
//! (`read_xlsx_reference`): every package below must give the same workbook and the same
//! warnings both ways, with no allowed differences.

use gridcraft_core::CellRef;
use gridcraft_model::Workbook;

use super::minimal;
use crate::{read_xlsx, read_xlsx_reference};

const STYLES_REL: &str =
    r#"<Relationship Id="rIdS" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/styles" Target="styles.xml"/>"#;
/// Four cell formats that differ (bold, a fill, a number format, italic), so a lost or wrong `s`
/// shows up as a different style.
const STYLES: &str = r#"<?xml version="1.0"?><styleSheet xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main"><numFmts count="1"><numFmt numFmtId="164" formatCode="0.000"/></numFmts><fonts count="3"><font><sz val="11"/><name val="Calibri"/></font><font><b/><sz val="11"/><name val="Calibri"/></font><font><i/><sz val="9"/><name val="Arial"/></font></fonts><fills count="3"><fill><patternFill patternType="none"/></fill><fill><patternFill patternType="gray125"/></fill><fill><patternFill patternType="solid"><fgColor rgb="FFFFFF00"/></patternFill></fill></fills><borders count="1"><border/></borders><cellStyleXfs count="1"><xf/></cellStyleXfs><cellXfs count="5"><xf/><xf fontId="1" applyFont="1"/><xf fillId="2" applyFill="1"/><xf numFmtId="164" applyNumberFormat="1"/><xf fontId="2" applyFont="1"><alignment horizontal="right"/></xf></cellXfs></styleSheet>"#;

fn package(body: &str) -> Vec<u8> {
    minimal(body, &[("xl/styles.xml", STYLES)], STYLES_REL, "")
}

/// Reads `bytes` both ways; asserts equal workbooks and warnings; returns the fast path's result
/// and how many cells were compared.
fn both(bytes: &[u8]) -> (Result<Workbook, String>, Vec<String>, usize) {
    let fast = read_xlsx(bytes);
    let full = read_xlsx_reference(bytes, crate::ReadOptions::default());
    match (fast, full) {
        (Ok((a, ra)), Ok((b, rb))) => {
            assert_eq!(ra.warnings, rb.warnings, "warnings differ");
            let mut n = 0;
            assert_eq!(a.sheets.len(), b.sheets.len());
            for (sa, sb) in a.sheets.iter().zip(&b.sheets) {
                let ca: Vec<_> = sa.cells.iter().collect();
                let cb: Vec<_> = sb.cells.iter().collect();
                assert_eq!(ca, cb, "cells of sheet {} differ", sa.name);
                n += ca.len();
            }
            assert!(a == b, "workbooks differ outside the cells");
            (Ok(a), ra.warnings, n)
        }
        (Err(a), Err(b)) => {
            assert_eq!(a.to_string(), b.to_string());
            (Err(a.to_string()), vec![], 0)
        }
        (a, b) => panic!("one path failed: fast {:?} / full {:?}", a.err(), b.err()),
    }
}

/// Small deterministic generator (no `rand` here).
struct Rng(u64);
impl Rng {
    fn next(&mut self) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0
    }
    fn pick<'a>(&mut self, v: &[&'a str]) -> &'a str {
        v[(self.next() % v.len() as u64) as usize]
    }
}

fn col(mut n: u32) -> String {
    let mut s = String::new();
    n += 1;
    while n > 0 {
        let r = (n - 1) % 26;
        s.insert(0, char::from(b'A' + r as u8));
        n = (n - 1) / 26;
    }
    s
}

/// One cell in one of many spellings: the plain bare form, and every near miss that must take
/// the full path (or read the same through either).
fn cell(rng: &mut Rng, row: u32, c: u32) -> String {
    let a = format!("{}{}", col(c), row);
    let s = rng.pick(&["0", "1", "2", "3", "4", "99"]);
    match rng.next() % 32 {
        0..=11 => format!(r#"<c r="{a}" s="{s}"/>"#),
        12 => format!(r#"<c s="{s}" r="{a}"/>"#),
        13 => format!(r#"<c s="{s}"/>"#),
        14 => format!(r#"<c r="{a}"/>"#),
        15 => "<c/>".into(),
        16 => format!(r#"<c r='{a}' s='{s}'/>"#),
        17 => format!("<c  r=\"{a}\"\n\ts=\"{s}\" />"),
        18 => format!(r#"<c r="&#{};{}" s="{s}"/>"#, u32::from(a.as_bytes()[0]), &a[1..]),
        19 => format!(r#"<c r="{a}" s="{}"/>"#, rng.pick(&[" 2 ", "+2", "02", "", "4294967296", "x", "&#50;"])),
        20 => format!(r#"<c r="{}" s="{s}"/>"#, rng.pick(&["", "a1", "A0", "XFE1", "A1048577", "AAAAAAAAAAAAAAAA1", "1A", "A", " A1"])),
        21 => format!(r#"<c r="{a}" r="Z9" s="{s}"/>"#),
        22 => format!(r#"<c r="{a}" s="{s}" s="1"/>"#),
        23 => format!(r#"<x:c r="{a}" s="{s}"/>"#),
        24 => format!(r#"<c r="{a}" s="{s}"></c>"#),
        25 => format!(r#"<c r="{a}" s="{s}"><v>{}</v></c>"#, rng.next() % 100),
        26 => format!(r#"<c r="{a}" s="{s}" t="n"/>"#),
        27 => format!(r#"<c r="{a}" s="{s}" xmlns:y="urn:y"/>"#),
        28 => format!(r#"<c r="{a}" s="{s}" vm="1"/>"#),
        29 => format!(r#"<c r="{a}" s="{s}" cm="1"/>"#),
        30 => format!(r#"<c r="{a}" s="{s}" t="s"/>"#),
        _ => format!(r#"<c r="{a}" s="{s}" foo="1"/>"#),
    }
}

#[test]
fn ten_thousand_generated_rows_read_the_same_both_ways() {
    let mut rng = Rng(0x5eed_f3f3_0001);
    let mut cells = 0;
    let mut bare_seen = 0;
    for book in 0..200 {
        let mut body = String::from(r#"<sheetData xmlns:x="http://schemas.openxmlformats.org/spreadsheetml/2006/main">"#);
        for i in 0..50u32 {
            let row = 1 + i * 3 + (book % 3);
            // Rows with and without `r`, hidden, styled, with a duplicate position.
            match rng.next() % 6 {
                0 => body.push_str("<row>"),
                1 => body.push_str(&format!(r#"<row r="{row}" hidden="1">"#)),
                2 => body.push_str(&format!(r#"<row r="{row}" s="2" customFormat="1">"#)),
                _ => body.push_str(&format!(r#"<row r="{row}">"#)),
            }
            let n = (rng.next() % 12) as u32;
            for c in 0..n {
                // Now and then the same column twice (last wins) or a step backwards.
                let c = if rng.next() % 10 == 0 { c.saturating_sub(1) } else { c };
                body.push_str(&cell(&mut rng, row, c));
            }
            body.push_str("</row>");
        }
        body.push_str("</sheetData>");
        bare_seen += bare_count(&body);
        let (_, _, n) = both(&package(&body));
        cells += n;
    }
    assert!(cells > 20_000, "compared {cells} cells");
    assert!(bare_seen > 20_000, "the fast path took {bare_seen} cells");
}

/// How many cells of a worksheet body the fast path reads as `BareCell`s.
fn bare_count(body: &str) -> usize {
    let xml = format!(r#"<worksheet xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main">{body}</worksheet>"#);
    let mut n = 0;
    crate::xml::parse_rows(xml.as_bytes(), true, true, &mut |_, items| {
        n += items.unwrap_or_default().iter().filter(|i| matches!(i, crate::xml::RowItem::Bare(_))).count();
        Ok(())
    })
    .unwrap();
    n
}

#[test]
fn only_the_plain_spelling_takes_the_fast_path() {
    let row = |cells: &str| format!(r#"<sheetData><row r="1">{cells}</row></sheetData>"#);
    for plain in [r#"<c r="A1" s="1"/>"#, r#"<c s="1" r="A1"/>"#, r#"<c r="XFD1048576"/>"#, r#"<c s="0"/>"#, "<c/>", r#"<c r='A1' s='1'/>"#] {
        assert_eq!(bare_count(&row(plain)), 1, "{plain}");
    }
    for full in [
        r#"<c r="A1" s="1"></c>"#,
        r#"<c r="A1" s="1"><v>1</v></c>"#,
        r#"<c r="A1" s="1" t="n"/>"#,
        r#"<c r="&#65;1" s="1"/>"#,
        r#"<c r="A1" s=" 1"/>"#,
        r#"<c r="A1" s="+1"/>"#,
        r#"<c r="a1"/>"#,
        r#"<c r="A"/>"#,
        r#"<c r="1"/>"#,
        r#"<c r=""/>"#,
        r#"<c r="A1" r="B1"/>"#,
        r#"<c s="1" s="2"/>"#,
        r#"<x:c r="A1" s="1"/>"#,
        r#"<c r="AAAAAAAAAAAAAAAA1"/>"#,
        r#"<c r="A1" xmlns:y="urn:y"/>"#,
    ] {
        assert_eq!(bare_count(&row(full)), 0, "{full}");
    }
    // A row that is the part's root is never handed out as a row, so it never collects cells.
    let mut n = 0;
    crate::xml::parse_rows(br#"<row><c r="A1" s="1"/></row>"#, true, true, &mut |_, _| {
        n += 1;
        Ok(())
    })
    .unwrap();
    assert_eq!(n, 0);
}

#[test]
fn a_row_mixing_bare_full_unaddressed_and_repeated_cells_keeps_its_order() {
    let body = r#"<sheetData><row r="1"><c r="A1" s="1"/><c><v>2</v></c><c s="2"/><c r="B1" s="3"/><c r="E1"><v>5</v></c><c s="4"/><c r="E1" s="1"/><c r="B1"><v>7</v></c></row></sheetData>"#;
    let (wb, _, n) = both(&package(body));
    let wb = wb.unwrap();
    let s = wb.sheet(0).unwrap();
    // A1, B1 (the unaddressed valued cell, later overwritten twice), C1, E1, F1.
    assert_eq!(n, 5);
    let at = |a: &str| CellRef::parse(a).unwrap();
    // B1 was a bare cell, then a valued cell at the same place: the last one wins.
    assert_eq!(s.value(at("B1")), gridcraft_core::Value::Number(7.0));
    // E1 was valued, then bare: the bare one wins and the value is gone.
    assert!(s.value(at("E1")).is_empty());
}

#[test]
fn too_many_bare_cells_in_one_row_are_refused_as_before() {
    // One row with more than MAX_XML_NODES cells: refused ("damaged") by the full path, and the
    // fast path must count its bare cells the same way.
    let n = crate::xml::MAX_XML_NODES + 1;
    let mut body = String::with_capacity(n * 16 + 64);
    body.push_str(r#"<sheetData><row r="1"><c r="A1" s="1"/></row><row r="2">"#);
    for _ in 0..n {
        body.push_str(r#"<c r="A2" s="1"/>"#);
    }
    body.push_str("</row></sheetData>");
    let (wb, warnings, _) = both(&package(&body));
    assert!(wb.is_ok());
    assert!(
        warnings.iter().any(|w| w.contains("is damaged") && w.contains("more than 1000000 elements") && w.contains("kept 1 rows")),
        "{warnings:?}"
    );
}

#[test]
fn formatted_bare_cells_under_a_dynamic_array_spill_read_the_same() {
    let meta = r#"<?xml version="1.0"?><metadata xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main" xmlns:xda="http://schemas.microsoft.com/office/spreadsheetml/2017/dynamicarray"><metadataTypes count="1"><metadataType name="XLDAPR" minSupportedVersion="120000" copy="1" pasteAll="1" pasteValues="1" merge="1" splitFirst="1" rowColShift="1" clearFormats="1" clearComments="1" assign="1" coerce="1" cellMeta="1"/></metadataTypes><futureMetadata name="XLDAPR" count="1"><bk><extLst><ext uri="{bdbb8cdc-fa1e-496e-a857-3c3f30c029c3}"><xda:dynamicArrayProperties fDynamic="1" fCollapsed="0"/></ext></extLst></bk></futureMetadata><cellMetadata count="1"><bk><rc t="1" v="0"/></bk></cellMetadata></metadata>"#;
    let rel =
        r#"<Relationship Id="rIdM" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/sheetMetadata" Target="metadata.xml"/>"#;
    let body = r#"<sheetData><row r="1"><c r="A1" cm="1" s="1"><f t="array" ref="A1:A4">_xlfn.SEQUENCE(4)</f><v>1</v></c><c r="B1" s="2"/></row><row r="2"><c r="A2" s="2"/><c r="B2" s="2"/></row><row r="3"><c r="A3" s="3"><v>3</v></c></row><row r="4"><c r="A4" s="4"/></row></sheetData>"#;
    let rels = format!("{STYLES_REL}{rel}");
    let bytes = minimal(body, &[("xl/styles.xml", STYLES), ("xl/metadata.xml", meta)], &rels, "");
    let (wb, _, n) = both(&bytes);
    assert!(n >= 5);
    let wb = wb.unwrap();
    let s = wb.sheet(0).unwrap();
    assert!(s.cell(CellRef::parse("A1").unwrap()).and_then(|c| c.formula.as_ref()).is_some_and(|f| f.dynamic));
}

#[test]
fn a_style_only_block_of_the_slow_sheet_shape_reads_the_same() {
    // The shape of the slow sheet (A1:AJ.. style-only, header row another style), 3,000 rows,
    // beside merges, conditional formats, validation, hidden rows and a few values.
    let mut body = String::from(r#"<sheetData>"#);
    for r in 1..=3000u32 {
        let s = if r == 1 { 1 } else { 4 };
        if r % 97 == 0 {
            body.push_str(&format!(r#"<row r="{r}" hidden="1" spans="1:36">"#));
        } else {
            body.push_str(&format!(r#"<row r="{r}" spans="1:36">"#));
        }
        for c in 0..36 {
            if r % 50 == 0 && c == 3 {
                body.push_str(&format!(r#"<c r="{}{r}" s="{s}"><v>{r}</v></c>"#, col(c)));
            } else {
                body.push_str(&format!(r#"<c r="{}{r}" s="{s}"/>"#, col(c)));
            }
        }
        body.push_str("</row>");
    }
    body.push_str(r#"</sheetData><mergeCells count="1"><mergeCell ref="A1:C1"/></mergeCells><conditionalFormatting sqref="A2:AJ100"><cfRule type="expression" dxfId="0" priority="1"><formula>ISBLANK(A2)</formula></cfRule></conditionalFormatting><dataValidations count="1"><dataValidation type="list" sqref="B2:B3000"><formula1>"a,b"</formula1></dataValidation></dataValidations>"#);
    let (wb, _, n) = both(&package(&body));
    assert_eq!(n, 3000 * 36);
    let wb = wb.unwrap();
    let s = wb.sheet(0).unwrap();
    assert_ne!(s.cell(CellRef::parse("B2").unwrap()).unwrap().style, s.cell(CellRef::parse("B1").unwrap()).unwrap().style);
}
