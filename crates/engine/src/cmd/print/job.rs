//! One print: the pages the choices give, each page as a drawing, and all of them as a PDF.
use super::draw::{Block, PrintedBlock, draw_block, draw_block_links, draw_headings, make_block, printed_target};
use super::header_footer::draw_header_footer;
use super::layout::{seg_size, segments};
use super::objects::draw_objects;
use super::{
    CellRef, HfContext, Json, MAX_PAGES, Orientation, Page, PdfDoc, PicCache, Point, PrintOptions, RangeRef, Rect, Result, Session, SheetLayout,
    Workbook, bad, hf_date_time, json, layouts,
};
use crate::cf::CfCache;

/// A page of a [`PrintJob`].
#[derive(Clone, Copy, Debug)]
struct JobPage {
    /// Its sheet's place in [`PrintJob::layouts`], and its place among that sheet's pages.
    layout: usize,
    index: usize,
    /// Its number, counted over every page before some were chosen (`&P` prints it).
    number: usize,
}

/// A print of a workbook as it is now. Laying out is quick; nothing is drawn until a page is asked
/// for. The PDF and a preview both draw with [`PrintJob::page`], so a preview shows what is
/// printed. Make a new job when the workbook or the choices change.
pub struct PrintJob {
    layouts: Vec<SheetLayout>,
    pages: Vec<JobPage>,
    all_pages: usize,
    cut: bool,
    wants_past_limit: bool,
    own_fonts: bool,
    letters_left_out: usize,
    file: String,
    path: String,
    date: String,
    time: String,
    /// Kept between pages: conditional formats' statistics by sheet, and decoded pictures (a
    /// floating picture spanning 40 pages was decoded 40 times, #2389).
    looks: std::collections::HashMap<usize, CfCache>,
    pics: PicCache,
}

impl Session {
    /// The choices of a print command, with this session's start for sheets that say nothing and
    /// its fonts: for a [`PrintJob::new`] on a copy of a workbook.
    pub fn print_options(&self, p: &Json, cmd: &str) -> Result<PrintOptions> {
        let mut opts = PrintOptions::from_params(p, cmd)?;
        opts.defaults = self.print_defaults.clone();
        opts.fonts = self.print_fonts.fresh();
        Ok(opts)
    }
}

impl PrintJob {
    /// The active workbook's print with a print command's parameters.
    pub fn from_params(s: &Session, p: &Json, cmd: &str) -> Result<PrintJob> {
        let opts = s.print_options(p, cmd)?;
        let d = s.doc()?;
        let job = PrintJob::new(&d.wb, &opts, &d.display_title(), d.path.as_deref().unwrap_or_default());
        if job.pages.is_empty() {
            return Err(bad(cmd, format!("there are only {} pages", job.all_pages)));
        }
        Ok(job)
    }

    pub fn new(wb: &Workbook, opts: &PrintOptions, file: &str, path: &str) -> PrintJob {
        let layouts = layouts(wb, opts);
        let all = layouts.iter().enumerate().flat_map(|(layout, l)| (0..l.pages.len()).map(move |index| (layout, index)));
        let mut pages: Vec<JobPage> = all.zip(1..).map(|((layout, index), number)| JobPage { layout, index, number }).collect();
        let all_pages = pages.len();
        // Pages stop at the limit: within a sheet's rows or columns, among its pages, or before the
        // last sheet of a whole workbook (taken as cut, whether or not that sheet has anything).
        let short = |l: &SheetLayout| {
            let ends_early = |bands: &[(u32, u32)], end: u32| bands.last().is_some_and(|b| b.1 < end);
            ends_early(&l.row_bands, l.area.end.row)
                || ends_early(&l.col_bands, l.area.end.col)
                || l.pages.len() < l.row_bands.len().saturating_mul(l.col_bands.len())
        };
        let more_sheets = opts.all_sheets && layouts.last().is_some_and(|l| l.sheet + 1 < wb.sheets.len());
        let cut = layouts.iter().any(short) || (all_pages >= MAX_PAGES && more_sheets);
        if let Some(chosen) = &opts.pages {
            pages.retain(|p| chosen.iter().any(|(a, b)| (*a..=*b).contains(&p.number)));
        }
        let (date, time) = hf_date_time(wb);
        PrintJob {
            layouts,
            pages,
            all_pages,
            cut,
            wants_past_limit: opts.pages.as_ref().is_none_or(|chosen| chosen.iter().any(|(_, last)| *last > all_pages)),
            own_fonts: opts.fonts.is_own(),
            letters_left_out: 0,
            file: file.to_string(),
            path: path.to_string(),
            date,
            time,
            looks: Default::default(),
            pics: PicCache::new(),
        }
    }

    /// How many pages are printed.
    pub fn page_count(&self) -> usize {
        self.pages.len()
    }

    /// How many pages there are before some were chosen.
    pub fn all_pages(&self) -> usize {
        self.all_pages
    }

    /// The print has more pages than [`MAX_PAGES`]; the rest is left out.
    pub fn is_cut(&self) -> bool {
        self.cut
    }

    /// This print has not all it was asked for: pages past the limit are missing, and either
    /// everything was asked for or some of the chosen pages are among them.
    pub fn leaves_out(&self) -> bool {
        self.cut && self.wants_past_limit
    }

    /// How many different letters the PDF made last has an empty box for: it had no room for more.
    pub fn letters_left_out(&self) -> usize {
        self.letters_left_out
    }

    /// Width and height in points of page `i` (0-based, among the pages printed).
    pub fn page_size(&self, i: usize) -> Option<(f32, f32)> {
        let lay = self.layouts.get(self.pages.get(i)?.layout)?;
        Some((lay.page_w, lay.page_h))
    }

    /// What page `i` holds and how it is set, for a list of pages.
    pub fn page_info(&self, wb: &Workbook, i: usize) -> Option<Json> {
        let page = self.pages.get(i)?;
        let lay = self.layouts.get(page.layout)?;
        let (ri, ci) = lay.pages.get(page.index)?;
        let (rb, cb) = (lay.row_bands.get(*ri)?, lay.col_bands.get(*ci)?);
        let range = RangeRef::new(CellRef::new(rb.0, cb.0), CellRef::new(rb.1, cb.1));
        Some(json!({
            "page": page.number,
            "sheet": wb.sheet(lay.sheet).map(|s| s.name.clone()).unwrap_or_default(),
            "range": range.a1(),
            "rows": format!("{}:{}", rb.0 + 1, rb.1 + 1),
            "columns": format!("{}:{}", gridcraft_core::col_to_letters(cb.0), gridcraft_core::col_to_letters(cb.1)),
            "scale": (lay.scale * 1000.0).round() / 10.0,
            "paper": lay.settings.paper,
            "orientation": if lay.settings.orientation == Orientation::Landscape { "landscape" } else { "portrait" },
            "pageOrder": lay.settings.page_order.id(),
            "width": lay.page_w,
            "height": lay.page_h,
        }))
    }

    /// Page `i` as a drawing: what the PDF has on that page.
    pub fn page(&mut self, wb: &Workbook, i: usize) -> Option<Page> {
        let (w, h) = self.page_size(i)?;
        let mut page = Page::new(w, h);
        self.draw(wb, i, &mut page, &mut Links::default());
        Some(page)
    }

    /// The print as a PDF, with its number of pages.
    pub fn pdf(&mut self, wb: &Workbook) -> (Vec<u8>, usize) {
        let mut doc = PdfDoc::new();
        doc.compress = self.own_fonts;
        doc.info.title = if wb.props.title.is_empty() { self.file.clone() } else { wb.props.title.clone() };
        doc.info.author = wb.props.author.clone();
        let mut links = Links::default();
        for i in 0..self.pages.len() {
            if let Some((w, h)) = self.page_size(i) {
                self.draw(wb, i, doc.add_page(w, h), &mut links);
            }
        }
        for link in links.pending {
            if let Some((target_page, x, y)) = printed_target(wb, &links.blocks, link.sheet, &link.target)
                && let Some(page) = doc.page_mut(link.page)
            {
                let (lx, ly, w, h) = link.rect;
                page.link_page(Rect::new(lx, ly, w, h), target_page, Point::new(x, y));
            }
        }
        let n = doc.page_count();
        self.letters_left_out = doc.letters_left_out();
        (doc.finish(), n)
    }

    /// Draws page `i` on `pg`: the one place where a printed page is drawn.
    fn draw(&mut self, wb: &Workbook, i: usize, pg: &mut Page, links: &mut Links) {
        let Some(page) = self.pages.get(i) else { return };
        let Some(lay) = self.layouts.get(page.layout) else { return };
        let Some(sh) = wb.sheet(lay.sheet) else { return };
        let Some((ri, ci)) = lay.pages.get(page.index) else { return };
        let (Some(rband), Some(cband)) = (lay.row_bands.get(*ri).copied(), lay.col_bands.get(*ci).copied()) else { return };
        let mut cf = if sh.cond_formats.is_empty() { None } else { Some(self.looks.remove(&lay.sheet).unwrap_or_default()) };
        let k = lay.k();
        let (aw, ah) = lay.avail();
        let rsegs = segments(lay.title_rows, rband);
        let csegs = segments(lay.title_cols, cband);
        let content_w = (lay.heading_w + csegs.iter().map(|s| seg_size(sh, *s, false)).sum::<f32>()) * k;
        let content_h = (lay.heading_h + rsegs.iter().map(|s| seg_size(sh, *s, true)).sum::<f32>()) * k;
        let ox = lay.margins[0] + if lay.settings.center_h { ((aw - content_w) / 2.0).max(0.0) } else { 0.0 };
        let oy = lay.margins[2] + if lay.settings.center_v { ((ah - content_h) / 2.0).max(0.0) } else { 0.0 };
        let mut y = oy + lay.heading_h * k;
        let mut body: Option<Block> = None;
        for (rsi, rs) in rsegs.iter().enumerate() {
            let mut x = ox + lay.heading_w * k;
            for (csi, cs) in csegs.iter().enumerate() {
                let b = make_block(wb, lay.sheet, sh, *rs, *cs, (x, y), lay);
                draw_block(pg, &b, lay.settings.gridlines, &mut cf);
                draw_block_links(pg, &b, i, &mut links.pending);
                links.blocks.push(PrintedBlock { page: i, sheet: lay.sheet, rows: *rs, cols: *cs, x, y, k });
                if lay.settings.headings {
                    draw_headings(pg, &b, rsi == 0, csi == 0, (ox, oy), (lay.heading_w * k, lay.heading_h * k));
                }
                x += seg_size(sh, *cs, false) * k;
                if rsi + 1 == rsegs.len() && csi + 1 == csegs.len() {
                    body = Some(b);
                }
            }
            y += seg_size(sh, *rs, true) * k;
        }
        if let Some(b) = &body {
            draw_objects(pg, wb, lay.sheet, sh, b, &mut self.pics);
        }
        if lay.settings.headings {
            let fill = [0xF2, 0xF2, 0xF2];
            pg.fill_rect(ox, oy, lay.heading_w * k, lay.heading_h * k, fill);
            pg.rect_stroke(ox, oy, lay.heading_w * k, lay.heading_h * k, 0.3, [0xA0, 0xA0, 0xA0]);
        }
        let cx = HfContext {
            page: page.number,
            pages: self.all_pages,
            sheet: sh.name.clone(),
            file: self.file.clone(),
            path: self.path.clone(),
            date: self.date.clone(),
            time: self.time.clone(),
        };
        draw_header_footer(pg, lay, lay.settings.hf_page(page.index == 0, page.number), &cx);
        if let Some(cf) = cf {
            self.looks.insert(lay.sheet, cf);
        }
    }
}

/// Links to other cells found while drawing, and where each block of cells went: the page a link
/// leads to may come later.
#[derive(Default)]
struct Links {
    pending: Vec<super::draw::PendingPdfLink>,
    blocks: Vec<PrintedBlock>,
}
