//! Puts the letters of the host's own fonts ([`crate::own`]) into the file: each face cut down to
//! the glyphs used, letters the host drew as a font of pictures, and for all of them what they
//! stand for, so that the text can be searched and copied.
use std::collections::HashMap;
use std::fmt::Write as _;
use std::sync::Arc;

use super::own::{Face, Ink, LetterPicture, OwnFont, set_line};
use super::{n, pdf_text_string_whole, stream};

/// What one code of an embedded font shows: a glyph, and the text it stands for there.
type Code = (u16, String);

struct UsedFace {
    face: Arc<Face>,
    /// By code, from 1 (0 is the empty box without text).
    codes: Vec<Code>,
    of: HashMap<Code, u16>,
}

/// Letters of one font of pictures: its codes are one byte.
const PICTURES_PER_FONT: usize = 255;

/// The letters a document uses.
#[derive(Default)]
pub(crate) struct Embedded {
    faces: Vec<UsedFace>,
    pictures: Vec<(Arc<LetterPicture>, String)>,
}

impl UsedFace {
    fn code(&mut self, glyph: u16, text: &str) -> u16 {
        let key = (glyph, text.to_string());
        if let Some(code) = self.of.get(&key) {
            return *code;
        }
        // 65,535 letters in one face of one document: the rest are empty boxes.
        let Ok(code) = u16::try_from(self.codes.len() + 1) else { return 0 };
        self.codes.push(key.clone());
        self.of.insert(key, code);
        code
    }

    /// Width of a glyph in 1/1000 em, as the file says it.
    fn width(&self, glyph: u16) -> f32 {
        self.face.advance(glyph) * 1000.0 / self.face.upem
    }
}

impl Embedded {
    fn face(&mut self, face: &Arc<Face>) -> usize {
        if let Some(i) = self.faces.iter().position(|f| Arc::ptr_eq(&f.face, face)) {
            return i;
        }
        self.faces.push(UsedFace { face: face.clone(), codes: Vec::new(), of: HashMap::new() });
        self.faces.len() - 1
    }

    fn picture(&mut self, picture: &Arc<LetterPicture>, text: &str) -> usize {
        if let Some(i) = self.pictures.iter().position(|(p, t)| Arc::ptr_eq(p, picture) && t == text) {
            return i;
        }
        self.pictures.push((picture.clone(), text.to_string()));
        self.pictures.len() - 1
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
            let (now, scale, code, width) = match &letter.ink {
                Ink::Glyph { face, glyph } => {
                    let i = self.face(face);
                    let Some(used) = self.faces.get_mut(i) else { continue };
                    let scale = face.scale();
                    ((false, i), scale, format!("{:04X}", used.code(*glyph, &letter.text)), used.width(*glyph) * scale)
                }
                Ink::Picture(p) => {
                    let i = self.picture(p, &letter.text);
                    ((true, i / PICTURES_PER_FONT), 1.0, format!("{:02X}", i % PICTURES_PER_FONT + 1), p.advance * 1000.0 / p.em)
                }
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
            out.push_str(&code);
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
        for (i, pictures) in self.pictures.chunks(PICTURES_PER_FONT).enumerate() {
            let _ = write!(dict, "/P{} {} 0 R ", i + 1, *next);
            picture_objects(pictures, next, objects);
        }
        dict
    }
}

fn take(next: &mut u32) -> u32 {
    let id = *next;
    *next += 1;
    id
}

/// The table from codes to text (`digits`: hex digits of a code).
fn to_unicode<'a>(texts: impl Iterator<Item = (usize, &'a str)>, digits: usize) -> Vec<u8> {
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
    used.codes.hash(&mut h);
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
    for (glyph, _) in &used.codes {
        glyphs.remap(*glyph);
    }
    let cut = subsetter::subset(data, index, &glyphs);
    let whole = cut.is_err();
    // The whole file is a font too, if this one can't be cut.
    let file = cut.unwrap_or_else(|_| data.to_vec());
    let mut map = vec![0u8, 0];
    let mut widths = String::new();
    for (glyph, _) in &used.codes {
        let to = if whole { *glyph } else { glyphs.get(*glyph).unwrap_or(0) };
        map.extend_from_slice(&to.to_be_bytes());
        let _ = write!(widths, "{} ", n(used.width(*glyph)));
    }
    let name = format!("{}+{}", tag(used), used.face.name());
    let empty = n(used.width(0));
    let m = used.face.metrics().unwrap_or_default();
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
    objects.push((text_id, stream("", &to_unicode(used.codes.iter().enumerate().map(|(i, (_, t))| (i + 1, t.as_str())), 4), true)));
}

/// A font of pictures (Type 3): a picture in one colour is a stencil the text's colour goes through.
fn picture_objects(pictures: &[(Arc<LetterPicture>, String)], next: &mut u32, objects: &mut Vec<(u32, Vec<u8>)>) {
    let [font_id, text_id] = [(); 2].map(|()| take(next));
    let (mut procs, mut names, mut images, mut widths) = (String::new(), String::new(), String::new(), String::new());
    let mut bbox = [0.0_f32; 4];
    for (i, (p, _)) in pictures.iter().enumerate() {
        let code = i + 1;
        let [proc_id, image_id] = [(); 2].map(|()| take(next));
        let k = 1000.0 / p.em;
        let (w, h) = (p.width as f32 * k, p.height as f32 * k);
        let (x, y) = (p.left * k, p.top * k - h);
        bbox = [bbox[0].min(x), bbox[1].min(y), bbox[2].max(x + w), bbox[3].max(y + h)];
        let advance = n(p.advance * k);
        let size = format!("/Type /XObject /Subtype /Image /Width {} /Height {}", p.width, p.height);
        let pixels = p.rgba.as_chunks::<4>().0;
        let start = if p.colour {
            let mask_id = take(next);
            let alpha: Vec<u8> = pixels.iter().map(|c| c[3]).collect();
            let rgb: Vec<u8> = pixels.iter().flat_map(|c| [c[0], c[1], c[2]]).collect();
            objects.push((mask_id, stream(&format!("{size} /ColorSpace /DeviceGray /BitsPerComponent 8"), &alpha, true)));
            objects.push((image_id, stream(&format!("{size} /ColorSpace /DeviceRGB /BitsPerComponent 8 /SMask {mask_id} 0 R"), &rgb, true)));
            format!("{advance} 0 d0")
        } else {
            let row = (p.width as usize).div_ceil(8);
            let mut bits = vec![0u8; row * p.height as usize];
            for (at, c) in pixels.iter().enumerate() {
                let (px, py) = (at % p.width as usize, at / p.width as usize);
                if c[3] >= 128
                    && let Some(b) = bits.get_mut(py * row + px / 8)
                {
                    *b |= 0x80 >> (px % 8);
                }
            }
            objects.push((image_id, stream(&format!("{size} /ImageMask true /BitsPerComponent 1 /Decode [1 0]"), &bits, true)));
            format!("{advance} 0 {} {} {} {} d1", n(x), n(y), n(x + w), n(y + h))
        };
        let draw = format!("{start}\nq {} 0 0 {} {} {} cm /I{code} Do Q", n(w), n(h), n(x), n(y));
        objects.push((proc_id, stream("", draw.as_bytes(), true)));
        let _ = write!(procs, "/c{code} {proc_id} 0 R ");
        let _ = write!(names, "/c{code} ");
        let _ = write!(images, "/I{code} {image_id} 0 R ");
        let _ = write!(widths, "{advance} ");
    }
    let [x0, y0, x1, y1] = bbox.map(n);
    objects.push((
        font_id,
        format!(
            "<< /Type /Font /Subtype /Type3 /FontBBox [{x0} {y0} {x1} {y1}] /FontMatrix [0.001 0 0 0.001 0 0] /CharProcs << {procs}>> /Encoding << /Type /Encoding /Differences [1 {names}] >> /FirstChar 1 /LastChar {} /Widths [{widths}] /Resources << /XObject << {images}>> >> /ToUnicode {text_id} 0 R >>",
            pictures.len()
        )
        .into_bytes(),
    ));
    objects.push((text_id, stream("", &to_unicode(pictures.iter().enumerate().map(|(i, (_, t))| (i + 1, t.as_str())), 2), true)));
}
