//! Fonts the host hands over, for text that looks the same on every computer: a chain of faces in
//! the order the screen tries them. Text set in one ([`Font::Own`]) is shaped as the screen shapes
//! it (kerning, ligatures, joined letters, right-to-left runs), and [`crate::embed`] puts the
//! letters it uses into the file.
use std::cell::RefCell;
use std::collections::HashMap;
use std::ops::Range;
use std::sync::{Arc, Mutex, PoisonError, RwLock};

use harfrust::{BufferFlags, Direction, Script, ShapeOptions, ShapePlan, ShaperData, UnicodeBuffer};
use skrifa::instance::{LocationRef, Size};
use skrifa::metrics::Metrics;
use skrifa::raw::TableProvider;
use skrifa::string::StringId;
use skrifa::{FontRef, MetadataProvider};
use unicode_segmentation::UnicodeSegmentation;

use super::Font;

/// The bytes of a font file.
pub type FontBytes = Arc<dyn AsRef<[u8]> + Send + Sync>;

/// One face of a chain, as the host has it.
#[derive(Clone)]
pub struct FaceSource {
    pub data: FontBytes,
    /// The face in a collection; 0 for a file of one font.
    pub index: u32,
    /// Drawn this much larger than the text size (1.0 = as it is).
    pub scale: f32,
    /// Moved down by this part of its size.
    pub down: f32,
}

/// A letter no face has, as the host drew it. The pen starts at the left end of the baseline.
#[derive(Clone, Debug, PartialEq)]
pub struct LetterPicture {
    pub width: u32,
    pub height: u32,
    /// Four bytes a pixel, straight alpha. One colour ([`Self::colour`] false): only alpha counts.
    pub rgba: Vec<u8>,
    /// The picture has its own colours (an emoji); otherwise it takes the text's.
    pub colour: bool,
    /// Pixels an em is high.
    pub em: f32,
    /// From the pen to the picture's left edge and, upwards, to its top edge, in pixels.
    pub left: f32,
    pub top: f32,
    /// How far the pen moves, in pixels.
    pub advance: f32,
}

/// Draws a letter (a whole cluster, e.g. a flag) that no face has; `None` when the host can't.
pub type DrawLetter = Arc<dyn Fn(&str) -> Option<LetterPicture> + Send + Sync>;

/// A font made with [`own_font`].
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct OwnFont(u16);

impl OwnFont {
    /// The host's own name for it.
    pub fn name(self) -> String {
        chain(self).map(|c| c.name.clone()).unwrap_or_default()
    }
}

/// A usable face and what setting text in it needs.
pub(crate) struct Face {
    source: FaceSource,
    shaper: ShaperData,
    /// The work of preparing to shape, by direction and script: most of the time a short text takes.
    plans: Mutex<Vec<(Direction, Script, Arc<ShapePlan>)>>,
    pub(crate) upem: f32,
}

struct Chain {
    name: String,
    faces: Vec<Arc<Face>>,
    draw: Option<DrawLetter>,
    /// The face that has a letter, for the letters looked up so far.
    who: Mutex<HashMap<char, Option<usize>>>,
}

/// Every face and chain handed over so far. They stay: a [`Font`] is a number, and a page keeps it.
/// The same font again gets the same number, so this grows only with new fonts.
#[derive(Default)]
struct Known {
    faces: Vec<Arc<Face>>,
    chains: Vec<Arc<Chain>>,
}

static KNOWN: RwLock<Known> = RwLock::new(Known { faces: Vec::new(), chains: Vec::new() });

fn chain(font: OwnFont) -> Option<Arc<Chain>> {
    KNOWN.read().unwrap_or_else(PoisonError::into_inner).chains.get(usize::from(font.0)).cloned()
}

impl FaceSource {
    fn bytes(&self) -> &[u8] {
        (*self.data).as_ref()
    }

    fn same(&self, other: &FaceSource) -> bool {
        let (a, b) = (self.bytes(), other.bytes());
        self.index == other.index
            && self.scale == other.scale
            && self.down == other.down
            && a.len() == b.len()
            && (a.as_ptr() == b.as_ptr() || a == b)
    }
}

impl Face {
    /// `None` for a face that can't be put in a PDF as it is: not TrueType outlines, or one whose
    /// weight is set by a number (a variable font).
    fn new(source: FaceSource) -> Option<Face> {
        let font = FontRef::from_index(source.bytes(), source.index).ok()?;
        let upem = f32::from(font.head().ok()?.units_per_em());
        let usable =
            font.glyf().is_ok() && font.loca(None).is_ok() && font.fvar().is_err() && upem >= 16.0 && source.scale > 0.0 && source.scale.is_finite();
        if !usable || !font.charmap().has_map() {
            return None;
        }
        let shaper = ShaperData::new(&font);
        Some(Face { shaper, plans: Mutex::default(), upem, source })
    }

    pub(crate) fn font(&self) -> Option<FontRef<'_>> {
        FontRef::from_index(self.source.bytes(), self.source.index).ok()
    }

    pub(crate) fn file(&self) -> (&[u8], u32) {
        (self.source.bytes(), self.source.index)
    }

    pub(crate) fn scale(&self) -> f32 {
        self.source.scale
    }

    pub(crate) fn metrics(&self) -> Option<Metrics> {
        Some(self.font()?.metrics(Size::unscaled(), LocationRef::default()))
    }

    /// The font's name for programs, letters and digits only.
    pub(crate) fn name(&self) -> String {
        let name = self.font().and_then(|f| Some(f.localized_strings(StringId::POSTSCRIPT_NAME).english_or_first()?.chars().collect::<String>()));
        let name: String = name.unwrap_or_default().chars().filter(|c| c.is_ascii_alphanumeric() || *c == '-').take(60).collect();
        if name.is_empty() { "Font".into() } else { name }
    }

    /// Advance of a glyph in font units.
    pub(crate) fn advance(&self, glyph: u16) -> f32 {
        let Some(font) = self.font() else { return 0.0 };
        font.glyph_metrics(Size::unscaled(), LocationRef::default()).advance_width(glyph.into()).unwrap_or(0.0)
    }

    fn glyph(&self, c: char) -> Option<u16> {
        let id = self.font()?.charmap().map(c)?;
        u16::try_from(id.to_u32()).ok().filter(|g| *g != 0)
    }
}

/// Makes a font of `faces`, tried in this order for each letter; `draw` helps with the letters none
/// of them has. Faces that can't be embedded are left out; `None` when no face is left.
pub fn own_font(name: &str, faces: &[FaceSource], draw: Option<DrawLetter>) -> Option<Font> {
    let mut known = KNOWN.write().unwrap_or_else(PoisonError::into_inner);
    let mut found: Vec<Arc<Face>> = Vec::new();
    for source in faces {
        let old = known.faces.iter().find(|f| f.source.same(source)).cloned();
        let face = match old {
            Some(face) => face,
            None => {
                let Some(face) = Face::new(source.clone()).map(Arc::new) else { continue };
                known.faces.push(face.clone());
                face
            }
        };
        found.push(face);
    }
    if found.is_empty() {
        return None;
    }
    let same = |c: &Arc<Chain>| {
        let draws = match (&c.draw, &draw) {
            (Some(a), Some(b)) => Arc::ptr_eq(a, b),
            (None, None) => true,
            _ => false,
        };
        draws && c.name == name && c.faces.len() == found.len() && c.faces.iter().zip(&found).all(|(a, b)| Arc::ptr_eq(a, b))
    };
    let at = match known.chains.iter().position(same) {
        Some(at) => at,
        None => {
            known.chains.push(Arc::new(Chain { name: name.to_string(), faces: found, draw, who: Mutex::default() }));
            known.chains.len() - 1
        }
    };
    u16::try_from(at).ok().map(|at| Font::Own(OwnFont(at)))
}

/// What is drawn for a letter.
#[derive(Clone)]
pub(crate) enum Ink {
    Glyph { face: Arc<Face>, glyph: u16 },
    Picture(Arc<LetterPicture>),
}

/// A letter in its place, in 1/1000 of the text size from the start of the baseline.
#[derive(Clone)]
pub(crate) struct Placed {
    pub(crate) ink: Ink,
    pub(crate) x: f32,
    /// Upwards.
    pub(crate) y: f32,
    /// What it stands for in the text. Empty when the letter before says it (a mark of its own).
    pub(crate) text: String,
}

/// A line of text, set. Its letters are in the order they stand, left to right.
#[derive(Default)]
pub(crate) struct Line {
    pub(crate) letters: Vec<Placed>,
    pub(crate) width: f32,
}

/// Most letters of text kept set: a text is measured, then written.
const MAX_KEPT: usize = 200_000;

#[derive(Default)]
struct Kept {
    lines: HashMap<OwnFont, HashMap<String, Arc<Line>>>,
    letters: usize,
    pictures: HashMap<(OwnFont, String), Option<Arc<LetterPicture>>>,
}

thread_local! {
    static KEPT: RefCell<Kept> = RefCell::default();
}

/// Lets go of the texts kept.
pub(crate) fn forget_lines() {
    KEPT.with_borrow_mut(|k| *k = Kept::default());
}

/// Bytes that the pictures of letters take up now.
#[cfg(test)]
pub(crate) fn pictures_held() -> usize {
    KEPT.with_borrow(|k| k.pictures.values().flatten().map(|p| p.rgba.len()).sum())
}

/// Sets one line of text.
pub(crate) fn set_line(font: OwnFont, text: &str) -> Arc<Line> {
    if let Some(line) = KEPT.with_borrow(|k| k.lines.get(&font)?.get(text).cloned()) {
        return line;
    }
    let line = Arc::new(chain(font).map(|c| lay(font, &c, text)).unwrap_or_default());
    KEPT.with_borrow_mut(|k| {
        k.letters += text.len() + 16;
        if k.letters > MAX_KEPT {
            k.lines.clear();
            k.letters = text.len() + 16;
        }
        k.lines.entry(font).or_default().insert(text.to_string(), line.clone());
    });
    line
}

/// Characters that take no place and show nothing, as on screen.
fn invisible(c: char) -> bool {
    c.is_control() && c != '\t'
        || matches!(c, '\u{200B}'..='\u{200F}' | '\u{202A}'..='\u{202E}' | '\u{2060}'..='\u{206F}' | '\u{FE00}'..='\u{FE0F}' | '\u{FEFF}')
}

/// A tab or a thin space is a part of a space, as on screen.
fn as_spaces(c: char) -> Option<f32> {
    match c {
        '\t' => Some(4.0),
        '\u{2009}' | '\u{202F}' => Some(0.5),
        _ => None,
    }
}

/// How a piece of text is drawn.
#[derive(Clone, Copy, PartialEq)]
enum By {
    /// The face with this place in the chain.
    Face(usize),
    /// Spaces of this many times the first face's.
    Spaces(f32),
    Nothing,
    /// No face has it.
    Missing,
}

fn lay(font: OwnFont, chain: &Chain, text: &str) -> Line {
    let mut out = Line::default();
    let mut who = chain.who.lock().unwrap_or_else(PoisonError::into_inner);
    let mut by = |cluster: &str| {
        let Some(c) = cluster.chars().next() else { return By::Nothing };
        match as_spaces(c) {
            Some(n) => By::Spaces(n),
            None if invisible(c) => By::Nothing,
            None => who.entry(c).or_insert_with(|| chain.faces.iter().position(|f| f.glyph(c).is_some())).map_or(By::Missing, By::Face),
        }
    };
    for (run, rtl) in visual_runs(text) {
        // Pieces drawn the same way, in reading order.
        let mut pieces: Vec<(Range<usize>, By)> = Vec::new();
        for (at, cluster) in text.get(run.clone()).unwrap_or_default().grapheme_indices(true) {
            let range = run.start + at..run.start + at + cluster.len();
            let by = by(cluster);
            match pieces.last_mut() {
                Some((last, b)) if *b == by && matches!(by, By::Face(_)) => last.end = range.end,
                _ => pieces.push((range, by)),
            }
        }
        if rtl {
            pieces.reverse();
        }
        for (range, by) in pieces {
            let ends = (range.start == 0, range.end == text.len());
            let Some(piece) = text.get(range) else { continue };
            match by {
                By::Face(i) => {
                    if let Some(face) = chain.faces.get(i) {
                        shape(&mut out, face, piece, rtl, ends);
                    }
                }
                By::Spaces(n) => {
                    if let Some((face, glyph)) = chain.faces.iter().find_map(|f| Some((f, f.glyph(' ')?))) {
                        let width = face.advance(glyph) * 1000.0 * face.scale() / face.upem;
                        out.letters.push(Placed { ink: Ink::Glyph { face: face.clone(), glyph }, x: out.width, y: 0.0, text: " ".into() });
                        out.width += n * width;
                    }
                }
                By::Nothing => {}
                By::Missing => missing(&mut out, font, chain, piece),
            }
        }
    }
    out
}

/// A letter none of the faces has: the host's drawing of it, or the first face's empty box.
fn missing(out: &mut Line, font: OwnFont, chain: &Chain, piece: &str) {
    let key = (font, piece.to_string());
    let kept = KEPT.with_borrow(|k| k.pictures.get(&key).cloned());
    let picture = kept.unwrap_or_else(|| {
        let good = |p: &LetterPicture| {
            let pixels = u64::from(p.width) * u64::from(p.height);
            pixels > 0 && pixels <= 4_000_000 && p.rgba.len() as u64 == pixels * 4 && p.em >= 1.0 && super::finite(&[p.em, p.left, p.top, p.advance])
        };
        let picture = chain.draw.as_ref().and_then(|draw| draw(piece)).filter(good).map(Arc::new);
        KEPT.with_borrow_mut(|k| k.pictures.insert(key, picture.clone()));
        picture
    });
    let (ink, advance) = match (picture, chain.faces.first()) {
        (Some(p), _) => {
            let advance = p.advance * 1000.0 / p.em;
            (Ink::Picture(p), advance)
        }
        (None, Some(face)) => (Ink::Glyph { face: face.clone(), glyph: 0 }, face.advance(0) * 1000.0 * face.scale() / face.upem),
        (None, None) => return,
    };
    out.letters.push(Placed { ink, x: out.width, y: 0.0, text: piece.to_string() });
    out.width += advance;
}

/// The stretches of one direction (true: right to left), in the order they stand on the line.
fn visual_runs(text: &str) -> Vec<(Range<usize>, bool)> {
    // Nothing before Hebrew runs right to left.
    if text.chars().all(|c| c < '\u{590}') {
        return vec![(0..text.len(), false)];
    }
    let bidi = unicode_bidi::BidiInfo::new(text, None);
    let mut out = Vec::new();
    for paragraph in &bidi.paragraphs {
        let (levels, runs) = bidi.visual_runs(paragraph, paragraph.range.clone());
        out.extend(runs.into_iter().map(|r| {
            let rtl = levels.get(r.start).is_some_and(|l| l.is_rtl());
            (r, rtl)
        }));
    }
    out
}

/// Sets `piece` in `face`; `ends`: it starts and it ends the text.
fn shape(out: &mut Line, face: &Arc<Face>, piece: &str, rtl: bool, ends: (bool, bool)) {
    let Some(font) = face.font() else { return };
    let shaper = face.shaper.shaper(&font).build();
    let mut buffer = UnicodeBuffer::new();
    let mut flags = BufferFlags::empty();
    flags.set(BufferFlags::BEGINNING_OF_TEXT, ends.0);
    flags.set(BufferFlags::END_OF_TEXT, ends.1);
    buffer.set_flags(flags);
    buffer.push_str(piece);
    let direction = if rtl { Direction::RightToLeft } else { Direction::LeftToRight };
    buffer.set_direction(direction);
    buffer.guess_segment_properties();
    let script = buffer.script();
    let plan = {
        let mut plans = face.plans.lock().unwrap_or_else(PoisonError::into_inner);
        match plans.iter().find(|(d, s, _)| *d == direction && *s == script) {
            Some((_, _, plan)) => plan.clone(),
            None => {
                let plan = Arc::new(ShapePlan::new(&shaper, direction, Some(script), None, &[]));
                plans.push((direction, script, plan.clone()));
                plan
            }
        }
    };
    let set = shaper.shape(buffer, ShapeOptions::new().plan(Some(&plan)));
    let k = 1000.0 * face.scale() / face.upem;
    let infos = set.glyph_infos();
    // Where each cluster of the text ends: at the next one's start.
    let mut starts: Vec<usize> = infos.iter().map(|i| i.cluster as usize).collect();
    starts.push(piece.len());
    starts.sort_unstable();
    starts.dedup();
    let mut i = 0;
    while let Some(first) = infos.get(i) {
        let start = first.cluster as usize;
        let n = infos.iter().skip(i).take_while(|g| g.cluster == first.cluster).count().max(1);
        let end = starts.get(starts.partition_point(|s| *s <= start)).copied().unwrap_or(piece.len());
        let text = piece.get(start..end).unwrap_or_default();
        // As many glyphs as characters: one each. Otherwise the first one says it all.
        let mut each: Vec<String> = text.chars().map(String::from).collect();
        if each.len() == n {
            if rtl {
                each.reverse();
            }
        } else {
            each = vec![text.to_string()];
        }
        let mut each = each.into_iter();
        for (info, pos) in infos.iter().zip(set.glyph_positions()).skip(i).take(n) {
            // Subsetting takes 16-bit numbers; a larger one can't be in a TrueType font.
            let glyph = u16::try_from(info.glyph_id).unwrap_or(0);
            out.letters.push(Placed {
                ink: Ink::Glyph { face: face.clone(), glyph },
                x: out.width + pos.x_offset as f32 * k,
                y: pos.y_offset as f32 * k - face.source.down * 1000.0 * face.scale(),
                text: each.next().unwrap_or_default(),
            });
            out.width += pos.x_advance as f32 * k;
        }
        i += n;
    }
}
