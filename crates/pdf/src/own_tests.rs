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

fn picture(text: &str, _em: f32) -> Option<LetterPicture> {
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
    // The stencil is 10 by 8 points, all ink; the picture with colours has three bytes a point.
    let bytes = |what: &str| {
        let ids = all.match_indices(" 0 obj").filter_map(|(i, _)| all[..i].rsplit('\n').next()?.parse().ok());
        ids.map(|id| object(&pdf, id)).find(|(dict, _)| dict.contains(what)).unwrap().1
    };
    assert_eq!(bytes("/ImageMask true"), [0xFF, 0xC0].repeat(8));
    assert_eq!((bytes("/DeviceRGB").len(), bytes("/DeviceGray").len()), (240, 80));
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

/// The outline of a glyph, as drawing commands.
fn outline(font: &skrifa::FontRef<'_>, glyph: u16) -> String {
    use skrifa::MetadataProvider;
    use skrifa::instance::{LocationRef, Size};
    #[derive(Default)]
    struct Pen(String);
    impl skrifa::outline::OutlinePen for Pen {
        fn move_to(&mut self, x: f32, y: f32) {
            self.0 += &format!("M{x} {y} ");
        }
        fn line_to(&mut self, x: f32, y: f32) {
            self.0 += &format!("L{x} {y} ");
        }
        fn quad_to(&mut self, a: f32, b: f32, x: f32, y: f32) {
            self.0 += &format!("Q{a} {b} {x} {y} ");
        }
        fn curve_to(&mut self, a: f32, b: f32, c: f32, d: f32, x: f32, y: f32) {
            self.0 += &format!("C{a} {b} {c} {d} {x} {y} ");
        }
        fn close(&mut self) {
            self.0 += "Z ";
        }
    }
    let mut pen = Pen::default();
    font.outline_glyphs().get(glyph.into()).unwrap().draw((Size::unscaled(), LocationRef::default()), &mut pen).unwrap();
    pen.0
}

/// What a reader draws for each letter: from its code through /CIDToGIDMap to the outline in the
/// font of the file. By the letter's text in /ToUnicode.
fn shapes(pdf: &[u8]) -> BTreeMap<String, String> {
    let all = String::from_utf8_lossy(pdf).into_owned();
    let mut out = BTreeMap::new();
    for (at, _) in all.match_indices("/Subtype /Type0") {
        let id: usize = all[..at].rsplit(" 0 obj").nth(1).unwrap().rsplit('\n').next().unwrap().parse().unwrap();
        let (dict, _) = object(pdf, id);
        let (cid, _) = object(pdf, reference(&dict.replace('[', "[ "), "/DescendantFonts ["));
        let map = object(pdf, reference(&cid, "/CIDToGIDMap")).1;
        let file = object(pdf, reference(&object(pdf, reference(&cid, "/FontDescriptor")).0, "/FontFile2")).1;
        let font = skrifa::FontRef::new(&file).unwrap();
        let texts = String::from_utf8(object(pdf, reference(&dict, "/ToUnicode")).1).unwrap();
        for line in texts.lines().filter(|l| l.starts_with('<') && l.contains("> <") && !l.contains("<0000>")) {
            let mut parts = line.split(['<', '>']).filter(|p| !p.trim().is_empty());
            let code = usize::from_str_radix(parts.next().unwrap(), 16).unwrap();
            let glyph = u16::from_be_bytes([map[2 * code], map[2 * code + 1]]);
            assert!(out.insert(utf16(parts.next().unwrap()), outline(&font, glyph)).is_none(), "one shape for each letter here");
        }
    }
    out
}

/// The text of a PDF can be right and its picture wrong: a reader draws what the font in the file
/// has for the code, and copies what the file says that the code means.
#[test]
fn every_letter_is_drawn_in_its_own_shape() {
    use skrifa::MetadataProvider;
    let text = "AZaz09&@é Łódź Příbram őűğșț Ωθή ЖЩя €\u{1F600}\u{2713}";
    // Letter by letter: no ligatures, and every one has a code of its own.
    let letters_of: std::collections::BTreeSet<String> = text.chars().map(String::from).collect();
    let (pdf, _) = printed(letters(), &letters_of.iter().map(String::as_str).collect::<Vec<_>>());
    let drawn = shapes(&pdf);
    let sources = [UBUNTU_LIGHT, NOTO_EMOJI_REGULAR].map(|data| skrifa::FontRef::new(data).unwrap());
    let mut boxes = 0;
    for letter in &letters_of {
        let c = letter.chars().next().unwrap();
        let found = sources.iter().find_map(|f| Some((f, f.charmap().map(c)?)));
        // No font has it: the first one's empty box.
        let (font, glyph) = found.map_or((&sources[0], 0), |(f, glyph)| (f, u16::try_from(glyph.to_u32()).unwrap()));
        boxes += usize::from(found.is_none());
        let wanted = outline(font, glyph);
        assert_eq!(drawn.get(letter), Some(&wanted), "the shape of {letter}");
        assert!(wanted.len() > 20 || c == ' ', "{letter} has a shape");
    }
    assert_eq!(drawn.len(), letters_of.len());
    assert!(letters_of.len() > 30 && boxes < 4, "{boxes} boxes of {}", letters_of.len());
}

/// About as many points of ink, in about as many strokes, as a Chinese letter at this size.
fn strokes(_: &str, em: f32) -> Option<LetterPicture> {
    let side = em as u32;
    let ink = |i: u32| (i % side / (side / 9)).is_multiple_of(2) || (i / side / (side / 7)).is_multiple_of(3);
    let rgba = (0..side * side).flat_map(|i| [0, 0, 0, if ink(i) { 255 } else { 0 }]).collect();
    Some(LetterPicture { width: side, height: side, rgba, colour: false, em, left: 0.0, top: 0.8 * em, advance: em })
}

/// A Chinese or Japanese list: thousands of different letters that only the browser can draw, in
/// regular, bold and italic. As pictures of four bytes a pixel they took up 2 GB of the page's memory.
#[test]
fn a_long_chinese_list_takes_little_memory() {
    let draw: DrawLetter = Arc::new(strokes);
    let styles = ["regular", "bold", "italic"].map(|n| own_font(n, &[face(UBUNTU_LIGHT)], Some(draw.clone())).unwrap());
    for c in ('\u{4E00}'..).take(100) {
        for font in styles {
            assert!(text_width(font, 11.0, &c.to_string()) > 10.9);
        }
    }
    let each = crate::own::pictures_held() / 100;
    assert!(each < 5_000, "{each} bytes for each letter: 5,000 letters are {} MB", each * 5_000 / 1_000_000);
}

/// Bold and italic have the same picture, as on the screen, and it is once in the file; a larger
/// text has one with more points.
#[test]
fn styles_share_a_picture_and_large_text_gets_a_finer_one() {
    let draw: DrawLetter = Arc::new(strokes);
    let styles = ["share", "share bold"].map(|n| own_font(n, &[face(UBUNTU_LIGHT)], Some(draw.clone())).unwrap());
    let mut doc = PdfDoc::new();
    let page = doc.add_page(600.0, 800.0);
    for font in styles {
        for size in [8.0, 11.0, 24.0, 96.0] {
            page.text(50.0, 50.0, size, font, [0, 0, 0], "中");
        }
    }
    assert_eq!(doc.letters_left_out(), 0);
    let pdf = doc.finish();
    let all = String::from_utf8_lossy(&pdf);
    let mut widths: Vec<&str> =
        all.match_indices("/Subtype /Image /Width ").map(|(i, m)| all[i + m.len()..].split_whitespace().next().unwrap()).collect();
    widths.sort_unstable();
    assert_eq!(widths, ["128", "256", "512"]);
}

/// One limit for a document: past it a letter is an empty box with its text, and it is counted.
#[test]
fn letters_without_room_are_counted_and_the_file_is_still_made() {
    // Points that can't be packed: 260 KB of colours each.
    let noise: DrawLetter = Arc::new(|letter, _| {
        let mut n = letter.chars().next()? as u32;
        let rgba = std::iter::repeat_with(|| {
            n ^= n << 13;
            n ^= n >> 17;
            n ^= n << 5;
            n as u8
        });
        Some(LetterPicture {
            width: 256,
            height: 256,
            rgba: rgba.take(4 * 256 * 256).collect(),
            colour: true,
            em: 256.0,
            left: 0.0,
            top: 256.0,
            advance: 256.0,
        })
    });
    let font = own_font("noise", &[face(UBUNTU_LIGHT)], Some(noise)).unwrap();
    let letters: Vec<String> = ('\u{4E00}'..).take(150).map(String::from).collect();
    let mut doc = PdfDoc::new();
    for _ in 0..2 {
        let page = doc.add_page(600.0, 800.0);
        for (i, letter) in letters.iter().enumerate() {
            page.text(50.0, 5.0 * i as f32, 10.0, font, [0, 0, 0], letter);
        }
    }
    assert!(crate::own::pictures_held() <= crate::drawn::MOST);
    let left_out = doc.letters_left_out();
    assert!((20..30).contains(&left_out), "{left_out} of 150, each once");
    doc.compress = true;
    let pdf = doc.finish();
    assert!(pdf.len() < crate::drawn::MOST + 1_000_000, "{} bytes", pdf.len());
    let boxes: String = letters[150 - left_out..].concat();
    let all = String::from_utf8_lossy(&pdf);
    let ids = all.match_indices(" 0 obj").filter_map(|(i, _)| all[..i].rsplit('\n').next()?.parse().ok());
    let texts = ids.map(|id| object(&pdf, id)).find(|(d, t)| !d.contains("Subtype") && t.windows(14).any(|w| w == b"<0000> <FFFF>\n")).unwrap().1;
    let texts = String::from_utf8(texts).unwrap();
    for c in boxes.chars() {
        assert!(texts.contains(&format!("<{:04X}>\n", c as u32)), "{c} can still be found");
    }
}

/// A face has 65,535 codes in one document. Letters past those are counted too.
#[test]
fn letters_without_a_code_are_counted() {
    let font = own_font("no pictures", &[face(UBUNTU_LIGHT)], None).unwrap();
    let mut doc = PdfDoc::new();
    let page = doc.add_page(600.0, 800.0);
    let letters: Vec<char> = ('\u{20000}'..).take(65_540).collect();
    for line in letters.chunks(1_000) {
        page.text(50.0, 50.0, 10.0, font, [0, 0, 0], &line.iter().collect::<String>());
    }
    assert_eq!(doc.letters_left_out(), 5);
}
