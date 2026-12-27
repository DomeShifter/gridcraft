//! A tiny, self-contained PDF 1.7 writer for GridCraft's print and PDF export.
//!
//! - The 14 standard fonts (no embedding) with WinAnsiEncoding, plus approximate width tables
//!   ([`text_width`]) so callers can measure, align and wrap text. Characters outside
//!   WinAnsiEncoding (CJK and other scripts) are set in a predefined, non-embedded Adobe-GB1 CID
//!   font with the `UniGB-UTF16-H` CMap instead of being replaced by `?`. Symbol uses its own
//!   built-in encoding ([`symbol_code`]), for Greek letters and mathematical operators.
//! - Or the host's own fonts ([`own_font`], [`Font::Own`]): the letters used are put into the file,
//!   so it looks the same on every computer.
//! - Vector drawing: rectangles, lines (solid or dashed), polygons, circles (Bézier), clipping.
//! - RGBA images as RGB image XObjects with a soft mask for alpha (run-length encoded).
//! - A [`Page`] keeps what is drawn as a list of [`Step`]s. The file is written from that list, and
//!   a preview replays the same list, so the two can't differ.
//! - Coordinates are points with a **top-left origin** (y grows down); text `y` is the baseline.
//!
//! Streams are written as they are (images use the trivial RunLengthDecode filter), or compressed
//! with [`PdfDoc::compress`].
#![deny(clippy::unwrap_used, clippy::expect_used, clippy::panic, clippy::unimplemented, clippy::todo, clippy::unreachable)]
#![forbid(unsafe_code)]

mod drawn;
mod embed;
mod metrics;
mod own;
mod symbol;

pub use own::{DrawLetter, FaceSource, FontBytes, LetterPicture, OwnFont, own_font};
pub use symbol::{symbol_code, symbol_width};

use std::fmt::Write as _;

/// RGB colour, 0–255 per channel.
pub type Rgb = [u8; 3];

/// A point in page coordinates, measured from the top-left corner.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Point {
    pub x: f32,
    pub y: f32,
}

impl Point {
    pub const fn new(x: f32, y: f32) -> Self {
        Self { x, y }
    }
}

/// A page-space rectangle described by its top-left corner and extent.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Rect {
    pub x: f32,
    pub y: f32,
    pub width: f32,
    pub height: f32,
}

impl Rect {
    pub const fn new(x: f32, y: f32, width: f32, height: f32) -> Self {
        Self { x, y, width, height }
    }
}

/// The standard 14 fonts minus ZapfDingbats.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Font {
    #[default]
    Helvetica,
    HelveticaBold,
    HelveticaOblique,
    HelveticaBoldOblique,
    TimesRoman,
    TimesBold,
    TimesItalic,
    TimesBoldItalic,
    Courier,
    CourierBold,
    CourierOblique,
    CourierBoldOblique,
    /// Greek letters and mathematical symbols, in the font's own encoding.
    Symbol,
    /// A font of the host's, put into the file ([`own_font`]).
    Own(OwnFont),
}

/// How many fonts a document can use.
const FONT_COUNT: usize = 13;

/// A font family for [`Font::styled`].
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum Family {
    #[default]
    Sans,
    Serif,
    Mono,
}

impl Font {
    pub const ALL: [Font; FONT_COUNT] = [
        Font::Helvetica,
        Font::HelveticaBold,
        Font::HelveticaOblique,
        Font::HelveticaBoldOblique,
        Font::TimesRoman,
        Font::TimesBold,
        Font::TimesItalic,
        Font::TimesBoldItalic,
        Font::Courier,
        Font::CourierBold,
        Font::CourierOblique,
        Font::CourierBoldOblique,
        Font::Symbol,
    ];

    /// PostScript base font name.
    pub fn base_name(self) -> &'static str {
        match self {
            Font::Helvetica => "Helvetica",
            Font::HelveticaBold => "Helvetica-Bold",
            Font::HelveticaOblique => "Helvetica-Oblique",
            Font::HelveticaBoldOblique => "Helvetica-BoldOblique",
            Font::TimesRoman => "Times-Roman",
            Font::TimesBold => "Times-Bold",
            Font::TimesItalic => "Times-Italic",
            Font::TimesBoldItalic => "Times-BoldItalic",
            Font::Courier => "Courier",
            Font::CourierBold => "Courier-Bold",
            Font::CourierOblique => "Courier-Oblique",
            Font::CourierBoldOblique => "Courier-BoldOblique",
            Font::Symbol => "Symbol",
            Font::Own(_) => "",
        }
    }

    fn index(self) -> usize {
        Font::ALL.iter().position(|f| *f == self).unwrap_or(0)
    }

    /// The face of `family` with the given weight and slant.
    pub fn styled(family: Family, bold: bool, italic: bool) -> Font {
        match (family, bold, italic) {
            (Family::Sans, false, false) => Font::Helvetica,
            (Family::Sans, true, false) => Font::HelveticaBold,
            (Family::Sans, false, true) => Font::HelveticaOblique,
            (Family::Sans, true, true) => Font::HelveticaBoldOblique,
            (Family::Serif, false, false) => Font::TimesRoman,
            (Family::Serif, true, false) => Font::TimesBold,
            (Family::Serif, false, true) => Font::TimesItalic,
            (Family::Serif, true, true) => Font::TimesBoldItalic,
            (Family::Mono, false, false) => Font::Courier,
            (Family::Mono, true, false) => Font::CourierBold,
            (Family::Mono, false, true) => Font::CourierOblique,
            (Family::Mono, true, true) => Font::CourierBoldOblique,
        }
    }

    /// Picks a standard family for a font name: serif faces map to Times, monospaced ones to
    /// Courier, everything else to Helvetica.
    pub fn family_for(name: &str) -> Family {
        let n = name.to_ascii_lowercase();
        const SERIF: [&str; 10] = ["times", "cambria", "georgia", "garamond", "serif", "book", "palatino", "baskerville", "tinos", "caladea"];
        const MONO: [&str; 8] = ["courier", "consolas", "mono", "menlo", "lucida console", "cousine", "code", "typewriter"];
        if MONO.iter().any(|m| n.contains(m)) {
            Family::Mono
        } else if SERIF.iter().any(|s| n.contains(s)) && !n.contains("sans") {
            Family::Serif
        } else {
            Family::Sans
        }
    }

    /// Whether this font can show `c` by itself (in its own encoding; for the text faces,
    /// without the CID fallback).
    pub fn can_encode(self, c: char) -> bool {
        match self {
            Font::Symbol => symbol_code(c).is_some(),
            Font::Own(_) => true,
            _ => c == '?' || win_ansi(c) != b'?',
        }
    }

    /// Advance width of a character in 1/1000 em.
    pub fn char_width(self, c: char) -> u16 {
        if let Font::Own(own) = self {
            return own::set_line(own, c.encode_utf8(&mut [0; 4])).width.round() as u16;
        }
        if self == Font::Symbol {
            return symbol_code(c).and_then(symbol_width).unwrap_or(500);
        }
        let table: Option<&[u16; 95]> = match self {
            Font::Helvetica | Font::HelveticaOblique => Some(&metrics::HELVETICA),
            Font::HelveticaBold | Font::HelveticaBoldOblique => Some(&metrics::HELVETICA_BOLD),
            Font::TimesRoman | Font::TimesItalic => Some(&metrics::TIMES),
            Font::TimesBold | Font::TimesBoldItalic => Some(&metrics::TIMES_BOLD),
            _ => None,
        };
        if needs_cid(c) {
            return FALLBACK_WIDTH;
        }
        let Some(table) = table else { return 600 };
        let ascii = |c: char| -> Option<u16> {
            let i = (c as u32).checked_sub(32)? as usize;
            table.get(i).copied()
        };
        if let Some(w) = ascii(c) {
            return w;
        }
        match c {
            '—' | '…' | '‰' | '™' => 1000,
            _ => metrics::fold(c).and_then(ascii).unwrap_or(match self {
                Font::TimesRoman | Font::TimesItalic | Font::TimesBold | Font::TimesBoldItalic => 500,
                _ => 556,
            }),
        }
    }
}

/// Width of `text` in points when set in `font` at `size` points.
pub fn text_width(font: Font, size: f32, text: &str) -> f32 {
    if let Font::Own(own) = font {
        return own::set_line(own, text).width * size / 1000.0;
    }
    // u64: a u32 sum overflows for ~8 million characters.
    let units: u64 = text.chars().map(|c| u64::from(font.char_width(c))).sum();
    units as f32 * size / 1000.0
}

/// Unicode → WinAnsiEncoding (CP1252) byte; unmappable characters become `?`.
pub fn win_ansi(c: char) -> u8 {
    let u = c as u32;
    if (0x20..0x7F).contains(&u) || (0xA0..=0xFF).contains(&u) {
        return u as u8;
    }
    match c {
        '€' => 0x80,
        '‚' => 0x82,
        'ƒ' => 0x83,
        '„' => 0x84,
        '…' => 0x85,
        '†' => 0x86,
        '‡' => 0x87,
        'ˆ' => 0x88,
        '‰' => 0x89,
        'Š' => 0x8A,
        '‹' => 0x8B,
        'Œ' => 0x8C,
        'Ž' => 0x8E,
        '‘' => 0x91,
        '’' => 0x92,
        '“' => 0x93,
        '”' => 0x94,
        '•' => 0x95,
        '–' => 0x96,
        '—' => 0x97,
        '˜' => 0x98,
        '™' => 0x99,
        'š' => 0x9A,
        '›' => 0x9B,
        'œ' => 0x9C,
        'ž' => 0x9E,
        'Ÿ' => 0x9F,
        '\t' => b' ',
        _ => b'?',
    }
}

/// Index of the CID font in a page's font flags (after the [`Font::ALL`] faces).
const CID_FONT: usize = Font::ALL.len();
/// Number of font resources a page can use.
const FONT_SLOTS: usize = CID_FONT + 1;
/// Base font of the CID font used for characters WinAnsiEncoding lacks.
const CID_BASE_FONT: &str = "STSong-Light";
/// Glyph width of the CID font (full-width), in 1/1000 em.
pub const FALLBACK_WIDTH: u16 = 1000;

/// True when `c` has no WinAnsiEncoding byte and is drawn with the CID font.
fn needs_cid(c: char) -> bool {
    !c.is_control() && c != '?' && win_ansi(c) == b'?'
}

/// A PDF hex string `< … >` of `text` in UTF-16BE (the `UniGB-UTF16-H` encoding).
fn pdf_utf16_string(text: &str) -> String {
    let mut s = String::with_capacity(text.len() * 4 + 2);
    s.push('<');
    for unit in text.encode_utf16() {
        let _ = write!(s, "{unit:04X}");
    }
    s.push('>');
    s
}

/// A PDF literal string `( … )` for `text` in WinAnsiEncoding.
fn pdf_string(text: &str) -> String {
    pdf_string_in(text, false)
}

/// A PDF literal string for `text` in WinAnsiEncoding, or in Symbol's encoding (where a
/// character Symbol lacks becomes `?`).
fn pdf_string_in(text: &str, symbol: bool) -> String {
    let mut s = String::with_capacity(text.len() + 2);
    s.push('(');
    for c in text.chars() {
        let b = if symbol { symbol_code(c).unwrap_or(b'?') } else { win_ansi(c) };
        match b {
            b'(' | b')' | b'\\' => {
                s.push('\\');
                s.push(b as char);
            }
            0x20..=0x7E => s.push(b as char),
            _ => {
                let _ = write!(s, "\\{b:03o}");
            }
        }
    }
    s.push(')');
    s
}

/// URI actions use byte strings. Percent-encode non-ASCII UTF-8 before PDF string escaping.
fn pdf_uri_string(uri: &str) -> String {
    let mut ascii = String::with_capacity(uri.len());
    for byte in uri.bytes() {
        if byte.is_ascii() {
            ascii.push(byte as char);
        } else {
            let _ = write!(ascii, "%{byte:02X}");
        }
    }
    pdf_string(&ascii)
}

/// A number for a content stream: finite, short.
fn n(v: f32) -> String {
    let v = if v.is_finite() { v.clamp(-1.0e7, 1.0e7) } else { 0.0 };
    let r = (v * 1000.0).round() / 1000.0;
    if r == r.trunc() {
        format!("{}", r as i64)
    } else {
        let s = format!("{r:.3}");
        s.trim_end_matches('0').trim_end_matches('.').to_string()
    }
}

/// True when every value is finite (NaN and infinities are rejected).
fn finite(v: &[f32]) -> bool {
    v.iter().all(|x| x.is_finite())
}

/// A positive, finite extent (a width, height or radius).
fn extent(v: f32) -> bool {
    v > 0.0 && v.is_finite()
}

/// A stroke width: negative, NaN and infinite become 0 (the thinnest line).
fn stroke_width(w: f32) -> f32 {
    if w.is_finite() { w.max(0.0) } else { 0.0 }
}

/// The entries of a dash array (`[on, off, …]`, at most 8). A pattern the PDF specification
/// forbids (any non-finite entry, or no entry that survives rounding to a positive number) is
/// replaced by an empty array, i.e. a solid line.
fn dash_values(dash: &[f32]) -> Vec<f32> {
    let d: Vec<f32> = dash.iter().take(8).map(|v| if v.is_finite() { v.max(0.0) } else { f32::NAN }).collect();
    if !finite(&d) || !d.iter().any(|v| (v.min(1.0e7) * 1000.0).round() > 0.0) {
        return Vec::new();
    }
    d
}

fn rgb_op(c: Rgb, stroke: bool) -> String {
    let f = |v: u8| n(v as f32 / 255.0);
    format!("{} {} {} {}", f(c[0]), f(c[1]), f(c[2]), if stroke { "RG" } else { "rg" })
}

/// A picture placed on a page ([`Step::Image`]).
#[derive(Clone, Debug, PartialEq)]
pub struct ImageData {
    pub width: u32,
    pub height: u32,
    /// Three bytes a pixel, row by row.
    pub rgb: Vec<u8>,
    /// One byte a pixel; `None` when the picture is opaque.
    pub alpha: Option<Vec<u8>>,
}

/// One thing drawn on a page, in page coordinates (points from the top-left corner). A page is its
/// steps in order: the PDF is written from them and a preview replays them.
#[derive(Clone, Debug, PartialEq)]
pub enum Step {
    /// Keeps the clip, until the matching [`Step::Restore`].
    Save,
    Restore,
    /// Narrows the clip to its overlap with a rectangle.
    Clip(Rect),
    FillRect {
        rect: Rect,
        color: Rgb,
    },
    StrokeRect {
        rect: Rect,
        width: f32,
        color: Rgb,
    },
    /// An open line through `points`; `dash` is `[on, off, …]` in points, empty = solid.
    Line {
        points: Vec<[f32; 2]>,
        width: f32,
        color: Rgb,
        dash: Vec<f32>,
        /// Corners are rounded instead of pointed.
        round: bool,
    },
    /// A closed shape, which may be concave.
    Polygon {
        points: Vec<[f32; 2]>,
        fill: Option<Rgb>,
        stroke: Option<(Rgb, f32)>,
    },
    Circle {
        center: Point,
        radius: f32,
        fill: Option<Rgb>,
        stroke: Option<(Rgb, f32)>,
    },
    /// Text from the baseline point `origin`, turned clockwise by `angle` radians about it.
    /// [`text_runs`] gives the pieces it is set in.
    Text {
        origin: Point,
        size: f32,
        font: Font,
        color: Rgb,
        text: String,
        angle: f32,
    },
    /// The page's picture number `index` ([`Page::image`]), stretched to `rect`.
    Image {
        rect: Rect,
        index: usize,
    },
}

/// Splits text into the runs it is printed in: `(run, true)` is set in the fallback font for
/// characters `font` can't show, where every character is [`FALLBACK_WIDTH`] wide.
pub fn text_runs(font: Font, text: &str) -> Vec<(&str, bool)> {
    // Symbol text is one run in Symbol's own encoding (the CID font has no maths symbols), and the
    // host's own font has every letter, as well as can be.
    if matches!(font, Font::Symbol | Font::Own(_)) {
        return vec![(text, false)];
    }
    let mut runs = Vec::new();
    let mut rest = text;
    while let Some(first) = rest.chars().next() {
        let cid = needs_cid(first);
        let end = rest.char_indices().find(|(_, c)| needs_cid(*c) != cid).map_or(rest.len(), |(i, _)| i);
        let (run, tail) = rest.split_at(end);
        runs.push((run, cid));
        rest = tail;
    }
    runs
}

enum LinkTarget {
    Uri(String),
    Page { index: usize, x: f32, y: f32 },
}

struct LinkAnnotation {
    /// PDF coordinates, with the origin at the bottom left.
    rect: [f32; 4],
    target: LinkTarget,
}

/// A page under construction: its size, the [`Step`]s drawn on it, their pictures and its links.
/// Obtain one with [`PdfDoc::add_page`], or with [`Page::new`] to show it on screen.
pub struct Page {
    width: f32,
    height: f32,
    steps: Vec<Step>,
    /// About how many bytes the steps so far take in the file ([`MAX_PAGE_CONTENT`]).
    weight: usize,
    /// The steps already written as PDF text ([`Page::write_steps`]).
    content: String,
    fonts: [bool; FONT_SLOTS],
    images: Vec<ImageData>,
    links: Vec<LinkAnnotation>,
    depth: u32,
}

/// Most bytes of content per page (about) before further drawing is dropped (keeps hostile inputs
/// from exhausting memory).
const MAX_PAGE_CONTENT: usize = 64 * 1024 * 1024;
/// Largest image (pixels) embedded.
const MAX_IMAGE_PIXELS: u64 = 40_000_000;
const MAX_PAGE_LINKS: usize = 4096;
const MAX_LINK_URI_BYTES: usize = 4096;

impl Page {
    /// An empty page of `width_pt` × `height_pt` points.
    pub fn new(width_pt: f32, height_pt: f32) -> Page {
        let width = if width_pt.is_finite() { width_pt.clamp(3.0, 14_400.0) } else { 612.0 };
        let height = if height_pt.is_finite() { height_pt.clamp(3.0, 14_400.0) } else { 792.0 };
        Page {
            width,
            height,
            steps: Vec::new(),
            weight: 0,
            content: String::new(),
            fonts: [false; FONT_SLOTS],
            images: Vec::new(),
            links: Vec::new(),
            depth: 0,
        }
    }
    pub fn width(&self) -> f32 {
        self.width
    }
    pub fn height(&self) -> f32 {
        self.height
    }
    /// What has been drawn, in order. (Empty for a page of a [`PdfDoc`] that a later page
    /// followed: its steps are PDF text by then.)
    pub fn steps(&self) -> &[Step] {
        &self.steps
    }
    /// The picture a [`Step::Image`] names.
    pub fn image(&self, index: usize) -> Option<&ImageData> {
        self.images.get(index)
    }
    fn y(&self, y: f32) -> f32 {
        self.height - y
    }
    fn push(&mut self, step: Step) {
        if self.weight > MAX_PAGE_CONTENT {
            return;
        }
        self.weight += match &step {
            Step::Line { points, .. } | Step::Polygon { points, .. } => 60 + 20 * points.len(),
            Step::Text { text, .. } => 80 + 4 * text.len(),
            Step::Circle { .. } => 300,
            _ => 60,
        };
        self.steps.push(step);
    }

    fn link_rect(&self, rect: Rect) -> Option<[f32; 4]> {
        let Rect { x, y, width, height } = rect;
        if !finite(&[x, y, width, height]) || !extent(width) || !extent(height) || self.links.len() >= MAX_PAGE_LINKS {
            return None;
        }
        let (right, bottom) = (x + width, y + height);
        if !finite(&[right, bottom]) {
            return None;
        }
        let (left, right) = (x.max(0.0), right.min(self.width));
        let (top, bottom) = (y.max(0.0), bottom.min(self.height));
        (right > left && bottom > top).then(|| [left, self.y(bottom), right, self.y(top)])
    }

    /// Adds an invisible clickable area for an external URI. Invalid or excessive links are ignored.
    pub fn link_uri(&mut self, x: f32, y: f32, w: f32, h: f32, uri: &str) {
        let allowed = uri
            .split_once(':')
            .is_some_and(|(scheme, rest)| matches!(scheme.to_ascii_lowercase().as_str(), "http" | "https" | "mailto") && !rest.is_empty());
        if !allowed || uri.len() > MAX_LINK_URI_BYTES || uri.chars().any(char::is_control) {
            return;
        }
        if let Some(rect) = self.link_rect(Rect::new(x, y, w, h)) {
            self.links.push(LinkAnnotation { rect, target: LinkTarget::Uri(uri.to_string()) });
        }
    }

    /// Adds a link to a location on another page of this document (zero-based page index).
    pub fn link_page(&mut self, rect: Rect, page: usize, target: Point) {
        if !finite(&[target.x, target.y]) {
            return;
        }
        if let Some(rect) = self.link_rect(rect) {
            self.links.push(LinkAnnotation { rect, target: LinkTarget::Page { index: page, x: target.x, y: target.y } });
        }
    }

    /// Saves the graphics state (pair with [`Page::restore`]).
    pub fn save(&mut self) {
        self.depth = self.depth.saturating_add(1);
        self.steps.push(Step::Save);
    }
    /// Restores the graphics state saved by [`Page::save`]; extra calls are ignored.
    pub fn restore(&mut self) {
        if self.depth > 0 {
            self.depth -= 1;
            self.steps.push(Step::Restore);
        }
    }
    /// Intersects the clip with a rectangle (until the next [`Page::restore`]).
    pub fn clip_rect(&mut self, x: f32, y: f32, w: f32, h: f32) {
        let number = |v: f32| if v.is_finite() { v } else { 0.0 };
        self.push(Step::Clip(Rect::new(number(x), number(y), number(w).max(0.0), number(h).max(0.0))));
    }

    pub fn fill_rect(&mut self, x: f32, y: f32, w: f32, h: f32, color: Rgb) {
        if extent(w) && extent(h) && finite(&[x, y]) {
            self.push(Step::FillRect { rect: Rect::new(x, y, w, h), color });
        }
    }

    pub fn rect_stroke(&mut self, x: f32, y: f32, w: f32, h: f32, width: f32, color: Rgb) {
        if finite(&[x, y, w, h]) {
            self.push(Step::StrokeRect { rect: Rect::new(x, y, w, h), width: stroke_width(width), color });
        }
    }

    pub fn stroke_line(&mut self, x0: f32, y0: f32, x1: f32, y1: f32, width: f32, color: Rgb) {
        self.stroke_line_dashed(Point::new(x0, y0), Point::new(x1, y1), width, color, &[]);
    }

    /// A line with a dash pattern (`[on, off, …]` in points; empty = solid).
    pub fn stroke_line_dashed(&mut self, start: Point, end: Point, width: f32, color: Rgb, dash: &[f32]) {
        self.line(vec![[start.x, start.y], [end.x, end.y]], width, color, dash, false);
    }

    /// An open polyline.
    pub fn polyline(&mut self, pts: &[[f32; 2]], width: f32, color: Rgb, dash: &[f32]) {
        if pts.len() >= 2 {
            self.line(pts.to_vec(), width, color, dash, true);
        }
    }

    fn line(&mut self, points: Vec<[f32; 2]>, width: f32, color: Rgb, dash: &[f32], round: bool) {
        if points.iter().all(|p| finite(p)) {
            self.push(Step::Line { points, width: stroke_width(width), color, dash: dash_values(dash), round });
        }
    }

    /// A closed polygon, filled and/or stroked.
    pub fn polygon(&mut self, pts: &[[f32; 2]], fill: Option<Rgb>, stroke: Option<(Rgb, f32)>) {
        if pts.len() < 2 || (fill.is_none() && stroke.is_none()) || !pts.iter().all(|p| finite(p)) {
            return;
        }
        self.push(Step::Polygon { points: pts.to_vec(), fill, stroke: stroke.map(|(c, w)| (c, stroke_width(w))) });
    }

    /// A circle.
    pub fn circle(&mut self, cx: f32, cy: f32, r: f32, fill: Option<Rgb>, stroke: Option<(Rgb, f32)>) {
        if !extent(r) || !finite(&[cx, cy]) || (fill.is_none() && stroke.is_none()) {
            return;
        }
        self.push(Step::Circle { center: Point::new(cx, cy), radius: r, fill, stroke: stroke.map(|(c, w)| (c, stroke_width(w))) });
    }

    /// Text with its baseline starting at `(x, y)`.
    pub fn text(&mut self, x: f32, y: f32, size: f32, font: Font, color: Rgb, text: &str) {
        self.text_rotated(Point::new(x, y), size, font, color, text, 0.0);
    }

    /// Text rotated by `angle` radians (clockwise on the page, like the y-down coordinate
    /// system) about its baseline origin.
    pub fn text_rotated(&mut self, origin: Point, size: f32, font: Font, color: Rgb, text: &str, angle: f32) {
        if text.is_empty() || !extent(size) || !finite(&[origin.x, origin.y]) {
            return;
        }
        let angle = if angle.is_finite() { angle } else { 0.0 };
        self.push(Step::Text { origin, size: size.min(10_000.0), font, color, text: text.to_string(), angle });
    }

    /// Draws an RGBA image (`pw`×`ph` pixels, row-major, straight alpha) into the box
    /// `(x, y, w, h)`. Malformed or oversized buffers are ignored.
    pub fn image_rgba(&mut self, destination: Rect, rgba: &[u8], pixel_size: [u32; 2]) {
        let Rect { x, y, width: w, height: h } = destination;
        let [pw, ph] = pixel_size;
        let px = pw as u64 * ph as u64;
        if pw == 0 || ph == 0 || px > MAX_IMAGE_PIXELS || (rgba.len() as u64) < px * 4 || !(extent(w) && extent(h) && finite(&[x, y])) {
            return;
        }
        let px = px as usize;
        let mut rgb = Vec::with_capacity(px * 3);
        let mut alpha = Vec::with_capacity(px);
        for p in rgba.as_chunks::<4>().0.iter().take(px) {
            rgb.extend_from_slice(&[p[0], p[1], p[2]]);
            alpha.push(p[3]);
        }
        let alpha = if alpha.iter().all(|a| *a == 255) { None } else { Some(alpha) };
        let index = self.images.len();
        self.images.push(ImageData { width: pw, height: ph, rgb, alpha });
        self.push(Step::Image { rect: destination, index });
    }

    /// Turns the steps so far into PDF text, after what is written already.
    fn write_steps(&mut self, own: &mut embed::Embedded) {
        for step in std::mem::take(&mut self.steps) {
            self.write_step(&step, own);
        }
    }

    fn write_path(&mut self, points: &[[f32; 2]]) {
        for (i, p) in points.iter().enumerate() {
            let y = self.y(p[1]);
            let _ = write!(self.content, "{} {} {} ", n(p[0]), n(y), if i == 0 { "m" } else { "l" });
        }
    }

    /// The colours and line width of a closed shape.
    fn write_paint(&mut self, fill: Option<Rgb>, stroke: Option<(Rgb, f32)>, join: &str) {
        if let Some(f) = fill {
            let _ = writeln!(self.content, "{}", rgb_op(f, false));
        }
        if let Some((c, w)) = stroke {
            let _ = writeln!(self.content, "{}\n{} w [] 0 d{join}", rgb_op(c, true), n(w));
        }
    }

    fn write_step(&mut self, step: &Step, own: &mut embed::Embedded) {
        let height = self.height;
        // A rectangle as PDF wants it: from its bottom-left corner, y up.
        let re = |r: &Rect| format!("{} {} {} {} re", n(r.x), n(height - (r.y + r.height)), n(r.width), n(r.height));
        let painted = |fill: &Option<Rgb>, stroke: &Option<(Rgb, f32)>| match (fill.is_some(), stroke.is_some()) {
            (true, true) => " B",
            (true, false) => " f",
            _ => " S",
        };
        match step {
            Step::Save => self.content.push('q'),
            Step::Restore => self.content.push('Q'),
            Step::Clip(rect) => {
                let _ = write!(self.content, "{} W n", re(rect));
            }
            Step::FillRect { rect, color } => {
                let _ = write!(self.content, "{}\n{} f", rgb_op(*color, false), re(rect));
            }
            Step::StrokeRect { rect, width, color } => {
                let _ = write!(self.content, "{}\n{} w [] 0 d\n{} S", rgb_op(*color, true), n(*width), re(rect));
            }
            Step::Line { points, width, color, dash, round } => {
                let dash: Vec<String> = dash.iter().map(|v| n(*v)).collect();
                let join = if *round { " 1 j" } else { "" };
                let _ = writeln!(self.content, "{}\n{} w [{}] 0 d{join}", rgb_op(*color, true), n(*width), dash.join(" "));
                self.write_path(points);
                self.content.push('S');
            }
            Step::Polygon { points, fill, stroke } => {
                self.write_paint(*fill, *stroke, " 1 j");
                self.write_path(points);
                self.content.push('h');
                self.content.push_str(painted(fill, stroke));
            }
            Step::Circle { center, radius, fill, stroke } => {
                self.write_paint(*fill, *stroke, "");
                self.write_circle(center.x, self.y(center.y), *radius);
                self.content.push_str(painted(fill, stroke));
            }
            Step::Text { origin, size, font, color, text, angle } => {
                self.write_text_start(*origin, *color, *angle);
                match font {
                    Font::Own(font) => own.write(&mut self.content, *font, *size, text),
                    _ => self.write_text(*size, *font, text),
                }
                self.content.push_str("ET");
            }
            Step::Image { rect, index } => {
                let y = self.y(rect.y + rect.height);
                let _ = write!(self.content, "q {} 0 0 {} {} {} cm /Im{} Do Q", n(rect.width), n(rect.height), n(rect.x), n(y), index + 1);
            }
        }
        self.content.push('\n');
    }

    /// A circle about `(cx, y)` (y up) as four cubic Béziers.
    fn write_circle(&mut self, cx: f32, y: f32, r: f32) {
        const K: f32 = 0.552_284_8;
        let k = r * K;
        let _ = write!(self.content, "{} {} m", n(cx + r), n(y));
        for (a, b, end) in [
            ((cx + r, y + k), (cx + k, y + r), (cx, y + r)),
            ((cx - k, y + r), (cx - r, y + k), (cx - r, y)),
            ((cx - r, y - k), (cx - k, y - r), (cx, y - r)),
            ((cx + k, y - r), (cx + r, y - k), (cx + r, y)),
        ] {
            let _ = write!(self.content, " {} {} {} {} {} {} c", n(a.0), n(a.1), n(b.0), n(b.1), n(end.0), n(end.1));
        }
        self.content.push_str(" h");
    }

    fn write_text_start(&mut self, origin: Point, color: Rgb, angle: f32) {
        let (sn, cs) = angle.sin_cos();
        let y = self.y(origin.y);
        // Clockwise in y-down = counter-clockwise negated in PDF's y-up space.
        let _ = write!(self.content, "BT\n{}\n{} {} {} {} {} {} Tm\n", rgb_op(color, false), n(cs), n(-sn), n(sn), n(cs), n(origin.x), n(y));
    }

    fn write_text(&mut self, size: f32, font: Font, text: &str) {
        // Each `Tj` advances the text position, so the runs follow each other on the baseline.
        for (run, fallback) in text_runs(font, text) {
            let (slot, string) = if fallback { (CID_FONT, pdf_utf16_string(run)) } else { (font.index(), pdf_string_in(run, font == Font::Symbol)) };
            if let Some(f) = self.fonts.get_mut(slot) {
                *f = true;
            }
            let _ = write!(self.content, "/F{} {} Tf\n{} Tj\n", slot + 1, n(size), string);
        }
    }
}

/// Document metadata.
#[derive(Clone, Debug, Default)]
pub struct Info {
    pub title: String,
    pub author: String,
    pub creator: String,
}

/// A PDF document under construction.
#[derive(Default)]
pub struct PdfDoc {
    pages: Vec<Page>,
    pub info: Info,
    /// Compress what the file holds (about a tenth of the size).
    pub compress: bool,
    own: embed::Embedded,
}

/// PackBits-style run-length encoding (PDF `RunLengthDecode`).
fn run_length(data: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(data.len() / 2 + 16);
    let mut i = 0;
    while i < data.len() {
        let b = data[i];
        let mut run = 1;
        while i + run < data.len() && run < 128 && data[i + run] == b {
            run += 1;
        }
        if run >= 2 {
            out.push((257 - run) as u8);
            out.push(b);
            i += run;
            continue;
        }
        // Literal run until the next repeat of 3+ or 128 bytes.
        let start = i;
        let mut len = 0;
        while i < data.len() && len < 128 {
            if i + 2 < data.len() && data[i] == data[i + 1] && data[i] == data[i + 2] {
                break;
            }
            i += 1;
            len += 1;
        }
        if len == 0 {
            // Next is a repeat; loop will handle it.
            continue;
        }
        out.push((len - 1) as u8);
        out.extend_from_slice(&data[start..start + len]);
    }
    out.push(128);
    out
}

/// How hard streams are compressed: a page of cells gets about a tenth of its size at any level, and
/// the higher ones take several times as long.
const LEVEL: u8 = 3;

/// A stream object with these entries in its dictionary.
fn stream(dict: &str, data: &[u8], compress: bool) -> Vec<u8> {
    if compress { packed_stream(dict, &packed(data)) } else { stream_as_is(dict, data) }
}

fn packed(data: &[u8]) -> Vec<u8> {
    miniz_oxide::deflate::compress_to_vec_zlib(data, LEVEL)
}

/// A stream object of what [`packed`] gave.
fn packed_stream(dict: &str, data: &[u8]) -> Vec<u8> {
    stream_as_is(&format!("{dict} /Filter /FlateDecode"), data)
}

fn stream_as_is(dict: &str, data: &[u8]) -> Vec<u8> {
    let mut o = format!("<< {dict} /Length {} >>\nstream\n", data.len()).into_bytes();
    o.extend_from_slice(data);
    o.extend_from_slice(b"\nendstream");
    o
}

/// The stream of a picture's pixels.
fn picture_stream(dict: &str, pixels: &[u8], compress: bool) -> Vec<u8> {
    if compress { stream(dict, pixels, true) } else { stream(&format!("{dict} /Filter /RunLengthDecode"), &run_length(pixels), false) }
}

/// Longest Info string written, in characters; longer values are cut on a character boundary.
const MAX_INFO_CHARS: usize = 1024;

/// A PDF text string (document Info entries) for `text`: a literal `( … )` for printable ASCII,
/// otherwise UTF-16BE with a byte-order mark as a hex string (ISO 32000-1 7.9.2.2).
fn pdf_text_string(text: &str) -> String {
    pdf_text_string_whole(&text.chars().take(MAX_INFO_CHARS).collect::<String>())
}

/// [`pdf_text_string`] however long the text is.
fn pdf_text_string_whole(text: &str) -> String {
    if text.chars().all(|c| matches!(c, ' '..='~')) {
        return pdf_string(text);
    }
    let mut s = String::with_capacity(text.len() * 4 + 6);
    s.push_str("<FEFF");
    for unit in text.encode_utf16() {
        let _ = write!(s, "{unit:04X}");
    }
    s.push('>');
    s
}

impl PdfDoc {
    pub fn new() -> PdfDoc {
        PdfDoc::default()
    }

    /// Adds a page of `width_pt` × `height_pt` points and returns it for drawing.
    pub fn add_page(&mut self, width_pt: f32, height_pt: f32) -> &mut Page {
        // The page before is complete: its steps become PDF text, which is smaller.
        if let Some(page) = self.pages.last_mut() {
            page.write_steps(&mut self.own);
        }
        self.pages.push(Page::new(width_pt, height_pt));
        let i = self.pages.len() - 1;
        &mut self.pages[i]
    }

    pub fn page_count(&self) -> usize {
        self.pages.len()
    }

    /// The page at `i`, to keep drawing on it.
    pub fn page_mut(&mut self, i: usize) -> Option<&mut Page> {
        self.pages.get_mut(i)
    }

    /// To be asked when everything is drawn: how many different letters the host drew
    /// ([`DrawLetter`]) the document has no room for. An empty box stands for each.
    pub fn letters_left_out(&mut self) -> usize {
        for page in &mut self.pages {
            while page.depth > 0 {
                page.restore();
            }
            page.write_steps(&mut self.own);
        }
        self.own.left_out()
    }

    /// Serializes the document. A document without pages gets one blank Letter page.
    pub fn finish(mut self) -> Vec<u8> {
        if self.pages.is_empty() {
            self.add_page(612.0, 792.0);
        }
        self.letters_left_out();
        own::forget_lines();
        // Object numbering: 1 catalog, 2 page tree, 3 info, then fonts, then per page.
        let mut used = [false; FONT_SLOTS];
        for p in &self.pages {
            for (u, f) in used.iter_mut().zip(p.fonts.iter()) {
                *u |= *f;
            }
        }
        let mut next = 4u32;
        let mut font_ids = [0u32; FONT_SLOTS];
        for (i, u) in used.iter().enumerate() {
            if *u {
                font_ids[i] = next;
                // The CID font also needs its descendant font and font descriptor.
                next += if i == CID_FONT { 3 } else { 1 };
            }
        }
        let mut objects: Vec<(u32, Vec<u8>)> = Vec::new();
        let mut kids = Vec::new();
        let mut annotations = Vec::new();
        let page_count = self.pages.len();
        let mut font_dict = String::new();
        for (i, id) in font_ids.iter().enumerate() {
            if *id != 0 {
                let _ = write!(font_dict, "/F{} {} 0 R ", i + 1, id);
                if i == CID_FONT {
                    let (cid_id, desc_id) = (id + 1, id + 2);
                    objects.push((
                        *id,
                        format!(
                            "<< /Type /Font /Subtype /Type0 /BaseFont /{CID_BASE_FONT} /Encoding /UniGB-UTF16-H /DescendantFonts [{cid_id} 0 R] >>"
                        )
                        .into_bytes(),
                    ));
                    objects.push((
                        cid_id,
                        format!(
                            "<< /Type /Font /Subtype /CIDFontType0 /BaseFont /{CID_BASE_FONT} /CIDSystemInfo << /Registry (Adobe) /Ordering (GB1) /Supplement 4 >> /FontDescriptor {desc_id} 0 R /DW {FALLBACK_WIDTH} >>"
                        )
                        .into_bytes(),
                    ));
                    objects.push((
                        desc_id,
                        format!(
                            "<< /Type /FontDescriptor /FontName /{CID_BASE_FONT} /Flags 6 /FontBBox [-25 -254 1000 880] /ItalicAngle 0 /Ascent 880 /Descent -120 /CapHeight 880 /StemV 93 >>"
                        )
                        .into_bytes(),
                    ));
                    continue;
                }
                let name = Font::ALL.get(i).copied().unwrap_or_default().base_name();
                let enc = if name.starts_with("Symbol") { "" } else { " /Encoding /WinAnsiEncoding" };
                objects.push((*id, format!("<< /Type /Font /Subtype /Type1 /BaseFont /{name}{enc} >>").into_bytes()));
            }
        }
        font_dict.push_str(&std::mem::take(&mut self.own).objects(&mut next, &mut objects));
        for page in &mut self.pages {
            let mut xobjects = String::new();
            for (k, img) in page.images.iter().enumerate() {
                let img_id = next;
                next += 1;
                let smask = match &img.alpha {
                    Some(a) => {
                        let id = next;
                        next += 1;
                        let dict = format!(
                            "/Type /XObject /Subtype /Image /Width {} /Height {} /ColorSpace /DeviceGray /BitsPerComponent 8",
                            img.width, img.height
                        );
                        objects.push((id, picture_stream(&dict, a, self.compress)));
                        format!(" /SMask {id} 0 R")
                    }
                    None => String::new(),
                };
                let dict = format!(
                    "/Type /XObject /Subtype /Image /Width {} /Height {} /ColorSpace /DeviceRGB /BitsPerComponent 8{smask}",
                    img.width, img.height
                );
                objects.push((img_id, picture_stream(&dict, &img.rgb, self.compress)));
                let _ = write!(xobjects, "/Im{} {} 0 R ", k + 1, img_id);
            }
            let content_id = next;
            let page_id = next + 1;
            next += 2;
            let body = std::mem::take(&mut page.content);
            objects.push((content_id, stream("", body.as_bytes(), self.compress)));
            let xo = if xobjects.is_empty() { String::new() } else { format!(" /XObject << {xobjects}>>") };
            let mut link_refs = String::new();
            for link in std::mem::take(&mut page.links) {
                if matches!(&link.target, LinkTarget::Page { index, .. } if *index >= page_count) {
                    continue;
                }
                let id = next;
                next += 1;
                let _ = write!(link_refs, "{id} 0 R ");
                annotations.push((id, link));
            }
            let annots = if link_refs.is_empty() { String::new() } else { format!(" /Annots [{link_refs}]") };
            objects.push((
                page_id,
                format!(
                    "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 {} {}] /Resources << /ProcSet [/PDF /Text /ImageB /ImageC] /Font << {}>>{} >> /Contents {} 0 R{} >>",
                    n(page.width),
                    n(page.height),
                    font_dict,
                    xo,
                    content_id,
                    annots
                )
                .into_bytes(),
            ));
            kids.push(page_id);
        }
        for (id, link) in annotations {
            let [x0, y0, x1, y1] = link.rect;
            let action = match link.target {
                LinkTarget::Uri(uri) => format!("/A << /S /URI /URI {} >>", pdf_uri_string(&uri)),
                LinkTarget::Page { index, x, y } => {
                    let Some(&page_id) = kids.get(index) else { continue };
                    let height = self.pages.get(index).map_or(0.0, |p| p.height);
                    format!("/Dest [{page_id} 0 R /XYZ {} {} null]", n(x), n(height - y))
                }
            };
            objects.push((
                id,
                format!("<< /Type /Annot /Subtype /Link /Rect [{} {} {} {}] /Border [0 0 0] {action} >>", n(x0), n(y0), n(x1), n(y1)).into_bytes(),
            ));
        }
        objects.push((1, b"<< /Type /Catalog /Pages 2 0 R >>".to_vec()));
        let kids_s: Vec<String> = kids.iter().map(|k| format!("{k} 0 R")).collect();
        objects.push((2, format!("<< /Type /Pages /Kids [{}] /Count {} >>", kids_s.join(" "), kids.len()).into_bytes()));
        let creator = if self.info.creator.is_empty() { "GridCraft" } else { &self.info.creator };
        let mut info = format!("<< /Producer {} /Creator {}", pdf_text_string("GridCraft PDF"), pdf_text_string(creator));
        if !self.info.title.is_empty() {
            let _ = write!(info, " /Title {}", pdf_text_string(&self.info.title));
        }
        if !self.info.author.is_empty() {
            let _ = write!(info, " /Author {}", pdf_text_string(&self.info.author));
        }
        info.push_str(" >>");
        objects.push((3, info.into_bytes()));
        objects.sort_by_key(|(id, _)| *id);

        let mut out: Vec<u8> = Vec::new();
        out.extend_from_slice(b"%PDF-1.7\n%\xE2\xE3\xCF\xD3\n");
        let mut offsets = vec![0usize; next as usize];
        for (id, body) in &objects {
            if let Some(slot) = offsets.get_mut(*id as usize) {
                *slot = out.len();
            }
            out.extend_from_slice(format!("{id} 0 obj\n").as_bytes());
            out.extend_from_slice(body);
            out.extend_from_slice(b"\nendobj\n");
        }
        let xref = out.len();
        let mut x = format!("xref\n0 {}\n0000000000 65535 f \n", next);
        for off in offsets.iter().skip(1) {
            let _ = writeln!(x, "{off:010} 00000 n ");
        }
        let _ = write!(x, "trailer\n<< /Size {} /Root 1 0 R /Info 3 0 R >>\nstartxref\n{}\n%%EOF\n", next, xref);
        out.extend_from_slice(x.as_bytes());
        out
    }
}

#[cfg(test)]
mod own_tests;
#[cfg(test)]
mod tests;
