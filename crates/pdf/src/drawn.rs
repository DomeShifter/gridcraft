//! Letters the host drew because no face has them, as a font of pictures (Type 3). A picture is
//! packed the moment it is drawn, one bit a point when it has one colour: a Chinese list has thousands
//! of different letters, and four bytes a point were 240 KB for each.
use std::collections::HashSet;
use std::fmt::Write as _;
use std::sync::Arc;

use super::own::{ByLetter, LetterPicture, OwnFont, picture, picture_key};
use super::{n, packed, packed_stream, stream};

/// Most bytes of pictures one document holds.
pub(crate) const MOST: usize = 32 << 20;
/// What a picture takes besides its points: its entries here and in the file.
const EACH: usize = 600;

/// How many pixels high an em is drawn, for text of this size in points: 600 to the inch and more, up
/// to 61 points.
pub(crate) fn pixels_per_em(size: f32) -> u16 {
    if size <= 15.36 {
        128
    } else if size <= 30.72 {
        256
    } else {
        512
    }
}

/// A picture as it goes into the file.
pub(crate) struct Drawn {
    width: u32,
    height: u32,
    /// Packed: a stencil of one bit a point, or RGB.
    points: Vec<u8>,
    /// Packed: how opaque each point of an RGB picture is.
    alpha: Option<Vec<u8>>,
    /// In 1/1000 em: the left edge, the bottom edge, the width and height, and how far the pen moves.
    at: [f32; 4],
    advance: f32,
}

impl Drawn {
    /// `None` when the picture isn't one.
    pub(crate) fn new(p: &LetterPicture) -> Option<Drawn> {
        let count = u64::from(p.width) * u64::from(p.height);
        let good = count > 0 && count <= 4_000_000 && p.rgba.len() as u64 == count * 4 && p.em >= 1.0;
        if !good || !super::finite(&[p.em, p.left, p.top, p.advance]) {
            return None;
        }
        let points = p.rgba.as_chunks::<4>().0;
        let (points, alpha) = if p.colour {
            let rgb: Vec<u8> = points.iter().flat_map(|c| [c[0], c[1], c[2]]).collect();
            (packed(&rgb), Some(packed(&points.iter().map(|c| c[3]).collect::<Vec<u8>>())))
        } else {
            let mut bits = Vec::with_capacity((p.width as usize).div_ceil(8) * p.height as usize);
            for row in points.chunks(p.width as usize) {
                bits.extend(row.chunks(8).map(|eight| eight.iter().enumerate().fold(0u8, |b, (i, c)| if c[3] >= 128 { b | 0x80 >> i } else { b })));
            }
            (packed(&bits), None)
        };
        let k = 1000.0 / p.em;
        let (w, h) = (p.width as f32 * k, p.height as f32 * k);
        Some(Drawn { width: p.width, height: p.height, points, alpha, at: [p.left * k, p.top * k - h, w, h], advance: p.advance * k })
    }

    pub(crate) fn advance(&self) -> f32 {
        self.advance
    }

    /// What one takes up, drawn or not.
    pub(crate) fn bytes(drawn: Option<&Drawn>) -> usize {
        EACH + drawn.map_or(0, |d| d.points.len() + d.alpha.as_ref().map_or(0, Vec::len))
    }
}

/// Letters of one font of pictures: its codes are one byte.
const PER_FONT: usize = 255;

/// The pictures a document uses.
#[derive(Default)]
pub(crate) struct Pictures {
    all: Vec<(Arc<Drawn>, String)>,
    /// Where a letter is in `all`; `None`: an empty box stands for it.
    of: ByLetter<Option<usize>>,
    held: usize,
    /// One had no room: no more are drawn, for that takes time too.
    full: bool,
    /// The letters the host has a picture of that the document has no room for.
    left_out: HashSet<String>,
}

/// A picture's font, its code there, and how far the pen moves.
pub(crate) struct Picture {
    pub(crate) font: usize,
    pub(crate) code: usize,
    pub(crate) width: f32,
}

impl Pictures {
    pub(crate) fn left_out(&self) -> usize {
        self.left_out.len()
    }

    /// The picture of a letter; `None` when the document has no room for it.
    pub(crate) fn get(&mut self, font: OwnFont, letter: &str, size: f32) -> Option<Picture> {
        let key = picture_key(font, size)?;
        let at = match self.of.get(&key).and_then(|of| of.get(letter)) {
            Some(at) => *at,
            None => {
                let at = self.add(font, letter, size);
                self.of.entry(key).or_default().insert(letter.to_string(), at);
                at
            }
        };
        let at = at?;
        Some(Picture { font: at / PER_FONT, code: at % PER_FONT + 1, width: self.all.get(at)?.0.advance })
    }

    fn add(&mut self, font: OwnFont, letter: &str, size: f32) -> Option<usize> {
        let drawn = if self.full { None } else { picture(font, letter, size) };
        let bytes = Drawn::bytes(drawn.as_deref());
        if let Some(drawn) = drawn {
            if self.held + bytes <= MOST {
                self.held += bytes;
                self.all.push((drawn, letter.to_string()));
                return Some(self.all.len() - 1);
            }
            self.full = true;
        }
        self.leave_out(letter);
        None
    }

    /// The document shows an empty box for this letter.
    pub(crate) fn leave_out(&mut self, letter: &str) {
        if !self.left_out.contains(letter) {
            self.left_out.insert(letter.to_string());
        }
    }

    /// Writes the fonts of pictures as objects, numbered from `next`, and returns their entries in a
    /// page's list of fonts.
    pub(crate) fn objects(&self, next: &mut u32, objects: &mut Vec<(u32, Vec<u8>)>) -> String {
        let mut dict = String::new();
        for (i, pictures) in self.all.chunks(PER_FONT).enumerate() {
            let _ = write!(dict, "/P{} {} 0 R ", i + 1, *next);
            font_objects(pictures, next, objects);
        }
        dict
    }
}

/// One font: a picture in one colour is a stencil the text's colour goes through.
fn font_objects(pictures: &[(Arc<Drawn>, String)], next: &mut u32, objects: &mut Vec<(u32, Vec<u8>)>) {
    use super::embed::{take, to_unicode};
    let [font_id, text_id] = [(); 2].map(|()| take(next));
    let (mut procs, mut names, mut images, mut widths) = (String::new(), String::new(), String::new(), String::new());
    let mut bbox = [0.0_f32; 4];
    for (i, (p, _)) in pictures.iter().enumerate() {
        let code = i + 1;
        let [proc_id, image_id] = [(); 2].map(|()| take(next));
        let [x, y, w, h] = p.at;
        bbox = [bbox[0].min(x), bbox[1].min(y), bbox[2].max(x + w), bbox[3].max(y + h)];
        let advance = n(p.advance);
        let size = format!("/Type /XObject /Subtype /Image /Width {} /Height {}", p.width, p.height);
        let start = if let Some(alpha) = &p.alpha {
            let mask_id = take(next);
            objects.push((mask_id, packed_stream(&format!("{size} /ColorSpace /DeviceGray /BitsPerComponent 8"), alpha)));
            objects.push((image_id, packed_stream(&format!("{size} /ColorSpace /DeviceRGB /BitsPerComponent 8 /SMask {mask_id} 0 R"), &p.points)));
            format!("{advance} 0 d0")
        } else {
            objects.push((image_id, packed_stream(&format!("{size} /ImageMask true /BitsPerComponent 1 /Decode [1 0]"), &p.points)));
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
