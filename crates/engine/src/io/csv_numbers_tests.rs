//! Card 668: opening and saving a text file changes no field, whatever stands in it.
use super::*;
use crate::Session;
use gridcraft_core::Value;
use gridcraft_core::parse::{LocaleScope, set_input_locale, set_number_separators};
use serde_json::json;

const REGIONS: [(bool, &str); 3] = [(true, "dd/mm/yyyy"), (false, "m/d/yyyy"), (false, "yyyy-mm-dd")];

/// A region in force on this thread until dropped; the day-first one writes 1.234,5.
fn region((day_first, date): (bool, &str)) -> LocaleScope {
    let scope = LocaleScope::enter();
    set_input_locale(day_first, Some(date), Some("h:mm:ss AM/PM"), Some("yyyy-mm-dd h:mm"), Some("#,##0.00"));
    if day_first {
        set_number_separators(',', '.');
    }
    scope
}

fn read(name: &str, text: &str) -> Workbook {
    open_bytes(name, text.as_bytes()).unwrap().0
}

fn write(name: &str, wb: &Workbook) -> String {
    String::from_utf8(save_bytes(wb, name).unwrap()).unwrap()
}

fn value(wb: &Workbook, row: u32, col: u32) -> Value {
    wb.sheet(0).unwrap().value(CellRef::new(row, col))
}

/// The file after `typed` was entered.
fn typed(text: &str, typed: &[(&str, &str)]) -> String {
    let mut s = Session::new();
    s.execute("file.open", json!({"name": "t.csv", "base64": base64_encode(text.as_bytes())})).unwrap();
    for (cell, input) in typed {
        s.execute("cell.set", json!({"cell": cell, "input": input})).unwrap();
    }
    write("t.csv", &s.active().unwrap().wb)
}

fn seeded(mut seed: u64) -> impl FnMut(usize) -> usize {
    move |n| {
        seed = seed.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1_442_695_040_888_963_407);
        (seed >> 33) as usize % n
    }
}

/// A made-up field of `kind`; `odd`: with something around or in it that hardly anybody writes.
fn any_field(kind: usize, odd: bool, next: &mut impl FnMut(usize) -> usize) -> String {
    let number = |n: usize, next: &mut dyn FnMut(usize) -> usize| (0..n).map(|_| char::from(b'0' + next(10) as u8)).collect::<String>();
    let size = 1 + next(7);
    let (whole, two) = (next(10_usize.pow(size as u32)), next(100));
    let grouped = |n: usize| {
        if n < 1000 {
            n.to_string()
        } else if n < 1_000_000 {
            format!("{},{:03}", n / 1000, n % 1000)
        } else {
            format!("{},{:03},{:03}", n / 1_000_000, n / 1000 % 1000, n % 1000)
        }
    };
    let text = match kind {
        0 => whole.to_string(),
        1 => format!("{whole}.{two:02}"),
        2 => format!("{}.{two:02}", grouped(whole)),
        3 => grouped(whole),
        4 => format!("{}{}.{two:02}", ["$", "\u{a3}", "\u{20ac}", "-$", "$-"][next(5)], grouped(whole)),
        5 => format!("{}{}%", next(100), ["", ".5", ".50", ".125"][next(4)]),
        6 => number(size + 1, next),
        7 => {
            let n = 14 + next(9);
            number(n, next)
        }
        8 => {
            let n = 1 + next(20);
            format!("{}.{}", next(1000), number(n, next))
        }
        9 => format!("{}{}/{}", ["", "0 ", "3 ", "31 ", "-2 "][next(5)], 1 + next(20), [2, 4, 8, 16, 32, 64, 7, 100, 2026][next(9)]),
        10 => ["TRUE", "FALSE", "true", "False", "yes"][next(5)].into(),
        11 => ["#N/A", "#n/a", "#DIV/0!", "#REF!", "#VALUE!", "#NAME?", "#NULL!", "#NUM!", "#", "#1"][next(10)].into(),
        12 => format!("{}{}{}{}", 1 + next(9), ["", ".0", ".25"][next(3)], ["e", "E", "E+", "e-", "E-0", "E+0"][next(6)], 1 + next(9)),
        13 => format!("({}{}.{two:02})", ["", "$"][next(2)], grouped(whole)),
        14 => [
            ".5",
            "5.",
            "-0",
            "-0.00",
            "0",
            "0.0",
            "00",
            "+5",
            "+44 20 7946 0000",
            "+442079460000",
            "-.5",
            "1,2",
            "1,23,456",
            "0,123",
            "1 000",
            "1.234,56",
            "1'000",
            "--5",
            "- 5",
            "5-",
            "1_000",
            "0x1F",
            "NaN",
            "inf",
            "1e999",
            "1e-7",
            "0.0000001",
        ][next(27)]
        .into(),
        15 => format!("{:02}/{:02}/{}", 1 + next(28), 1 + next(12), 1950 + next(100)),
        16 => format!("{:02}:{:02}{}", next(24), next(60), ["", ":07", ":07.5", ":07.1234"][next(4)]),
        _ => ["", "word", "two words", "caf\u{e9}", "say \"hi\"", "a;b", "line\nbreak", "=1+1", "=SUM(A1:A2)", "@x", "-x", "+x", "'", "''7"]
            [next(14)]
        .into(),
    };
    match if odd { next(9) } else { 8 } {
        0 => format!(" {text}"),
        1 => format!("{text} "),
        2 => format!("'{text}"),
        3 => format!("={text}"),
        4 => format!("-{text}"),
        5 => format!("+{text}"),
        6 => format!("0{text}"),
        7 => format!("\u{a0}{text}"),
        _ => text,
    }
}

/// Every kind of field in columns of one kind with others in between, .csv and .tsv, in three regions: open and save
/// changes nothing, and one changed field changes no other. Not a list of forms we know.
#[test]
fn whatever_stands_in_a_file_stays_the_same() {
    const COLS: usize = 7;
    let mut next = seeded(0x668b);
    let mut changed: Vec<String> = vec![];
    let (mut plain, mut numbers) = (0, 0);
    for round in 0..90 {
        let rows = if round % 10 == 0 { 230 + next(100) } else { 1 + next(40) };
        let kinds: Vec<usize> = (0..COLS).map(|_| next(18)).collect();
        let table: Vec<Vec<(usize, String)>> = (0..rows)
            .map(|_| {
                kinds
                    .iter()
                    .map(|&own| {
                        let kind = if next(10) == 0 { next(18) } else { own };
                        let odd = next(8) == 0;
                        (if odd { 99 } else { kind }, any_field(kind, odd, &mut next))
                    })
                    .collect()
            })
            .collect();
        let (name, delimiter) = [("t.csv", ','), ("t.tsv", '\t')][next(2)];
        let quoted = |f: &str| if f.contains([delimiter, '"', '\n']) { format!("\"{}\"", f.replace('"', "\"\"")) } else { f.to_string() };
        let lines: Vec<String> =
            table.iter().map(|line| line.iter().map(|(_, f)| quoted(f)).collect::<Vec<_>>().join(&delimiter.to_string())).collect();
        // The first line holds a word in every column, so the file is as wide as it looks.
        let text = format!("{}\r\n{}\r\n", vec!["Head"; COLS].join(&delimiter.to_string()), lines.join("\r\n"));
        for who in REGIONS {
            let _r = region(who);
            let mut wb = read(name, &text);
            let mut check = |what: &str, back: &str, want: &str| {
                if back != want {
                    changed
                        .extend(want.lines().zip(back.lines()).filter(|(a, b)| a != b).map(|(a, b)| format!("{round} {what} {who:?}: {a}  ->  {b}")));
                    assert!(!changed.is_empty(), "round {round}: only the line ends differ");
                }
            };
            check("saved", &write(name, &wb), &text);
            for (row, line) in table.iter().enumerate() {
                for (col, (kind, f)) in line.iter().enumerate() {
                    // Whole numbers, decimals, thousands, percentages: what people calculate with.
                    if matches!(kind, 0..=3 | 5) {
                        plain += 1;
                        numbers += usize::from(matches!(value(&wb, row as u32 + 1, col as u32), Value::Number(_)));
                        assert!(!f.is_empty());
                    }
                }
            }
            wb.sheet_mut(0).unwrap().cells.set(CellRef::new(0, 0), gridcraft_model::Cell::value(Value::text("Changed")));
            check("changed", &write(name, &wb), &text.replacen("Head", "Changed", 1));
        }
    }
    println!("RANDOM {} lines changed; {numbers} of {plain} plain fields are numbers", changed.len());
    assert!(
        changed.is_empty(),
        "{} lines changed, as:\n{}",
        changed.len(),
        changed.iter().step_by(changed.len() / 12 + 1).cloned().collect::<Vec<_>>().join("\n")
    );
    assert_eq!(numbers, plain, "plain numbers, money and percentages are still numbers");
}

/// What can still be calculated with, and what is only text now.
#[test]
fn a_field_is_a_number_when_its_text_can_be_written_back() {
    let _r = region(REGIONS[0]);
    for (field, want) in [
        ("7", 7.0),
        ("-7.25", -7.25),
        ("1.50", 1.5),
        ("0.00", 0.0),
        ("1,000", 1000.0),
        ("1,234,567.80", 1_234_567.8),
        ("$5.00", 5.0),
        ("-$1,200.50", -1200.5),
        ("(1,200.50)", -1200.5),
        ("($5)", -5.0),
        ("12%", 0.12),
        ("12.50%", 0.125),
        ("1.50E+05", 150_000.0),
        (".5", 0.5),
        ("-.25", -0.25),
        ("3 7/16", 3.4375),
        ("5 13/32", 5.40625),
        ("123456789012345", 123_456_789_012_345.0),
        ("0.30000000000000004", 0.1 + 0.2),
        ("1234.5", 1234.5),
    ] {
        let wb = read("t.csv", &format!("a\r\n\"{field}\"\r\n"));
        assert_eq!(value(&wb, 1, 0), Value::Number(want), "{field}");
        assert_eq!(value(&read("t.csv", &write("t.csv", &wb)), 1, 0), Value::Number(want), "{field} read again");
    }
    for field in [
        "007",
        "0800",
        "00.5",
        "+5",
        "+442079460000",
        "1e5",
        "1E5",
        "5.",
        "-0",
        "-0.00",
        "1234567890123456",
        "4111111111111111",
        "31 5/2026",
        "2 2/4",
        " 5",
        "5 ",
        "true",
        "'5",
        "=1+1",
        "\u{a3}5.00",
        "1.234,56",
        "0.12345678901234567890",
    ] {
        assert_eq!(value(&read("t.csv", &format!("a\r\n\"{field}\"\r\n")), 1, 0), Value::text(field), "{field}");
    }
    assert_eq!(value(&read("t.csv", "TRUE\r\n"), 0, 0), Value::Bool(true));
    assert!(matches!(value(&read("t.csv", "#N/A\r\n"), 0, 0), Value::Error(_)));
}

#[test]
fn a_changed_field_keeps_its_own_digits_and_leaves_its_neighbours() {
    let file = "a,b,c,d,e\r\n1.50,\"1,000\",12%,$5.00,007\r\n2.5,\"2,000.00\",7.5%,$6,10:30\r\n";
    for (cell, input, old, new) in [
        ("A2", "3", "1.50", "3.00"),
        ("A2", "2.555", "1.50", "2.555"),
        ("B2", "2500", "\"1,000\"", "\"2,500\""),
        ("B2", "2500.75", "\"1,000\"", "\"2,500.75\""),
        ("C2", "12.5%", "12%", "12.5%"),
        ("D2", "7.125", "$5.00", "$7.125"),
        ("A3", "1.23456e5", "2.5", "1.23456E+05"),
        ("A3", "3 7/16", "2.5", "3.4375"),
        ("E2", "word", "007", "word"),
        ("E3", "10:30:15.1234", "10:30", "10:30:15.1234"),
        ("E3", "10:31:07", "10:30", "10:31:07"),
        ("E3", "10:31", "10:30", "10:31"),
        ("A3", "10:30:15.1234", "2.5", "10:30:15.1234"),
    ] {
        assert_eq!(typed(file, &[(cell, input)]), file.replacen(old, new, 1), "{input} in {cell}");
    }
    assert_eq!(typed(file, &[("A1", "10:30:15.250")]), file.replacen('a', "10:30:15.250", 1));
}

/// What the bytes of a file that nobody changed don't keep: said in the change, not repaired here. Fields are never lost.
#[test]
fn what_an_unchanged_file_does_not_get_back_byte_for_byte() {
    let back = |bytes: &[u8]| save_bytes(&open_bytes("t.csv", bytes).unwrap().0, "t.csv").unwrap();
    for (what, bytes, want) in [
        ("needless quotes", &b"\"a\",\"1\"\r\n"[..], &b"a,1\r\n"[..]),
        ("line ends of Linux", b"a,b\n1,2\n", b"a,b\r\n1,2\r\n"),
        ("no last line end", b"a,b\r\n1,2", b"a,b\r\n1,2\r\n"),
        ("short lines", b"a,b,c\r\n1\r\n", b"a,b,c\r\n1,,\r\n"),
        ("empty columns and lines at the end", b"a,b,\r\n1,2,\r\n,,\r\n\r\n", b"a,b\r\n1,2\r\n"),
        ("the mark of UTF-8", b"\xEF\xBB\xBFa,b\r\n", b"a,b\r\n"),
        ("Windows-1252", b"caf\xE9,b\r\n", "caf\u{e9},b\r\n".as_bytes()),
        ("UTF-16", b"\xFF\xFEa\0,\0b\0", b"a,b\r\n"),
        // These come back.
        ("semicolons", b"a;b\r\n1;2\r\n", b"a;b\r\n1;2\r\n"),
        ("tabs in a .csv", b"a\tb\r\n1\t2\r\n", b"a\tb\r\n1\t2\r\n"),
        ("needed quotes", b"\"a,b\",\"say \"\"hi\"\"\"\r\n", b"\"a,b\",\"say \"\"hi\"\"\"\r\n"),
    ] {
        assert_eq!(String::from_utf8_lossy(&back(bytes)), String::from_utf8_lossy(want), "{what}");
    }
}

/// Run by hand (`--release --ignored --nocapture`): what a format per cell costs on a big file. Memory as the process
/// has it (Linux), with the workbook held.
#[test]
#[ignore = "a measurement"]
fn time_of_a_hundred_thousand_rows_of_numbers() {
    let mut text = String::from("Code,Price,Total,Money,Share,Count,Size\r\n");
    for i in 0..100_000usize {
        text.push_str(&format!(
            "{:06},{}.50,\"{},{:03}.{:02}\",${}.00,{}%,{i},{}.{}\r\n",
            i % 5000,
            i % 900,
            1 + i % 900,
            i % 1000,
            i % 100,
            i % 700,
            i % 100,
            i % 50,
            1 + i % 9
        ));
    }
    let resident = || {
        let status = std::fs::read_to_string("/proc/self/status").unwrap_or_default();
        status.lines().find_map(|l| l.strip_prefix("VmRSS:")).and_then(|l| l.trim().trim_end_matches(" kB").parse::<usize>().ok()).unwrap_or(0) / 1024
    };
    let before = resident();
    let mut held = vec![];
    for _ in 0..3 {
        let t = std::time::Instant::now();
        held.push(read("t.csv", &text));
        let opened = t.elapsed();
        let t = std::time::Instant::now();
        let bytes = write("t.csv", &held[0]).len();
        println!("TIME numbers: open {opened:?}, save {:?} ({bytes} bytes), {} MB for {} open", t.elapsed(), resident() - before, held.len());
    }
}
