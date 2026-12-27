//! Card 668: a text file keeps its dates, whoever's region reads and writes it.
use super::*;
use crate::Session;
use gridcraft_core::parse::{LocaleScope, set_input_locale, set_number_separators};
use serde_json::json;

/// A region in force on this thread until dropped.
fn region(day_first: bool, date: &str) -> LocaleScope {
    let scope = LocaleScope::enter();
    set_input_locale(day_first, Some(date), Some("h:mm:ss AM/PM"), Some("yyyy-mm-dd h:mm"), Some("0.000"));
    if day_first {
        set_number_separators(',', '.');
    }
    scope
}

const UK: (bool, &str) = (true, "dd/mm/yyyy");
const US: (bool, &str) = (false, "m/d/yyyy");

/// `text` read in one region and written in another.
fn through(text: &str, read: (bool, &str), write: (bool, &str)) -> String {
    let wb = {
        let _r = region(read.0, read.1);
        open_bytes("t.csv", text.as_bytes()).unwrap().0
    };
    let _w = region(write.0, write.1);
    String::from_utf8(save_bytes(&wb, "t.csv").unwrap()).unwrap()
}

#[test]
fn dates_and_times_go_back_as_they_came() {
    for column in [
        "31/05/2026,03/04/2026,12/11/2026",
        "5/6/2026,12/11/2026,31/5/2026",
        "5/06/2026,12/11/2026",
        "12/31/2026,1/2/2026",
        "31.05.26,03.04.26,1.2.3",
        "31-05-2026,3-4-2026",
        "2026-03-04,2026/3/4,2026.03.04,2026-3-14,2026-12-31",
        "4-Mar-2026,04-Mar-26,4 March 2026,14 May 2026",
        "\"Mar 4, 2026\",\"March 14, 2026\",Mar-26,March 2026,4-Mar",
        "3/4,03/04,12/11,03/2026,3-4",
        "31/05/2026 09:30,03/04/2026 10:30:15,1/2/2026 9:05,03/04/2026 23:59:59",
        "2026-03-04 10:30,4-Mar-26 09:15",
        "9:30,09:30,23:59:59,00:00,25:00,100:15:30,10:30:15.250",
        "9:30 AM,12:00 PM,09:30 PM,10:30:15 AM,3/4/2026 9:30 PM",
        "31/05/1935,01/02/1901,03/04/3026",
    ] {
        // Each value in a column of its own, and all in one.
        for text in [format!("{column}\r\n"), if column.contains('"') { continue } else { column.replace(',', "\r\n") + "\r\n" }] {
            for (read, write) in [(UK, US), (US, UK), (UK, UK), (US, US)] {
                assert_eq!(through(&text, read, write), text, "read {read:?}, written {write:?}");
            }
        }
    }
}

/// Condition of the design's reader: the bytes don't depend on the region that read them, or on the one that writes.
#[test]
fn random_date_columns_are_the_same_bytes_in_every_region() {
    let mut seed = 0x668_u64;
    let mut next = |n: u64| {
        seed = seed.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1_442_695_040_888_963_407);
        (seed >> 33) % n
    };
    let pick = |i: u64, of: &[&'static str]| of[i as usize % of.len()];
    let mut dates = 0;
    for round in 0..400 {
        let sep = pick(next(3), &["/", "-", "."]);
        let (kind, two_digit_year, only_low) = (next(4), next(3) == 0, next(2) == 0);
        let mut text = String::from("When,No\r\n");
        for row in 0..1 + next(12) {
            let (a, b) = (1 + next(if only_low { 12 } else { 31 }), 1 + next(12));
            let (a, b) = if kind == 3 { (b, a) } else { (a, b) };
            let year = if two_digit_year { format!("{:02}", next(100)) } else { (1900 + next(300)).to_string() };
            // Padded, short, or as it comes.
            let two = |n: u64, short: u64| if kind == 0 || kind != 1 && short == 0 { format!("{n:02}") } else { n.to_string() };
            let (sa, sb) = (next(2), next(2));
            let time = match next(6) {
                0 => format!(" {:02}:{:02}", next(24), next(60)),
                1 => format!(" {}:{:02}:{:02}", next(24), next(60), next(60)),
                2 => format!(" {}:{:02} {}", 1 + next(12), next(60), pick(next(2), &["AM", "PM"])),
                _ => String::new(),
            };
            text.push_str(&format!("{}{sep}{}{sep}{year}{time},{row}\r\n", two(a, sa), two(b, sb)));
        }
        for (read, write) in [(UK, US), (US, UK)] {
            assert_eq!(through(&text, read, write), text, "round {round}, read {read:?}");
        }
        let _r = region(true, "dd/mm/yyyy");
        let (wb, _) = open_bytes("t.csv", text.as_bytes()).unwrap();
        dates += wb.sheet(0).unwrap().cells.iter().filter(|(c, cell)| c.col == 0 && matches!(cell.value, gridcraft_core::Value::Number(_))).count();
    }
    assert!(dates > 1500, "most of them are read as dates: {dates}");
}

/// Dates and times in any form somebody might write, in columns longer than the first look at them: open and save
/// changes nothing. Not a list of forms we know: day, month, year, time, spaces and case are thrown together.
#[test]
fn whatever_a_date_looks_like_the_file_stays_the_same() {
    use std::fmt::Write as _;
    const CANADA: (bool, &str) = (false, "yyyy-mm-dd");
    let mut seed = 0x1697_u64;
    let mut next = |n: usize| {
        seed = seed.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1_442_695_040_888_963_407);
        (seed >> 33) as usize % n
    };
    let (mut dates, mut fields) = (0, 0);
    let mut changed: Vec<String> = vec![];
    for round in 0..60 {
        let rows = 230 + next(200);
        // A column has a form of its own, and now and then a field in any other; some start with a word for long.
        let own: Vec<(usize, usize)> = (0..6).map(|_| (next(12), next(14))).collect();
        let first: Vec<usize> = (0..6).map(|_| if next(3) == 0 { 210 } else { 0 }).collect();
        let mut table: Vec<Vec<String>> = vec![];
        for row in 0..rows {
            let mut line = vec![];
            for (&(form, clock), &from) in own.iter().zip(&first) {
                let odd = next(12) == 0;
                let (form, clock) = if odd { (next(12), next(14)) } else { (form, clock) };
                line.push(if row < from { "open".into() } else { any_date(form, clock, odd, &mut next) });
            }
            table.push(line);
        }
        let mut text = String::from("a,b,c,d,e,f\r\n");
        for line in &table {
            let quoted: Vec<String> = line.iter().map(|f| if f.contains(',') { format!("\"{f}\"") } else { f.clone() }).collect();
            let _ = write!(text, "{}\r\n", quoted.join(","));
        }
        for who in [UK, US, CANADA] {
            let back = through(&text, who, who);
            changed.extend(text.lines().zip(back.lines()).filter(|(a, b)| a != b).map(|(a, b)| format!("{round} {who:?}: {a}  ->  {b}")));
            assert!(back == text || !changed.is_empty(), "round {round}: only the line ends differ");
            let _r = region(who.0, who.1);
            let (wb, _) = open_bytes("t.csv", text.as_bytes()).unwrap();
            let cells = wb.sheet(0).unwrap().cells.iter().filter(|(_, cell)| matches!(cell.value, gridcraft_core::Value::Number(_)));
            dates += cells.count();
            fields += table.iter().flatten().filter(|f| *f != "open").count();
        }
    }
    println!("RANDOM {} lines changed; {dates} of {fields} fields are dates", changed.len());
    assert!(changed.is_empty(), "{} lines changed, as:\n{}", changed.len(), changed.iter().step_by(changed.len() / 12 + 1).cloned().collect::<Vec<_>>().join("\n"));
    assert!(dates * 2 > fields, "most of them are still read as dates: {dates} of {fields}");
}

/// A made-up date (`form`) with a time (`clock`); `odd`: also in ways hardly anybody writes.
fn any_date(form: usize, clock: usize, odd: bool, next: &mut impl FnMut(usize) -> usize) -> String {
    let (d, m, y) = (1 + next(28), 1 + next(12), 1905 + next(200));
    let (h, min, s) = (next(24), next(60), next(60));
    let long = ["January", "February", "March", "April", "May", "June", "July", "August", "September", "October", "November", "December"][m - 1];
    let short = &long[..3];
    let date = match form {
        0 => format!("{d:02}/{m:02}/{y}"),
        1 => format!("{d}/{m}/{y}"),
        2 => format!("{m}/{d}/{y}"),
        3 => format!("{y}-{m:02}-{d:02}"),
        4 => format!("{d:02}.{m:02}.{:02}", y % 100),
        5 => format!("{d}-{short}-{y}"),
        6 => format!("{d} {long} {y}"),
        7 => format!("{long} {d}, {y}"),
        8 => format!("{d:02}-{m:02}-{y}"),
        9 => format!("{y}/{m}/{d}"),
        10 => String::new(),
        _ => format!("{short} {d:02}, {y}"),
    };
    let half = if h < 12 { "AM" } else { "PM" };
    let h12 = (h + 11) % 12 + 1;
    let time = match clock {
        0 => format!("{h:02}:{min:02}"),
        1 => format!("{h}:{min:02}"),
        2 => format!("{h:02}:{min:02}:{s:02}"),
        3 => format!("{h12}:{min:02} {half}"),
        4 => format!("{h:02}:{min:02}:{s:02}.{:03}", next(1000)),
        5 if odd => format!("{h:02}:{min:02}:{s:02}.{:06}", next(1_000_000)),
        6 if odd => format!("{h12}:{min:02}{}", half.to_lowercase()),
        7 if odd => ["24:00", "24:00:00", "00:00", "12:00 AM", "99:59", "10:30:60", "9 PM", "7:5"][next(8)].to_string(),
        _ if form == 10 => format!("{h:02}:{min:02}"),
        _ => String::new(),
    };
    let between = if date.is_empty() || time.is_empty() { "" } else if odd { [" ", "  ", "T", ", ", " at "][next(5)] } else { " " };
    let text = format!("{date}{between}{time}");
    match if odd { next(9) } else { 8 } {
        0 => text.to_lowercase(),
        1 => text.to_uppercase(),
        2 => format!(" {text}"),
        3 => format!("{text} "),
        4 => text.replace(['/', '-'], " / "),
        5 => text.replace("Sep", "Sept"),
        6 => format!("{text}Z"),
        7 => ["Mon ", "Friday, ", "~", "'"][next(4)].to_string() + &text,
        _ => text,
    }
}

/// What the independent reader found on 27 December.
#[test]
fn a_date_that_cannot_be_written_back_stays_text() {
    let late = "word\r\n".repeat(300) + "31/05/2026\r\n";
    for text in [
        late.as_str(),
        "2026-03-04 10:30:15.123456\r\n",
        "4 march 2031 10:30\r\n",
        "31/05/2026 24:00\r\n",
        "10:30:15.1234\r\n",
        "4 Sept 2026\r\n",
        "4-MAR-2026\r\n",
        "3 / 4 / 2026\r\n",
        " 31/05/2026\r\n",
        "9:30 pm\r\n",
        "'31/05/2026\r\n",
        "'tis\r\n",
    ] {
        for who in [UK, US] {
            assert_eq!(through(text, who, who), text);
        }
    }
    let _r = region(UK.0, UK.1);
    let sheet = |text: &str| open_bytes("t.csv", text.as_bytes()).unwrap().0;
    assert!(matches!(sheet(&late).sheet(0).unwrap().value(CellRef::new(300, 0)), gridcraft_core::Value::Number(_)), "a late date is a date");
    assert_eq!(sheet("4-MAR-2026\r\n").sheet(0).unwrap().value(CellRef::new(0, 0)), gridcraft_core::Value::text("4-MAR-2026"));
}

/// The file after `typed` was entered by somebody whose region is `who`, in a file read in region `file`.
fn typed(text: &str, file: (bool, &str), who: (bool, &str), typed: &[(&str, &str)]) -> String {
    let mut s = Session::new();
    {
        let _r = region(file.0, file.1);
        s.execute("file.open", json!({"name": "t.csv", "base64": base64_encode(text.as_bytes())})).unwrap();
    }
    let _r = region(who.0, who.1);
    for (cell, input) in typed {
        s.execute("cell.set", json!({"cell": cell, "input": input})).unwrap();
    }
    String::from_utf8(save_bytes(&s.active().unwrap().wb, "t.csv").unwrap()).unwrap()
}

#[test]
fn a_new_date_takes_the_form_of_its_column_then_of_the_file() {
    // Somebody in America types 4 March: what is typed means what it means there, the file keeps its own order.
    let file = "Day,Other\r\n31.5.2026,x\r\n";
    assert_eq!(typed(file, UK, US, &[("A3", "3/4/2026")]), "Day,Other\r\n31.5.2026,x\r\n4.3.2026,\r\n");
    assert_eq!(typed(file, UK, US, &[("B3", "3/4/2026")]), "Day,Other\r\n31.5.2026,x\r\n,04/03/2026\r\n");
    assert_eq!(typed(file, US, UK, &[("B3", "3/4/2026")]), "Day,Other\r\n31.5.2026,x\r\n,4/3/2026\r\n");
    assert_eq!(typed(file, UK, US, &[("A1", "3/4/2026")]), "4.3.2026,Other\r\n31.5.2026,x\r\n", "no date above, one below");
    assert_eq!(typed(file, UK, UK, &[("A2", "3/4/2026")]), "Day,Other\r\n3.4.2026,x\r\n", "a changed date");
    assert_eq!(typed(file, UK, UK, &[("A3", "3/4/2026 9:05")]), "Day,Other\r\n31.5.2026,x\r\n3.4.2026 09:05,\r\n");
    assert_eq!(typed("a\r\n1/2/2026 9:05\r\n", UK, UK, &[("A3", "3/4/2026 9:05:07"), ("A4", "5/4/2026")]), "a\r\n1/2/2026 9:05\r\n3/4/2026 09:05:07\r\n5/4/2026\r\n");
    // A region's own format that would be read back as another day, or not at all, is not used.
    for (date, want) in [("m/d/yyyy", "03/04/2026"), ("dddd, d mmmm yyyy", "03/04/2026"), ("d/m/yy", "03/04/2026"), ("yyyy-mm-dd", "2026-04-03"), ("d mmm yyyy", "3 Apr 2026")] {
        assert_eq!(typed("a\r\n", (true, date), UK, &[("A2", "3/4/2026")]), format!("a\r\n{want}\r\n"), "{date}");
    }
}

#[test]
fn a_two_digit_year_never_comes_back_in_another_century() {
    assert_eq!(typed("a\r\n31/05/26\r\n", UK, UK, &[("A3", "3/4/2035"), ("A4", "3/4/2029")]), "a\r\n31/05/26\r\n03/04/2035\r\n03/04/29\r\n");
}

/// One thread after the other file, and two at once: the order of day and month stays with its own file.
#[test]
fn two_files_of_two_regions_keep_their_own_order() {
    let april = |day_first: bool| {
        let _r = region(day_first, if day_first { "dd/mm/yyyy" } else { "m/d/yyyy" });
        let (wb, _) = open_bytes("t.csv", b"03/04/2026\r\n").unwrap();
        crate::display::format(&wb.sheet(0).unwrap().value(CellRef::new(0, 0)), "mmmm", &wb).text
    };
    assert_eq!([april(true), april(false), april(true)], ["April", "March", "April"]);
    std::thread::scope(|s| {
        let two = [true, false].map(|day_first| s.spawn(move || (0..300).map(|_| april(day_first)).collect::<std::collections::BTreeSet<_>>()));
        let [uk, us] = two.map(|t| t.join().unwrap());
        assert_eq!((uk.len(), us.len()), (1, 1));
        assert!(uk.contains("April") && us.contains("March"));
    });
}

#[test]
fn a_file_cut_on_opening_is_never_written_as_text() {
    let wide = format!("a{}last\r\n", ",".repeat(gridcraft_core::MAX_COLS as usize));
    let (wb, warnings) = open_bytes("wide.csv", wide.as_bytes()).unwrap();
    assert!(wb.csv_cut && warnings.iter().any(|w| w.contains("read only")), "{warnings:?}");
    for name in ["wide.csv", "other.tsv"] {
        assert_eq!(save_bytes(&wb, name).unwrap_err().to_string(), CUT_FILE);
    }
    assert!(save_bytes(&wb, "part.xlsx").is_ok());
    let again: Workbook = serde_json::from_slice(&serde_json::to_vec(&wb).unwrap()).unwrap();
    assert!(again.csv_cut, "a tab that gets the workbook from the server knows it too");
}
