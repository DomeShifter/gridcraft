//! Puts the letters of the host's own fonts ([`crate::own`]) into the file: each face cut down to
//! the glyphs used, letters the host drew ([`crate::drawn`]), and for all of them what they stand
//! for, so that the text can be searched and copied.
use std::collections::HashMap;
use std::fmt::Write as _;

use super::drawn::Pictures;
use super::own::{Face, Ink, OwnFont, empty_box, set_line};
use super::{n, pdf_text_string_whole, stream};

/// What one code of an embedded font shows: a glyph, and the text it stands for there.
struct Code {
    glyph: u16,
    text: String,
    /// In 1/1000 em, as the file says it.
    width: f32,
}

struct UsedFace {
    face: &'static Face,
    /// By code, from 1 (0 is the empty box without text).
    codes: Vec<Code>,
    /// The codes of a glyph, by their text: nearly always one, but the empty box of a font stands
    /// for every letter it doesn't have.
    of: HashMap<u16, HashMap<String, u16>>,
}

/// The letters a document uses.
#[derive(Default)]
pub(crate) struct Embedded {
    faces: Vec<UsedFace>,
    pictures: Pictures,
}

impl UsedFace {
    /// The code for a glyph that stands for `text`, and its width.
    fn code(&mut self, glyph: u16, text: &str) -> (u16, f32) {
        let of = self.of.entry(glyph).or_default();
        let width = self.face.advance(glyph) * 1000.0 / self.face.upem;
        if let Some(code) = of.get(text) {
            return (*code, width);
        }
        // 65,535 letters in one face of one document: the rest are empty boxes.
        let Ok(code) = u16::try_from(self.codes.len() + 1) else { return (0, width) };
        of.insert(text.to_string(), code);
        self.codes.push(Code { glyph, text: text.to_string(), width });
        (code, width)
    }
}

/// `code` in hex digits.
fn push_hex(out: &mut String, code: usize, digits: u32) {
    out.extend((0..digits).rev().filter_map(|d| char::from_digit((code >> (4 * d) & 15) as u32, 16)).map(|c| c.to_ascii_uppercase()));
}

impl Embedded {
    fn face(&mut self, face: &'static Face) -> usize {
        if let Some(i) = self.faces.iter().position(|f| std::ptr::eq(f.face, face)) {
            return i;
        }
        self.faces.push(UsedFace { face, codes: Vec::new(), of: HashMap::new() });
        self.faces.len() - 1
    }

    /// How many different letters there was no room for.
    pub(crate) fn left_out(&self) -> usize {
        self.pictures.left_out()
    }

    /// Writes one line of text, between `BT … Tm` and `ET`.
    pub(crate) fn write(&mut self, out: &mut String, font: OwnFont, size: f32, text: &str) {
        let line = set_line(font, text);
        // Letters that say nothing of themselves: the text is given for the whole line instead.
        let whole = line.letters.iter().any(|l| l.text.is_empty());
        if whole {
            let _ = writeln!(out, "/Span << /ActualText {} >> BDC", pdf_text_string_whole(text));
        }
        // The font set now (a face or a font of pictures, with its size), the pen, the height.
        let mut set: Option<(bool, usize)> = None;
        let (mut pen, mut rise, mut open) = (0.0_f32, 0.0_f32, false);
        let close = |out: &mut String, open: &mut bool| {
            if std::mem::take(open) {
                out.push_str(">] TJ\n");
            }
        };
        for letter in &line.letters {
            let picture = if let Ink::Picture = letter.ink { self.pictures.get(font, &letter.text, size) } else { None };
            let (now, scale, code, digits, width) = if let Some(p) = picture {
                ((true, p.font), 1.0, p.code, 2, p.width)
            } else {
                let (face, glyph) = match letter.ink {
                    Ink::Glyph { face, glyph } => (face, glyph),
                    Ink::Picture => match empty_box(font) {
                        Some(face) => (face, 0),
                        None => continue,
                    },
                };
                let i = self.face(face);
                let Some(used) = self.faces.get_mut(i) else { continue };
                let (code, width) = used.code(glyph, &letter.text);
                if code == 0 {
                    self.pictures.leave_out(&letter.text);
                }
                ((false, i), face.scale(), usize::from(code), 4, width * face.scale())
            };
            if set != Some(now) {
                close(out, &mut open);
                let _ = writeln!(out, "/{}{} {} Tf", if now.0 { "P" } else { "E" }, now.1 + 1, n(size * scale));
                set = Some(now);
            }
            if (letter.y - rise).abs() > 0.05 {
                close(out, &mut open);
                rise = letter.y;
                let _ = writeln!(out, "{} Ts", n(rise * size / 1000.0));
            }
            // How far the pen stands off, in 1/1000 of the size set; the file counts backwards.
            let off = (pen - letter.x) / scale;
            if !open {
                out.push('[');
                if off.abs() > 0.5 {
                    out.push_str(&n(off));
                }
                out.push('<');
                open = true;
            } else if off.abs() > 0.5 {
                let _ = write!(out, ">{}<", n(off));
            }
            // What the pen really does: small differences are not lost but add up to the next step.
            pen = if off.abs() > 0.5 { letter.x } else { pen } + width;
            push_hex(out, code, digits);
        }
        close(out, &mut open);
        if rise != 0.0 {
            out.push_str("0 Ts\n");
        }
        if whole {
            out.push_str("EMC\n");
        }
    }

    /// Writes the fonts as objects, numbered from `next`, and returns their entries in a page's
    /// list of fonts.
    pub(crate) fn objects(self, next: &mut u32, objects: &mut Vec<(u32, Vec<u8>)>) -> String {
        let mut dict = String::new();
        for (i, used) in self.faces.iter().enumerate() {
            let _ = write!(dict, "/E{} {} 0 R ", i + 1, *next);
            face_objects(used, next, objects);
        }
        dict.push_str(&self.pictures.objects(next, objects));
        dict
    }
}

pub(crate) fn take(next: &mut u32) -> u32 {
    let id = *next;
    *next += 1;
    id
}

/// The table from codes to text (`digits`: hex digits of a code).
pub(crate) fn to_unicode<'a>(texts: impl Iterator<Item = (usize, &'a str)>, digits: usize) -> Vec<u8> {
    let last = "F".repeat(digits);
    let first = "0".repeat(digits);
    let mut s = format!(
        "/CIDInit /ProcSet findresource begin\n12 dict begin\nbegincmap\n/CIDSystemInfo << /Registry (Adobe) /Ordering (UCS) /Supplement 0 >> def\n/CMapName /Adobe-Identity-UCS def\n/CMapType 2 def\n1 begincodespacerange\n<{first}> <{last}>\nendcodespacerange\n"
    );
    let lines: Vec<String> = texts
        .filter(|(_, t)| !t.is_empty())
        .map(|(code, t)| {
            let hex: String = t.encode_utf16().map(|u| format!("{u:04X}")).collect();
            format!("<{code:0digits$X}> <{hex}>\n")
        })
        .collect();
    // At most 100 in a block.
    for block in lines.chunks(100) {
        let _ = write!(s, "{} beginbfchar\n{}endbfchar\n", block.len(), block.concat());
    }
    s.push_str("endcmap\nCMapName currentdict /CMap defineresource pop\nend\nend\n");
    s.into_bytes()
}

/// Six letters that tell this cut of the font from another one.
fn tag(used: &UsedFace) -> String {
    use std::hash::{DefaultHasher, Hash, Hasher};
    let mut h = DefaultHasher::new();
    for code in &used.codes {
        (code.glyph, &code.text).hash(&mut h);
    }
    let mut v = h.finish();
    (0..6)
        .map(|_| {
            let c = char::from(b'A' + (v % 26) as u8);
            v /= 26;
            c
        })
        .collect()
}

fn face_objects(used: &UsedFace, next: &mut u32, objects: &mut Vec<(u32, Vec<u8>)>) {
    let [font_id, cid_id, desc_id, file_id, map_id, text_id] = [(); 6].map(|()| take(next));
    let (data, index) = used.face.file();
    let mut glyphs = subsetter::GlyphRemapper::new();
    for code in &used.codes {
        glyphs.remap(code.glyph);
    }
    let cut = subsetter::subset(data, index, &glyphs);
    let whole = cut.is_err();
    // The whole file is a font too, if this one can't be cut.
    let file = cut.unwrap_or_else(|_| data.to_vec());
    let mut map = vec![0u8, 0];
    let mut widths = String::new();
    for code in &used.codes {
        let to = if whole { code.glyph } else { glyphs.get(code.glyph).unwrap_or(0) };
        map.extend_from_slice(&to.to_be_bytes());
        let _ = write!(widths, "{} ", n(code.width));
    }
    let name = format!("{}+{}", tag(used), used.face.name());
    let empty = n(used.face.advance(0) * 1000.0 / used.face.upem);
    let m = used.face.metrics();
    let k = |v: f32| n(v * 1000.0 / used.face.upem);
    let bounds = m.bounds.unwrap_or_default();
    let mut dict = |id: u32, text: String| objects.push((id, text.into_bytes()));
    dict(
        font_id,
        format!("<< /Type /Font /Subtype /Type0 /BaseFont /{name} /Encoding /Identity-H /DescendantFonts [{cid_id} 0 R] /ToUnicode {text_id} 0 R >>"),
    );
    dict(
        cid_id,
        format!(
            "<< /Type /Font /Subtype /CIDFontType2 /BaseFont /{name} /CIDSystemInfo << /Registry (Adobe) /Ordering (Identity) /Supplement 0 >> /FontDescriptor {desc_id} 0 R /DW {empty} /W [1 [{widths}]] /CIDToGIDMap {map_id} 0 R >>"
        ),
    );
    dict(
        desc_id,
        format!(
            "<< /Type /FontDescriptor /FontName /{name} /Flags 4 /FontBBox [{} {} {} {}] /ItalicAngle {} /Ascent {} /Descent {} /CapHeight {} /StemV 80 /FontFile2 {file_id} 0 R >>",
            k(bounds.x_min),
            k(bounds.y_min),
            k(bounds.x_max),
            k(bounds.y_max),
            n(m.italic_angle),
            k(m.ascent),
            k(m.descent),
            k(m.cap_height.unwrap_or(m.ascent)),
        ),
    );
    objects.push((file_id, stream(&format!("/Length1 {}", file.len()), &file, true)));
    objects.push((map_id, stream("", &map, true)));
    objects.push((text_id, stream("", &to_unicode(used.codes.iter().enumerate().map(|(i, c)| (i + 1, c.text.as_str())), 4), true)));
}
