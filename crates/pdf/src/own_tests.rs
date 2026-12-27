//! The host's own fonts in a PDF: right letters, right places, and the text comes out again.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic, clippy::indexing_slicing, reason = "tests")]
use std::collections::BTreeMap;
use std::sync::Arc;

use epaint_default_fonts::{NOTO_EMOJI_REGULAR, UBUNTU_LIGHT};

use super::*;

fn face(data: &'static [u8]) -> FaceSource {
    FaceSource { data: Arc::new(data), index: 0, scale: 1.0, down: 0.0 }
}

fn letters() -> Font {
    own_font("letters", &[face(UBUNTU_LIGHT), FaceSource { scale: 0.8, down: 0.1, ..face(NOTO_EMOJI_REGULAR) }], None).unwrap()
}

/// A PDF of these lines, and the texts and font of each line read back from the file alone.
fn printed(font: Font, lines: &[&str]) -> (Vec<u8>, Vec<Read>) {
    let mut doc = PdfDoc::new();
    let page = doc.add_page(600.0, 800.0);
    for (i, line) in lines.iter().enumerate() {
        page.text(50.0, 50.0 + 20.0 * i as f32, 10.0, font, [0, 0, 0], line);
    }
    doc.compress = true;
    let pdf = doc.finish();
    let read = read(&pdf);
    (pdf, read)
}

#[derive(Debug, Default, PartialEq)]
struct Read {
    text: String,
    /// How far the letters reach, in points, by the widths in the file.
    width: f32,
}

fn object(pdf: &[u8], id: usize) -> (String, Vec<u8>) {
    let find = |from: usize, what: &str| pdf[from..].windows(what.len()).position(|w| w == what.as_bytes()).map(|p| p + from);
    let start = find(0, &format!("\n{id} 0 obj")).unwrap();
    let end = find(start, "endobj").unwrap();
    match find(start, "stream\n").filter(|s| *s < end) {
        None => (String::from_utf8_lossy(&pdf[start..end]).into_owned(), vec![]),
        Some(s) => {
            let dict = String::from_utf8_lossy(&pdf[start..s]).into_owned();
            let length: usize = after(&dict, "/Length ").split_whitespace().next().unwrap().parse().unwrap();
            let data = &pdf[s + 7..s + 7 + length];
            (dict.clone(), if dict.contains("/FlateDecode") { miniz_oxide::inflate::decompress_to_vec_zlib(data).unwrap() } else { data.to_vec() })
        }
    }
}

fn after<'a>(s: &'a str, what: &str) -> &'a str {
    &s[s.find(what).unwrap_or_else(|| panic!("no {what} in {s}")) + what.len()..]
}

fn reference(s: &str, key: &str) -> usize {
    after(s, &format!("{key} ")).split_whitespace().next().unwrap().parse().unwrap()
}

fn utf16(hex: &str) -> String {
    let units: Vec<u16> = (0..hex.len() / 4).map(|i| u16::from_str_radix(&hex[4 * i..4 * i + 4], 16).unwrap()).collect();
    String::from_utf16(&units).unwrap()
}

/// Reads the lines of the only page as a PDF reader does: codes, their texts and widths.
fn read(pdf: &[u8]) -> Vec<Read> {
    let all = String::from_utf8_lossy(pdf).into_owned();
    // Fonts by name: text and width by code.
    let mut fonts: BTreeMap<String, (BTreeMap<usize, String>, Vec<f32>)> = BTreeMap::new();
    let list = after(&all, "/Font << ");
    let list: Vec<&str> = list[..list.find(">>").unwrap()].split_whitespace().collect();
    for entry in list.chunks(4) {
        let (dict, _) = object(pdf, entry[1].parse().unwrap());
        if !dict.contains("/ToUnicode") {
            continue;
        }
        let map = String::from_utf8(object(pdf, reference(&dict, "/ToUnicode")).1).unwrap();
        let texts =
            map.lines().filter(|l| l.starts_with('<') && l.matches('<').count() == 2 && !l.contains("<0000> <FFFF>") && !l.contains("<00> <FF>"));
        let texts = texts.map(|l| {
            let mut parts = l.split(['<', '>']).filter(|p| !p.trim().is_empty());
            (usize::from_str_radix(parts.next().unwrap(), 16).unwrap(), utf16(parts.next().unwrap()))
        });
        let widths = if dict.contains("/Type3") {
            after(&dict, "/Widths [").split(']').next().unwrap().to_string()
        } else {
            let (cid, _) = object(pdf, reference(&dict.replace('[', "[ "), "/DescendantFonts ["));
            after(&cid, "/W [1 [").split(']').next().unwrap().to_string()
        };
        fonts.insert(entry[0].to_string(), (texts.collect(), widths.split_whitespace().map(|w| w.parse().unwrap()).collect()));
    }
    let content = all.match_indices(" 0 obj").filter_map(|(i, _)| all[..i].rsplit('\n').next()?.parse().ok()).map(|id| object(pdf, id).1);
    let content = content.filter_map(|c| String::from_utf8(c).ok()).find(|c| c.contains("BT")).unwrap();
    let mut out = Vec::new();
    let (mut font, mut size) = (String::new(), 0.0);
    for line in content.lines() {
        if line.starts_with("BT") {
            out.push(Read::default());
        }
        if line.ends_with(" Tf") {
            let mut p = line.rsplit(' ').skip(1);
            size = p.next().unwrap().parse().unwrap();
            font = p.next().unwrap().to_string();
        }
        if line.ends_with("] TJ") {
            let (texts, widths) = &fonts[&font];
            let digits = if font.starts_with("/P") { 2 } else { 4 };
            let now = out.last_mut().unwrap();
            let inner = &line[line.find('[').unwrap() + 1..line.len() - 4];
            for (i, part) in inner.split(['<', '>']).enumerate() {
                if i % 2 == 0 {
                    now.width -= part.trim().parse::<f32>().unwrap_or(0.0) * size / 1000.0;
                    continue;
                }
                for at in (0..part.len()).step_by(digits) {
                    let code = usize::from_str_radix(&part[at..at + digits], 16).unwrap();
                    now.text.push_str(texts.get(&code).map_or("\u{FFFD}", |t| t));
                    now.width += widths[code - 1] * size / 1000.0;
                }
            }
        }
    }
    out
}

const EUROPE: &str = "Dvořák, Łódź, București, ő ğ ș";
const EAST: &str = "Ελλάδα Привет";

#[test]
fn letters_of_all_europe_are_read_back_and_as_wide_as_set() {
    let font = letters();
    let lines = [EUROPE, EAST, "AVATAR To fi", "a\u{1F600}b"];
    let (pdf, read) = printed(font, &lines);
    assert_eq!(read.iter().map(|r| r.text.as_str()).collect::<Vec<_>>(), lines);
    for (r, line) in read.iter().zip(lines) {
        let set = text_width(font, 10.0, line);
        assert!((r.width - set).abs() < 0.05, "{line}: {} in the file, {set} set", r.width);
    }
    assert!(!pdf.windows(7).any(|w| w == b"STSong-"), "no reader's own font is asked for");
}

/// Kerned as on screen: a pair is narrower than its letters.
#[test]
fn pairs_of_letters_stand_as_on_screen() {
    let font = letters();
    let sum: u16 = "AV".chars().map(|c| font.char_width(c)).sum();
    assert!(text_width(font, 1000.0, "AV") < f32::from(sum) - 10.0);
}

/// The file has the letters used, not the fonts (350 and 420 KB).
#[test]
fn only_the_letters_used_are_in_the_file() {
    let (pdf, _) = printed(letters(), &[EUROPE, EAST, "\u{1F600}"]);
    assert!(pdf.len() < 40_000, "{} bytes", pdf.len());
    let (again, _) = printed(letters(), &[EUROPE, EAST, "\u{1F600}"]);
    assert!(pdf == again, "the same print is the same file");
}

fn picture(text: &str) -> Option<LetterPicture> {
    let colour = text.starts_with('\u{1F1E6}');
    (text != "\u{E123}").then(|| LetterPicture { width: 10, height: 8, rgba: vec![255; 320], colour, em: 10.0, left: 0.0, top: 8.0, advance: 10.0 })
}

#[test]
fn a_letter_no_font_has_is_the_hosts_picture_or_an_empty_box_and_still_text() {
    let font = own_font("pictures", &[face(UBUNTU_LIGHT)], Some(Arc::new(picture))).unwrap();
    let lines = ["x 中文 y", "\u{1F1E6}\u{1F1F9}", "box \u{E123}"];
    let (pdf, read) = printed(font, &lines);
    assert_eq!(read.iter().map(|r| r.text.as_str()).collect::<Vec<_>>(), lines);
    let all = String::from_utf8_lossy(&pdf);
    assert!(all.contains("/ImageMask true") && all.contains("/SMask"), "a stencil and a picture with colours");
    assert!((text_width(font, 10.0, "中") - 10.0).abs() < 0.01);
    assert!(text_width(font, 10.0, "\u{E123}") > 1.0, "the box takes room");
}

/// Hebrew runs right to left, the digits in it left to right: the letters stand in the file as on
/// the line.
#[test]
fn right_to_left_text_stands_from_the_right() {
    let font = own_font("hebrew", &[face(UBUNTU_LIGHT)], Some(Arc::new(picture))).unwrap();
    let (_, read) = printed(font, &["אבג 12"]);
    assert_eq!(read[0].text, "12 גבא");
}

#[test]
fn a_font_that_cant_be_put_in_a_file_is_not_taken() {
    assert_eq!(own_font("none", &[face(b"not a font")], None), None);
    assert_eq!(own_font("empty", &[], None), None);
    let some = own_font("some", &[face(b"not a font"), face(UBUNTU_LIGHT)], None).unwrap();
    assert!(text_width(some, 10.0, "a") > 1.0);
    assert_eq!(letters(), letters(), "the same font again is the same one");
}

/// Spaces and characters without a shape, as the screen has them.
#[test]
fn tabs_and_invisible_characters() {
    let font = letters();
    let space = text_width(font, 1000.0, " ");
    assert!((text_width(font, 1000.0, "\t") - 4.0 * space).abs() < 0.1);
    assert!((text_width(font, 1000.0, "\u{202F}") - 0.5 * space).abs() < 0.1);
    assert_eq!(text_width(font, 1000.0, "\u{200B}\u{FEFF}\r"), 0.0);
    assert_eq!(text_width(font, 1000.0, ""), 0.0);
}

/// A Chinese or Japanese list: thousands of different letters that only the browser can draw, in
/// regular, bold and italic. As pictures of four bytes a pixel they took up 2 GB of the page's memory.
#[test]
fn a_long_chinese_list_takes_little_memory() {
    let draw: DrawLetter = Arc::new(|_| {
        let rgba = (0..245 * 247).flat_map(|i| [0, 0, 0, if (i / 9) % 5 == 0 { 255 } else { 0 }]).collect();
        Some(LetterPicture { width: 245, height: 247, rgba, colour: false, em: 256.0, left: 0.0, top: 200.0, advance: 256.0 })
    });
    let styles = ["regular", "bold", "italic"].map(|n| own_font(n, &[face(UBUNTU_LIGHT)], Some(draw.clone())).unwrap());
    for c in ('\u{4E00}'..).take(100) {
        for font in styles {
            assert!(text_width(font, 11.0, &c.to_string()) > 10.9);
        }
    }
    let each = crate::own::pictures_held() / 100;
    assert!(each < 5_000, "{each} bytes for each letter: 5,000 letters are {} MB", each * 5_000 / 1_000_000);
}
