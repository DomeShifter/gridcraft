//! What a print command's own choices do: they hold for that print and leave the file alone.
use serde_json::json;

use super::*;

fn numbers(rows: usize, cols: usize) -> Session {
    let mut s = Session::new();
    s.new_workbook();
    s.use_excel_defaults();
    let values: Vec<Vec<Json>> = (0..rows).map(|r| (0..cols).map(|c| json!(r * 100 + c)).collect()).collect();
    s.execute("range.setValues", json!({"range": "A1", "values": values})).unwrap();
    s
}

fn pages(s: &mut Session, p: Json) -> Json {
    s.execute("file.printPreview", p).unwrap()
}

fn pdf_text(s: &mut Session, p: Json) -> String {
    let r = s.execute("file.exportPdf", p).unwrap();
    String::from_utf8_lossy(&crate::io::base64_decode(r["base64"].as_str().unwrap()).unwrap()).into_owned()
}

#[test]
fn choices_hold_for_one_print_and_are_not_written_into_the_file() {
    let mut s = numbers(100, 3);
    s.execute("pageLayout.pageSetup", json!({"paper": "A4", "footer": "own"})).unwrap();
    let file = |s: &Session| gridcraft_xlsx::write_xlsx(&s.doc().unwrap().wb).unwrap();
    let (before, undo, own) = (file(&s), s.doc().unwrap().undo.len(), pages(&mut s, json!({})));
    let dirty = s.doc().unwrap().is_dirty();

    let choices = json!({"paper": "A5", "orientation": "landscape", "scale": 50, "gridlines": true, "headings": true,
        "margins": {"left": 0.1, "right": 0.1}, "titleRows": "1:1", "footer": "for this print"});
    let one = &pages(&mut s, choices.clone())["pageList"][0];
    assert_eq!((&one["paper"], &one["orientation"], &one["scale"]), (&json!("A5"), &json!("landscape"), &json!(50.0)));
    let pdf = pdf_text(&mut s, choices.clone());
    assert!(pdf.contains("/MediaBox [0 0 595.28 419.53]"), "A5 landscape");
    assert!(pdf.contains("(for this print) Tj") && !pdf.contains("(own) Tj"));
    s.execute("file.print", choices).unwrap();

    assert_eq!(file(&s), before, "the file is the same, byte for byte");
    assert_eq!((s.doc().unwrap().undo.len(), s.doc().unwrap().is_dirty()), (undo, dirty), "nothing to undo or save");
    assert_eq!(pages(&mut s, json!({})), own, "the next print has the sheet's own settings");
}

#[test]
fn a_print_can_leave_the_print_area_out_or_have_another() {
    let mut s = numbers(20, 3);
    s.execute("pageLayout.pageSetup", json!({"printArea": "A1:B5"})).unwrap();
    let range = |v: Json| v["pageList"][0]["range"].clone();
    assert_eq!(range(pages(&mut s, json!({}))), "A1:B5");
    assert_eq!(range(pages(&mut s, json!({"printArea": ""}))), "A1:C20", "the whole sheet");
    assert_eq!(range(pages(&mut s, json!({"printArea": "B2:C9"}))), "B2:C9");
    assert_eq!(range(pages(&mut s, json!({"range": "C3:C4"}))), "C3:C4", "the selected cells");
}

#[test]
fn chosen_pages_print_with_the_numbers_they_have_in_the_whole() {
    let mut s = numbers(300, 1);
    s.execute("pageLayout.pageSetup", json!({"footer": "Page &P of &N"})).unwrap();
    let some = pages(&mut s, json!({"pages": "2-3, 7"}));
    assert_eq!((&some["pages"], &some["allPages"], &some["cut"]), (&json!(3), &json!(7), &json!(false)));
    let numbers: Vec<_> = some["pageList"].as_array().unwrap().iter().map(|p| p["page"].clone()).collect();
    assert_eq!(numbers, [2, 3, 7]);
    let pdf = pdf_text(&mut s, json!({"pages": "2-3, 7"}));
    assert!(pdf.contains("/Count 3"));
    assert!(pdf.contains("(Page 2 of 7) Tj") && pdf.contains("(Page 7 of 7) Tj") && !pdf.contains("(Page 1 of 7) Tj"));
    assert_eq!(pages(&mut s, json!({"pages": " "}))["pages"], 7, "nothing typed: all of them");
    for wrong in [json!("0"), json!("3-2"), json!("two"), json!("1,,2"), json!("-3"), json!(4), json!("8-9")] {
        let e = s.execute("file.exportPdf", json!({"pages": wrong})).unwrap_err().to_string();
        assert!(e.contains("page"), "{wrong}: {e}");
    }
}

#[test]
fn fitting_the_width_keeps_the_sheets_own_row_breaks() {
    let mut s = numbers(30, 15);
    s.execute("pageLayout.pageSetup", json!({"rowBreaks": [11], "colBreaks": ["C"]})).unwrap();
    let ranges = |v: Json| -> Vec<String> { v["pageList"].as_array().unwrap().iter().map(|p| p["range"].as_str().unwrap().to_string()).collect() };
    assert_eq!(ranges(pages(&mut s, json!({"fitWidth": 1, "fitHeight": 0}))), ["A1:O10", "A11:O30"]);
    assert_eq!(ranges(pages(&mut s, json!({"fitWidth": 1, "fitHeight": 1}))), ["A1:O30"]);
}

#[test]
fn a_print_that_leaves_pages_out_says_so() {
    let mut s = numbers(1, 1);
    s.execute("cell.set", json!({"cell": "A200000", "input": "end"})).unwrap();
    let v = s.execute("file.printPreview", json!({"page": 1})).unwrap();
    assert_eq!((&v["pages"], &v["cut"]), (&json!(MAX_PAGES), &json!(true)));
    // Exactly as many pages as there may be: 45 rows each, and nothing is left out.
    let full = format!("A1:A{}", 45 * MAX_PAGES);
    let v = s.execute("file.printPreview", json!({"page": 1, "range": full})).unwrap();
    assert_eq!((&v["pages"], &v["cut"]), (&json!(MAX_PAGES), &json!(false)));
}

#[test]
fn a_number_the_screen_shows_is_not_printed_as_hashes() {
    // The column fits the number in Calibri; Helvetica, which the page is set in, is wider.
    let mut s = numbers(1, 1);
    s.execute("cell.set", json!({"cell": "A1", "input": "1234567.89"})).unwrap();
    s.execute("home.numberFormat", json!({"range": "A1", "format": "#,##0.00"})).unwrap();
    let text = "1,234,567.89";
    let wide = gridcraft_pdf::text_width(Font::Helvetica, 11.0, text) / 0.75;
    let mut width = |font: &str, share: f32| {
        s.execute("home.fontName", json!({"range": "A1", "name": font})).unwrap();
        s.execute("home.columnWidth", json!({"cols": "A:A", "width": wide * share + 4.0})).unwrap();
        pdf_text(&mut s, json!({}))
    };
    let shown = format!("({text}) Tj");
    assert!(width("Calibri", 0.92).contains(&shown), "a little smaller, and whole");
    assert!(width("Arial", 0.98).contains(&shown));
    assert!(!width("Calibri", 0.8).contains(&shown), "too wide on screen as well");
    assert!(!width("Arial", 0.92).contains(&shown));
}
