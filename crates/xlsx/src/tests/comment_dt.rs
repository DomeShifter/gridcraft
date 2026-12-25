//! StarSheets card 113: a threaded comment's `dT` is written the way Excel writes it (UTC, no zone
//! designator, two decimals of seconds: `2026-12-20T09:12:05.37`, MS-XLSX CT_ThreadedComment `dT`,
//! an xsd:dateTime). The reader keeps taking both forms (with or without `Z`, any decimals).

use std::io::Read;

use gridcraft_core::CellRef;
use gridcraft_model::{Comment, Workbook};

use crate::{excel_dt, read_xlsx, write_xlsx};

fn parts(bytes: &[u8]) -> Vec<(String, Vec<u8>)> {
    let mut z = zip::ZipArchive::new(std::io::Cursor::new(bytes.to_vec())).unwrap();
    (0..z.len())
        .map(|i| {
            let mut f = z.by_index(i).unwrap();
            let mut d = vec![];
            f.read_to_end(&mut d).unwrap();
            (f.name().to_string(), d)
        })
        .collect()
}

fn threaded_part(bytes: &[u8]) -> String {
    let p = parts(bytes).into_iter().find(|(n, _)| n.starts_with("xl/threadedComments/")).expect("a threadedComments part");
    String::from_utf8(p.1).unwrap()
}

fn dts(xml: &str) -> Vec<String> {
    xml.split(" dT=\"").skip(1).map(|s| s.split('"').next().unwrap().to_string()).collect()
}

fn book(dates: &[&str]) -> Workbook {
    let mut wb = Workbook::new();
    let s = std::sync::Arc::make_mut(&mut wb.sheets[0]);
    s.comments.insert(
        CellRef::new(0, 0),
        Comment {
            author: "Ann".into(),
            text: "thread".into(),
            replies: (1..dates.len()).map(|i| ("Bob".to_string(), format!("reply {i}"))).collect(),
            threaded: true,
            resolved: false,
            visible: false,
            dates: dates.iter().map(|d| d.to_string()).collect(),
            note_box: None,
            id: String::new(),
        },
    );
    wb
}

#[test]
fn comment_dates_are_written_in_excels_own_form() {
    let wb = book(&[
        "2026-12-20T09:12:05Z",          // what StarSheets sends
        "2026-12-20T10:12:05.375+01:00", // an offset: moved to UTC, cut to two decimals
        "2026-12-20T09:12:05.37",        // Excel's own: unchanged
        "",                              // unknown: no dT
        "not a date",                    // never written
        "2026-01-01T00:30:00+01:00",     // crosses midnight and the year back
        "2026-03-01T23:59:59.9-01:00",   // one decimal, west of UTC, into the next day
    ]);
    let xml = threaded_part(&write_xlsx(&wb).unwrap());
    assert_eq!(
        dts(&xml),
        vec!["2026-12-20T09:12:05.00", "2026-12-20T09:12:05.37", "2026-12-20T09:12:05.37", "2025-12-31T23:30:00.00", "2026-03-02T00:59:59.90"]
    );
    assert!(!xml.contains("Z\""), "no zone designator: {xml}");
}

#[test]
fn excel_dt_forms() {
    assert_eq!(excel_dt("2026-12-20T09:12:05").as_deref(), Some("2026-12-20T09:12:05.00"));
    assert_eq!(excel_dt("2024-02-29T12:00:00.123456Z").as_deref(), Some("2024-02-29T12:00:00.12"));
    for bad in
        ["", "2026-12-20", "2026-12-20 09:12:05", "2026-13-20T09:12:05", "2026-12-20T09:12:05.", "2026-12-20T09:12:05+1", "2026-12-20T09:12:05<x>"]
    {
        assert_eq!(excel_dt(bad), None, "{bad}");
    }
}

/// A part as Excel writes it (zoneless) next to one with `Z`: both read; saved again they keep
/// the same instant, in Excel's form.
#[test]
fn excels_own_dates_read_and_round_trip_to_the_same_instant() {
    let good = write_xlsx(&book(&["2026-01-01T00:00:00Z", "2026-01-01T00:00:00Z"])).unwrap();
    let ns = r#"xmlns="http://schemas.microsoft.com/office/spreadsheetml/2018/threadedcomments""#;
    let hand = format!(
        r#"<ThreadedComments {ns}><threadedComment ref="A1" dT="2026-12-20T09:12:05.37" personId="{{P}}" id="{{T}}"><text>thread</text></threadedComment><threadedComment ref="A1" dT="2026-12-20T09:40:00Z" personId="{{P}}" id="{{R}}" parentId="{{T}}"><text>reply</text></threadedComment></ThreadedComments>"#
    );
    let mut ps = parts(&good);
    for (name, bytes) in &mut ps {
        if name.starts_with("xl/threadedComments/") {
            *bytes = hand.clone().into_bytes();
        }
    }
    let refs: Vec<(&str, &[u8])> = ps.iter().map(|(n, d)| (n.as_str(), d.as_slice())).collect();
    let (wb, _) = read_xlsx(&super::make_zip(&refs)).unwrap();
    let c = &wb.sheets[0].comments[&CellRef::new(0, 0)];
    assert_eq!(c.replies.len(), 1);
    assert_eq!(c.dates, vec!["2026-12-20T09:12:05.37", "2026-12-20T09:40:00Z"]);
    let again = threaded_part(&write_xlsx(&wb).unwrap());
    assert_eq!(dts(&again), vec!["2026-12-20T09:12:05.37", "2026-12-20T09:40:00.00"]);
}
