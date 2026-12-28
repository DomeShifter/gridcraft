use serde_json::json;

use super::pdf::Step;
use super::*;

fn session() -> Session {
    let mut s = Session::new();
    s.new_workbook();
    s.use_excel_defaults();
    let rows: Vec<Vec<Json>> = (1..=100).map(|i| vec![json!(format!("row {i}")), json!(i)]).collect();
    s.execute("range.setValues", json!({"range": "A1", "values": rows})).unwrap();
    s
}

fn job(s: &Session) -> PrintJob {
    PrintJob::from_params(s, &json!({}), "file.print").unwrap()
}

fn words(page: &Page) -> Vec<String> {
    page.steps().iter().filter_map(|s| if let Step::Text { text, .. } = s { Some(text.clone()) } else { None }).collect()
}

#[test]
fn a_previewed_page_has_the_words_of_that_page_of_the_pdf() {
    let mut s = session();
    s.execute("pageLayout.pageSetup", json!({"footer": "&P/&N"})).unwrap();
    let wb = &s.doc().unwrap().wb;
    let mut job = job(&s);
    let (pdf, n) = job.pdf(wb);
    assert_eq!((n, job.page_count()), (3, 3));
    let text = String::from_utf8_lossy(&pdf).into_owned();
    let streams: Vec<&str> = text.split("endstream").filter(|part| part.contains("stream\n")).collect();
    // Any page by itself and in any order, as somebody leafing through asks for them.
    for i in [2, 0, 1] {
        let page = job.page(wb, i).unwrap();
        assert_eq!(Some((page.width(), page.height())), job.page_size(i));
        let words = words(&page);
        assert!(words.contains(&format!("{}/3", i + 1)));
        assert_eq!(words.len(), streams[i].matches(" Tj").count(), "page {}", i + 1);
        assert!(words.iter().all(|w| streams[i].contains(&format!("({w}) Tj"))));
    }
    assert!(job.page(wb, 3).is_none());
}

#[test]
fn defaults_reach_only_sheets_that_say_nothing() {
    let mut s = session();
    s.print_defaults = PrintDefaults { paper: Some("A4".into()), fit_width: true };
    s.execute("range.setValues", json!({"range": "T1", "values": [["far right"]]})).unwrap();
    let first = |s: &Session, p: Json| PrintJob::from_params(s, &p, "file.print").unwrap().page_info(&s.doc().unwrap().wb, 0).unwrap();
    let silent = first(&s, json!({}));
    assert_eq!(silent["paper"], "A4");
    assert!(silent["columns"] == "A:T" && silent["scale"].as_f64().unwrap() < 100.0, "fitted: {silent}");
    assert_eq!(first(&s, json!({"paper": "Letter"}))["paper"], "Letter", "a choice beats the default");
    assert_eq!(s.doc().unwrap().wb.active().unwrap().print, PrintSettings::default(), "not written into the sheet");
    // Any setting of its own, and the sheet is not refitted; its own paper stays.
    s.execute("pageLayout.pageSetup", json!({"orientation": "landscape"})).unwrap();
    assert_eq!(first(&s, json!({}))["scale"], 100.0);
    s.execute("pageLayout.pageSetup", json!({"paper": "Legal"})).unwrap();
    assert_eq!(first(&s, json!({}))["paper"], "Legal");
}

#[test]
fn settings_that_equal_the_usual_ones_are_kept_when_somebody_chose_them() {
    let mut s = session();
    s.print_defaults = PrintDefaults { paper: Some("A4".into()), fit_width: true };
    s.execute("range.setValues", json!({"range": "T1", "values": [["far right"]]})).unwrap();
    let first = |s: &Session| PrintJob::from_params(s, &json!({}), "file.print").unwrap().page_info(&s.doc().unwrap().wb, 0).unwrap();
    s.execute("pageLayout.pageSetup", json!({"scale": 100})).unwrap();
    assert_eq!(first(&s)["scale"], 100.0, "actual size was chosen for this sheet");
    s.execute("pageLayout.pageSetup", json!({"paper": "Letter"})).unwrap();
    assert_eq!(first(&s)["paper"], "Letter", "and so was Letter");
}

/// The Page Layout tab's own two commands, as `pageLayout.pageSetup` above.
#[test]
fn a_paper_and_a_scale_chosen_on_the_page_layout_tab_count_as_chosen() {
    let mut s = session();
    s.print_defaults = PrintDefaults { paper: Some("A4".into()), fit_width: true };
    s.execute("range.setValues", json!({"range": "T1", "values": [["far right"]]})).unwrap();
    let first = |s: &Session| PrintJob::from_params(s, &json!({}), "file.print").unwrap().page_info(&s.doc().unwrap().wb, 0).unwrap();
    s.execute("pageLayout.scaleToFit", json!({"scale": 100})).unwrap();
    assert_eq!(first(&s)["scale"], 100.0, "actual size");
    s.execute("pageLayout.size", json!({"paper": "Letter"})).unwrap();
    assert_eq!(first(&s)["paper"], "Letter");
    let bytes = crate::io::save_bytes(&s.doc().unwrap().wb, "Plan.xlsx").unwrap();
    let back = crate::io::open_bytes("Plan.xlsx", &bytes).unwrap().0;
    assert_eq!(back.active().unwrap().print, s.doc().unwrap().wb.active().unwrap().print, "and the file keeps both");
}

#[test]
fn a_command_says_what_it_returns() {
    let mut s = session();
    let said = s.execute("file.printPreview", json!({})).unwrap();
    let about = specs().into_iter().find(|c| c.id == "file.printPreview").unwrap().params;
    assert_eq!(about.contains("lettersLeftOut"), said.get("lettersLeftOut").is_some(), "{about}");
}
