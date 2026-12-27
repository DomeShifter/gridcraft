//! Card 668: the columns of a text file are wide enough for what stands in them.
use super::*;
use crate::cmd::format::wrap_text_width;
use gridcraft_core::parse::{LocaleScope, set_input_locale, set_number_separators};

fn widths(name: &str, text: &str) -> Vec<f32> {
    let wb = open_bytes(name, text.as_bytes()).unwrap().0;
    let sh = wb.sheet(0).unwrap();
    (0..sh.used_range().map_or(0, |u| u.end.col + 1)).map(|c| sh.col_width(c)).collect()
}

#[test]
fn a_text_files_columns_fit_what_stands_in_them() {
    let default = gridcraft_model::DEFAULT_COL_WIDTH;
    let long = "word ".repeat(80);
    let file = format!(
        "Day,Made,Few,,Note,Some,Big\r\n31/05/2026,14 September 2026 10:30:15,1,,{long},a name of some length,-1234567.891\r\n1/6/2026,,2,,x,,5\r\n"
    );
    for (name, text) in [("t.csv", file.clone()), ("t.tsv", file.replace(',', "\t"))] {
        let w = widths(name, &text);
        let fits = |col: usize, text: &str| w[col] >= wrap_text_width(text, gridcraft_model::DEFAULT_FONT_SIZE, false).min(300.0) + 5.0 || w[col] == 300.0;
        assert!(w[0] > default && w[0] < 110.0, "a date: {w:?}");
        assert!(w[1] > w[0] && fits(1, "14 September 2026 10:30:15"), "a date and time: {w:?}");
        assert_eq!((w[2], w[3], w[4]), (default, default, 300.0), "short, empty and long: {w:?}");
        assert!(w[5] > default && w[5] < 300.0, "{w:?}");
        assert!(w[6] > default, "a long number: {w:?}");
    }
    assert!(widths("t.csv", "").is_empty());
}

/// A server and a page work the widths out apart from each other, each in a region of its own.
#[test]
fn the_widths_are_the_same_in_every_region() {
    let text = "a,b,c\r\n03/04/2026,1234567.5,12/11/2026 9:05\r\n5/6/2026,0.000012345,\r\n";
    let plain = widths("t.csv", text);
    let _scope = LocaleScope::enter();
    set_input_locale(true, Some("dddd d mmmm yyyy"), Some("h:mm:ss AM/PM"), Some("yyyy-mm-dd h:mm"), Some("0.000"));
    set_number_separators(',', '.');
    assert_eq!(widths("t.csv", text), plain);
}

/// Run by hand (`--ignored --nocapture`): what the widths cost on a big file.
#[test]
#[ignore = "a measurement"]
fn time_of_a_hundred_thousand_rows() {
    let mut text = String::from("Day,Name,Amount,Note,Seen,Count\r\n");
    for i in 0..100_000u32 {
        let _ = write!(text, "{:02}/{:02}/2026,Name {i},{}.25,some words about row {i},2026-03-{:02} 10:{:02},{i}\r\n", i % 28 + 1, i % 12 + 1, i * 7, i % 28 + 1, i % 60);
    }
    for _ in 0..3 {
        let t = std::time::Instant::now();
        let mut wb = open_bytes("t.csv", text.as_bytes()).unwrap().0;
        let all = t.elapsed();
        let t = std::time::Instant::now();
        super::text_widths::fit(&mut wb);
        println!("TIME open with widths {all:?}, the widths alone {:?}", t.elapsed());
    }
}
