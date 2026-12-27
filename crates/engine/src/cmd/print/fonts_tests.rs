//! A print in the host's own fonts, what it leaves out, and what it says about it.
#![allow(clippy::unwrap_used, reason = "tests")]
use std::sync::Arc;

use serde_json::json;

use super::pdf::{FaceSource, Step, own_font};
use super::*;

fn session() -> Session {
    let mut s = Session::new();
    s.new_workbook();
    s
}

/// The host has Hack for headings and headers, and Ubuntu for every named font but "Missing".
fn with_fonts() -> Session {
    let mut s = session();
    s.print_fonts = PrintFonts::new(|wanted| {
        let (name, data) = match wanted.name {
            None => ("plain", epaint_default_fonts::HACK_REGULAR),
            Some("Missing") => return None,
            Some(_) if wanted.bold => ("bold", epaint_default_fonts::UBUNTU_LIGHT),
            Some(_) => ("named", epaint_default_fonts::UBUNTU_LIGHT),
        };
        own_font(name, &[FaceSource { data: Arc::new(data), index: 0, scale: 1.0, down: 0.0 }], None)
    });
    s
}

fn page(s: &Session, p: Json) -> Page {
    PrintJob::from_params(s, &p, "file.print").unwrap().page(&s.doc().unwrap().wb, 0).unwrap()
}

fn font_of(page: &Page, words: &str) -> String {
    let found = page.steps().iter().find_map(|s| if let Step::Text { text, font, .. } = s { (text == words).then_some(*font) } else { None });
    match found.unwrap() {
        Font::Own(own) => own.name(),
        standard => format!("{standard:?}"),
    }
}

#[test]
fn each_text_is_set_in_the_hosts_font_for_it() {
    let mut s = with_fonts();
    s.execute("range.setValues", json!({"range": "A1", "values": [["Dvořák"], ["Ελλάδα"], ["other"]]})).unwrap();
    s.execute("home.bold", json!({"range": "A2"})).unwrap();
    s.execute("home.fontName", json!({"range": "A3", "name": "Missing"})).unwrap();
    s.execute("pageLayout.pageSetup", json!({"headings": true, "footer": "foot"})).unwrap();
    let page = page(&s, json!({}));
    assert_eq!([font_of(&page, "Dvořák"), font_of(&page, "Ελλάδα"), font_of(&page, "other")], ["named", "bold", "Helvetica"]);
    assert_eq!([font_of(&page, "A"), font_of(&page, "foot")], ["plain", "plain"]);
    let mut used = s.print_fonts.used();
    used.sort();
    let own = gridcraft_model::Style::default().font.name;
    let mut wanted = [(own.clone(), false, false), (own, true, false), ("Missing".to_string(), false, false)];
    wanted.sort();
    assert_eq!(used, wanted, "the fonts asked for");
}

#[test]
fn a_host_without_fonts_prints_in_the_standard_ones() {
    let mut s = session();
    s.execute("cell.set", json!({"cell": "A1", "input": "x"})).unwrap();
    assert_eq!(font_of(&page(&s, json!({})), "x"), "Helvetica");
}

/// A row of no height has no line of its own: a million of them filled the page, and its words
/// were left out.
#[test]
fn hidden_rows_and_columns_draw_no_gridlines() {
    let mut s = session();
    s.execute("range.setValues", json!({"range": "A1", "values": [["start"]]})).unwrap();
    s.execute("cell.set", json!({"cell": "D900", "input": "end"})).unwrap();
    s.execute("home.hideRows", json!({"rows": "2:899"})).unwrap();
    s.execute("home.hideColumns", json!({"cols": "B:C"})).unwrap();
    let page = page(&s, json!({"gridlines": true}));
    let lines = page.steps().iter().filter(|s| matches!(s, Step::Line { .. })).count();
    assert_eq!(font_of(&page, "end"), "Helvetica");
    assert_eq!(lines, 6, "around two columns and two rows");
}

/// A letter the PDF has no room for is an empty box, and the answer says how many there are.
#[test]
fn a_print_says_when_letters_were_left_out() {
    let mut s = session();
    let draw: pdf::DrawLetter = Arc::new(|letter, _| {
        let mut n = letter.chars().next()? as u32;
        // Nothing to pack: a megabyte each.
        let mut noise = || {
            n ^= n << 13;
            n ^= n >> 17;
            n ^= n << 5;
            n as u8
        };
        let rgba = (0..4 * 512 * 512).map(|_| noise()).collect();
        Some(pdf::LetterPicture { width: 512, height: 512, rgba, colour: true, em: 512.0, left: 0.0, top: 512.0, advance: 512.0 })
    });
    s.print_fonts = PrintFonts::new(move |_| {
        let face = FaceSource { data: Arc::new(epaint_default_fonts::UBUNTU_LIGHT), index: 0, scale: 1.0, down: 0.0 };
        own_font("draws", &[face], Some(draw.clone()))
    });
    let mut fill = |from: u32, to: u32| {
        let rows: Vec<Vec<String>> = (from..to).map(|n| vec![char::from_u32(0x4E00 + n).unwrap().to_string()]).collect();
        s.execute("range.setValues", json!({"range": "A1", "values": rows})).unwrap();
        ["file.exportPdf", "file.print"].map(|id| s.execute(id, json!({})).unwrap()["lettersLeftOut"].as_u64().unwrap())
    };
    assert_eq!(fill(0, 5), [0, 0]);
    let [pdf, print] = fill(0, 40);
    assert!(pdf == print && (5..15).contains(&pdf), "{pdf} of 40 megabytes");
}

#[test]
fn a_print_says_when_pages_were_left_out() {
    let mut s = session();
    s.execute("cell.set", json!({"cell": "A1", "input": "start"})).unwrap();
    s.execute("cell.set", json!({"cell": "A200000", "input": "end"})).unwrap();
    let cut = |s: &mut Session, id: &str, p: Json| s.execute(id, p).unwrap()["cut"].clone();
    assert_eq!(cut(&mut s, "file.exportPdf", json!({})), true);
    assert_eq!(cut(&mut s, "file.print", json!({})), true);
    assert_eq!(cut(&mut s, "file.print", json!({"pages": "1-2"})), false, "all that was asked for is there");
    assert_eq!(cut(&mut s, "file.exportPdf", json!({"range": "A1:B20"})), false);
}
