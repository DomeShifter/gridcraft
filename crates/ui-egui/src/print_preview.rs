//! A printed page on screen. [`PagePreview`] replays the drawing steps of a page of a
//! [`PrintJob`](gridcraft_engine::cmd::print::PrintJob): the same list the PDF is written from, so
//! what it shows is what is printed.
use std::collections::HashMap;

use egui::epaint::{PathShape, PathStroke, TextShape};
use egui::{Color32, ColorImage, FontFamily, FontId, Painter, Pos2, Rect, Shape, Stroke, StrokeKind, TextureHandle, TextureOptions, pos2, vec2};
use gridcraft_engine::cmd::print::pdf::{self, FALLBACK_WIDTH, Font, ImageData, Page, Step, text_runs};

use crate::equation::fill_polygon;
use crate::{fonts, theme};

/// The typefaces a printed page is set in, by the names a host adds their faces under
/// ([`fonts::add_web_face`], [`fonts::keep_families`]). A PDF names Helvetica, Times and Courier;
/// these (or a free font with the same letter widths) are what stands on the paper.
pub const FAMILIES: [&str; 3] = ["Arial", "Times New Roman", "Courier New"];

/// The typefaces of [`FAMILIES`] are there, so a preview has the letters of the paper. Before
/// that, letters would stand in other places than in print: say that the preview is coming.
pub fn fonts_ready() -> bool {
    FAMILIES.iter().all(|f| fonts::is_bound(&fonts::role_key(f, false, false)))
}

/// Text is measured at this size, where rounding to pixels doesn't show.
const MEASURE: f32 = 1000.0;

/// One printed page, ready to be painted at any size.
pub struct PagePreview {
    page: Page,
    textures: Vec<Option<TextureHandle>>,
    /// Letter widths in 1/1000 of the text size.
    widths: HashMap<(Font, char), f32>,
}

impl PagePreview {
    pub fn new(page: Page) -> PagePreview {
        PagePreview { page, textures: Vec::new(), widths: HashMap::new() }
    }

    /// Width and height in points.
    pub fn size(&self) -> egui::Vec2 {
        vec2(self.page.width(), self.page.height())
    }

    /// Paints the page over `at`, which should have the page's proportions. The paper itself is
    /// white, in a dark look too.
    pub fn paint(&mut self, painter: &Painter, at: Rect) {
        let z = at.width() / self.page.width();
        let to = |x: f32, y: f32| at.min + vec2(x, y) * z;
        let rect_at = |r: &pdf::Rect| Rect::from_two_pos(to(r.x, r.y), to(r.x + r.width, r.y + r.height));
        let paper = painter.with_clip_rect(painter.clip_rect().intersect(at));
        paper.rect_filled(at, 0.0, Color32::WHITE);
        let mut clips = vec![paper];
        for step in self.page.steps() {
            let Some(p) = clips.last() else { return };
            match step {
                Step::Save => clips.push(p.clone()),
                Step::Restore => {
                    // A page never restores more than it saved, so the paper stays.
                    clips.pop();
                }
                Step::Clip(r) => {
                    let narrowed = p.with_clip_rect(p.clip_rect().intersect(rect_at(r)));
                    if let Some(top) = clips.last_mut() {
                        *top = narrowed;
                    }
                }
                Step::FillRect { rect, color } => {
                    p.rect_filled(rect_at(rect), 0.0, theme::color32(*color));
                }
                Step::StrokeRect { rect, width, color } => {
                    p.rect_stroke(rect_at(rect), 0.0, Stroke::new(width * z, theme::color32(*color)), StrokeKind::Middle);
                }
                Step::Line { points, width, color, dash, .. } => {
                    let points: Vec<Pos2> = points.iter().map(|q| to(q[0], q[1])).collect();
                    let stroke = Stroke::new(width * z, theme::color32(*color));
                    if dash.is_empty() {
                        p.add(PathShape::line(points, stroke));
                    } else {
                        p.extend(dashes(&points, stroke, dash, z));
                    }
                }
                Step::Polygon { points, fill, stroke } => {
                    let points: Vec<Pos2> = points.iter().map(|q| to(q[0], q[1])).collect();
                    if let Some(f) = fill {
                        p.add(Shape::mesh(fill_polygon(&points, theme::color32(*f))));
                    }
                    if let Some((c, w)) = stroke {
                        p.add(PathShape::closed_line(points, PathStroke::new(w * z, theme::color32(*c))));
                    }
                }
                Step::Circle { center, radius, fill, stroke } => {
                    let fill = fill.map_or(Color32::TRANSPARENT, theme::color32);
                    let stroke = stroke.map_or(Stroke::NONE, |(c, w)| Stroke::new(w * z, theme::color32(c)));
                    p.circle(to(center.x, center.y), radius * z, fill, stroke);
                }
                Step::Text { origin, size, font, color, text, angle } => {
                    let line = Line { start: to(origin.x, origin.y), size: size * z, font: *font, color: theme::color32(*color), angle: *angle };
                    line.paint(p, text, &mut self.widths);
                }
                Step::Image { rect, index } => {
                    if self.textures.len() <= *index {
                        self.textures.resize(index + 1, None);
                    }
                    if let (Some(slot), Some(picture)) = (self.textures.get_mut(*index), self.page.image(*index)) {
                        let texture = slot.get_or_insert_with(|| p.ctx().load_texture("printed picture", pixels(picture), TextureOptions::LINEAR));
                        let all = Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0));
                        p.image(texture.id(), rect_at(rect), all, Color32::WHITE);
                    }
                }
            }
        }
    }
}

fn dashes(points: &[Pos2], stroke: Stroke, dash: &[f32], z: f32) -> Vec<Shape> {
    // `[on, off, …]`; an odd number of entries is repeated, as PDF does.
    let twice: Vec<f32> = dash.iter().chain(dash.iter().filter(|_| dash.len() % 2 == 1)).map(|v| v * z).collect();
    let (on, off): (Vec<f32>, Vec<f32>) = twice.as_chunks::<2>().0.iter().map(|[a, b]| (*a, *b)).unzip();
    Shape::dashed_line_with_offset(points, stroke, &on, &off, 0.0)
}

fn pixels(picture: &ImageData) -> ColorImage {
    let size = [picture.width as usize, picture.height as usize];
    match &picture.alpha {
        None => ColorImage::from_rgb(size, &picture.rgb),
        Some(alpha) => {
            let rgba: Vec<u8> = picture.rgb.as_chunks::<3>().0.iter().zip(alpha).flat_map(|([r, g, b], a)| [*r, *g, *b, *a]).collect();
            ColorImage::from_rgba_unmultiplied(size, &rgba)
        }
    }
}

/// One line of printed text on screen.
struct Line {
    /// Its baseline's start.
    start: Pos2,
    size: f32,
    font: Font,
    color: Color32,
    angle: f32,
}

impl Line {
    /// In the screen's own font, whose pairs of letters the PDF sets as the screen does.
    fn paint_whole(&self, p: &Painter, text: &str, own: pdf::OwnFont) {
        let family = FontFamily::Name(own.name().into());
        let known = p.fonts(|f| f.definitions().families.contains_key(&family));
        let family = if known { family } else { FontFamily::Proportional };
        let galley = p.layout_no_wrap(text.to_string(), FontId::new(self.size, family), self.color);
        let base = galley.rows.first().and_then(|r| Some(r.pos.y + r.glyphs.first()?.pos.y)).unwrap_or(0.0);
        // Laid out, the line is a little wider or narrower than on paper: letters stand on whole pixels.
        let at = self.start + egui::emath::Rot2::from_angle(self.angle) * vec2(0.0, -base);
        p.add(TextShape::new(at, galley, self.color).with_angle(self.angle));
    }

    /// Letter by letter, each where the PDF has it: a PDF viewer sets no pairs of letters closer
    /// together, as laying out the whole line here would.
    fn paint(&self, p: &Painter, text: &str, widths: &mut HashMap<(Font, char), f32>) {
        if let Font::Own(own) = self.font {
            return self.paint_whole(p, text, own);
        }
        let family = family(self.font);
        let along = egui::emath::Rot2::from_angle(self.angle);
        let mut x = 0.0;
        for (run, fallback) in text_runs(self.font, text) {
            let family = if fallback { FontFamily::Proportional } else { family.clone() };
            for c in run.chars() {
                // Characters past U+FFFF (emoji) print as an empty place.
                if !c.is_whitespace() && c <= '\u{FFFF}' {
                    let galley = p.layout_no_wrap(c.to_string(), FontId::new(self.size, family.clone()), self.color);
                    let base = galley.rows.first().and_then(|r| Some(r.pos.y + r.glyphs.first()?.pos.y)).unwrap_or(0.0);
                    let at = self.start + along * vec2(x, -base);
                    p.add(TextShape::new(at, galley, self.color).with_angle(self.angle));
                }
                let width = if fallback {
                    f32::from(FALLBACK_WIDTH)
                } else if self.font == Font::Symbol {
                    f32::from(self.font.char_width(c))
                } else {
                    *widths.entry((self.font, c)).or_insert_with(|| p.fonts_mut(|f| f.glyph_width(&FontId::new(MEASURE, family.clone()), c)))
                };
                x += width * self.size / 1000.0;
            }
        }
    }
}

fn family(font: Font) -> FontFamily {
    let (name, bold, italic) = match font {
        Font::Helvetica => (FAMILIES[0], false, false),
        Font::HelveticaBold => (FAMILIES[0], true, false),
        Font::HelveticaOblique => (FAMILIES[0], false, true),
        Font::HelveticaBoldOblique => (FAMILIES[0], true, true),
        Font::TimesRoman => (FAMILIES[1], false, false),
        Font::TimesBold => (FAMILIES[1], true, false),
        Font::TimesItalic => (FAMILIES[1], false, true),
        Font::TimesBoldItalic => (FAMILIES[1], true, true),
        Font::Courier => (FAMILIES[2], false, false),
        Font::CourierBold => (FAMILIES[2], true, false),
        Font::CourierOblique => (FAMILIES[2], false, true),
        Font::CourierBoldOblique => (FAMILIES[2], true, true),
        Font::Symbol | Font::Own(_) => return FontFamily::Proportional,
    };
    let role = fonts::role_key(name, bold, italic);
    if fonts::is_bound(&role) { FontFamily::Name(role.into()) } else { FontFamily::Proportional }
}

#[cfg(test)]
mod tests {
    use gridcraft_engine::Session;
    use gridcraft_engine::cmd::print::PrintJob;
    use serde_json::json;

    use super::*;

    /// Every letter stands where the page has it, at any size, and cells still clip their text.
    #[test]
    fn a_page_is_painted_from_its_own_steps() {
        let mut s = Session::new();
        s.new_workbook();
        s.execute("range.setValues", json!({"range": "A1", "values": [["Ab", "far too long for its cell"], ["", "x"]]})).unwrap();
        s.execute("range.setValues", json!({"range": "C1", "values": [["next"]]})).unwrap();
        s.execute("home.fillColor", json!({"range": "A2", "color": "#FF0000"})).unwrap();
        let mut job = PrintJob::from_params(&s, &json!({}), "file.print").unwrap();
        let mut view = PagePreview::new(job.page(&s.doc().unwrap().wb, 0).unwrap());
        let z = 0.5;
        let at = Rect::from_min_size(pos2(30.0, 40.0), view.size() * z);
        let ctx = egui::Context::default();
        let mut shapes = Vec::new();
        for _ in 0..2 {
            let mut out = ctx.run_ui(Default::default(), |ui| view.paint(&ui.painter().with_clip_rect(Rect::EVERYTHING), at));
            out.textures_delta.clear();
            shapes = out.shapes;
        }
        let steps = view.page.steps();
        let red = steps.iter().find_map(|s| if let Step::FillRect { rect, color: [255, 0, 0] } = s { Some(*rect) } else { None }).unwrap();
        let painted =
            shapes.iter().find_map(|s| if let Shape::Rect(r) = &s.shape { (r.fill == Color32::RED).then_some(r.rect) } else { None }).unwrap();
        assert!((painted.min - (at.min + vec2(red.x, red.y) * z)).length() < 0.01 && (painted.width() - red.width * z).abs() < 0.01);

        let start =
            steps.iter().find_map(|s| if let Step::Text { origin, text, .. } = s { (text == "Ab").then_some(*origin) } else { None }).unwrap();
        let letter = |c: &str| {
            shapes.iter().find_map(|s| if let Shape::Text(t) = &s.shape { (t.galley.text() == c).then_some((t, s.clip_rect)) } else { None }).unwrap()
        };
        let (a, _) = letter("A");
        let row = &a.galley.rows[0];
        let baseline = a.pos.y + row.pos.y + row.glyphs[0].pos.y;
        assert!((a.pos.x - (at.min.x + start.x * z)).abs() < 0.01 && (baseline - (at.min.y + start.y * z)).abs() < 0.01);
        assert!(letter("b").0.pos.x > a.pos.x);
        let (_, clip) = letter("f");
        assert!(clip.right() < at.right() && at.contains_rect(clip), "kept inside its cell: {clip:?}");
    }
}
