//! A sheet whose file says nothing about printing is told from one whose settings happen to be the
//! usual ones: a host may choose a start for the first, never for the second.

use gridcraft_model::{PrintSettings, Workbook};

use super::minimal;
use crate::{read_xlsx, write_xlsx};

fn read(body: &str) -> Workbook {
    read_xlsx(&minimal(body, &[], "", "")).unwrap().0
}

fn silent(wb: &Workbook) -> bool {
    wb.sheet(0).unwrap().print == PrintSettings::default()
}

fn saved(wb: &Workbook) -> Workbook {
    read_xlsx(&write_xlsx(wb).unwrap()).unwrap().0
}

/// What Excel and this crate write for a sheet nobody set anything for.
const UNTOUCHED: &str =
    r#"<sheetData/><pageMargins left="0.7" right="0.7" top="0.75" bottom="0.75" header="0.3" footer="0.3"/><pageSetup orientation="portrait"/>"#;

#[test]
fn a_file_that_says_nothing_stays_silent_through_a_save() {
    for body in ["<sheetData/>", UNTOUCHED] {
        let wb = read(body);
        assert!(silent(&wb), "{body}");
        assert!(silent(&saved(&wb)), "after a save: {body}");
    }
    assert!(silent(&saved(&Workbook::new())), "a new workbook");
}

#[test]
fn the_usual_values_written_out_are_settings() {
    for setup in [r#"<pageSetup paperSize="1" orientation="portrait"/>"#, r#"<pageSetup scale="100" orientation="portrait"/>"#] {
        let wb = read(&format!("<sheetData/>{setup}"));
        assert!(!silent(&wb), "{setup}");
        let print = &wb.sheet(0).unwrap().print;
        assert_eq!((print.paper.as_str(), print.scale, print.fit_to), ("Letter", 100, None), "{setup}");
        let bytes = write_xlsx(&wb).unwrap();
        let xml = crate::package::Package::open(&bytes).unwrap().read("xl/worksheets/sheet1.xml").unwrap().unwrap();
        assert!(String::from_utf8(xml).unwrap().contains(setup), "written back as it was: {setup}");
        assert!(!silent(&saved(&wb)), "after a save: {setup}");
    }
}

#[test]
fn fit_to_page_without_a_page_setup_is_a_setting() {
    let wb = read(r#"<sheetPr><pageSetUpPr fitToPage="1"/></sheetPr><sheetData/>"#);
    assert_eq!(wb.sheet(0).unwrap().print.fit_to, Some((1, 1)), "one page wide and tall unless the file says otherwise");
}
