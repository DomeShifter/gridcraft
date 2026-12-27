//! Printing: Page Setup, pagination and PDF output (File › Print, File › Export › PDF).
//!
//! Sheets are paginated like Excel: the print area (or the used range plus drawing objects) is
//! split into bands of rows and columns that fit the printable area at the page scale, honouring
//! manual breaks, repeated title rows/columns, headings, Fit To and centring, and the pages follow
//! the sheet's page order ("down, then over" by default, or "over, then down"). Each page is
//! drawn into a PDF with `gridcraft-pdf`: fills, gridlines, borders, formatted text (fonts mapped
//! to the host's own fonts, put into the file, or to the standard 14 PDF fonts), merged cells, wrapping, overflow into empty neighbours,
//! conditional formats, table styles, charts, images, shapes and sparklines. Headers and footers
//! support `&L`/`&C`/`&R` sections and the `&P &N &D &T &A &F &Z` codes.

use gridcraft_core::{CellRef, MAX_COLS, MAX_ROWS, RangeRef, Value};
#[cfg(test)]
use gridcraft_model::{Alignment, Image, SheetViewMode};
use gridcraft_model::{
    Anchor, BorderLine, BorderStyle, Borders, Color, HAlign, Orientation, PageOrder, PatternType, PrintSettings, ShapeKind, Sheet, Style, StyleId,
    StyleTable, Underline, VAlign, Visibility, Workbook,
};
use gridcraft_pdf::{Font, Page, PdfDoc, Point, Rect, Rgb};
use serde_json::{Value as Json, json};

use super::{CommandSpec, Result, Session, bad, bool_param, cmd, edit, f64_param, has_doc, split_sheet, str_param, target_sheet, u32_param};

mod draw;
mod fonts;
#[cfg(test)]
mod fonts_tests;
mod header_footer;
mod job;
mod layout;
mod objects;
mod setup;
mod text;

pub use fonts::{PrintFonts, WantedFont};
/// The drawing a printed page is made of, for a preview.
pub use gridcraft_pdf as pdf;
pub use header_footer::{
    HF_FIELDS, HfContext, HfSection, codes_to_fields, expand_header_footer, fields_to_codes, hf_date_time, join_header_footer, split_header_footer,
};
pub use job::PrintJob;

/// Decoded pictures (bytes, width, height) keyed by (sheet, picture); `None` = undecodable.
type PicCache = std::collections::HashMap<(usize, usize), Option<(Vec<u8>, u32, u32)>>;

#[cfg(test)]
use layout::bands;
pub(crate) use layout::split_bands;
pub use layout::{PrintDefaults, PrintOptions, SheetLayout, layout_sheet, layouts, paper_size, print_range};
pub use setup::SetupChanges;
#[cfg(test)]
use text::{center_across_width, wrap_lines};

pub fn specs() -> Vec<CommandSpec> {
    vec![
        cmd!(
            noundo "file.exportPdf",
            "Export as PDF",
            ["File", "Export"],
            None,
            "{path?, sheets?: active|all, range?: \"A1:F40\" (active sheet), fitToPage?: bool} → {pages, cut: bool (more pages than one print can have were left out), lettersLeftOut: how many different letters (Chinese, rare signs) it had no room for, bytes, path or base64 (when no path)}. Honours each sheet's Page Setup. Also takes pages?: \"1-3, 5\" and the settings of pageLayout.pageSetup (paper, orientation, margins, scale, fitWidth, fitHeight, gridlines, headings, titleRows, printArea…): they hold for this print only and are not written into the file.",
            has_doc,
            export_pdf
        ),
        cmd!(
            noundo "file.print",
            "Print…",
            ["File"],
            Some("Cmd+P"),
            "{path?, sheets?: active|all, range?, fitToPage?: bool} → {pages, cut: bool (more pages than one print can have were left out), lettersLeftOut: how many different letters (Chinese, rare signs) it had no room for, bytes, base64} — the PDF the UI hands to the system print dialog. Also takes pages?: \"1-3, 5\" and the settings of pageLayout.pageSetup (paper, orientation, margins, scale, fitWidth, fitHeight, gridlines, headings, titleRows, printArea…): they hold for this print only and are not written into the file.",
            has_doc,
            print
        ),
        cmd!(
            query "file.printPreview",
            "Print Preview",
            ["File"],
            None,
            "{page? (1-based, among the pages printed), sheets?: active|all, range?, fitToPage?, …the choices of file.print} → {pages, allPages (before `pages` chose some), cut: bool (more pages than one print can have were left out), lettersLeftOut: how many different letters (Chinese, rare signs) it had no room for, pageList: [{page, sheet, range, rows, columns, scale, paper, orientation, pageOrder, width, height}]} in print order",
            has_doc,
            print_preview
        ),
        cmd!(
            "pageLayout.pageSetup",
            "Page Setup…",
            ["Page Layout", "Page Setup"],
            None,
            "{sheet?, orientation?: portrait|landscape, paper?: Letter|Legal|A4|A3|A5|A6|Tabloid|Executive|Ledger|B4|B5|B6|B4 (ISO)|B5 (ISO)|B6 (ISO)|Japanese Postcard|Japanese Double Postcard|Japanese Envelope #3|Japanese Envelope #4|Japanese Envelope Kaku #2|Japanese Envelope Kaku #3 (B4/B5/B6 are the JIS sizes), margins?: {left,right,top,bottom,header,footer} (inches; also accepted as top-level keys), scale?: 10..400, fitWidth?, fitHeight? (pages; 0 = automatic), fitToPage?: bool, centerH?, centerV?, gridlines?, headings?, header?: \"&L&A&RPage &P of &N\", footer?, printArea?: \"A1:F50\" (\"\" clears), titleRows?: \"1:2\", titleCols?: \"A:A\", rowBreaks?: [46, 91], colBreaks?: [\"K\"], pageOrder?: downThenOver|overThenDown} → the sheet's print settings",
            has_doc,
            page_setup
        ),
    ]
}

/// Sheet geometry is in pixels at 96 dpi; PDF units are points.
pub(crate) const PX_TO_PT: f32 = 0.75;
/// Most pages one export produces.
pub const MAX_PAGES: usize = 2000;

// ---------------------------------------------------------------- commands

/// The PDF, and what is said of it: its number of pages, and what was left out.
fn build_pdf(s: &Session, p: &Json, cmd: &str) -> Result<(Vec<u8>, Json)> {
    let mut job = PrintJob::from_params(s, p, cmd)?;
    let (bytes, pages) = job.pdf(&s.doc()?.wb);
    let said = json!({"pages": pages, "cut": job.leaves_out(), "lettersLeftOut": job.letters_left_out(), "bytes": bytes.len()});
    Ok((bytes, said))
}

pub(crate) fn export_pdf(s: &mut Session, p: &Json) -> Result<Json> {
    let (bytes, mut out) = build_pdf(s, p, "file.exportPdf")?;
    match str_param(p, "path").filter(|x| !x.is_empty()) {
        Some(path) => {
            crate::io::write_file(path, &bytes)?;
            out["path"] = json!(path);
        }
        None => out["base64"] = json!(crate::io::base64_encode(&bytes)),
    }
    Ok(out)
}

fn print(s: &mut Session, p: &Json) -> Result<Json> {
    let (bytes, mut out) = build_pdf(s, p, "file.print")?;
    out["base64"] = json!(crate::io::base64_encode(&bytes));
    if let Some(path) = str_param(p, "path").filter(|x| !x.is_empty()) {
        crate::io::write_file(path, &bytes)?;
        out["path"] = json!(path);
    }
    Ok(out)
}

fn print_preview(s: &mut Session, p: &Json) -> Result<Json> {
    const CMD: &str = "file.printPreview";
    let job = PrintJob::from_params(s, p, CMD)?;
    let wb = &s.doc()?.wb;
    let n = job.page_count();
    if let Some(page) = u32_param(p, "page") {
        let one = (page as usize).checked_sub(1).and_then(|i| job.page_info(wb, i));
        let one = one.ok_or_else(|| bad(CMD, format!("there are only {n} pages")))?;
        return Ok(json!({"pages": n, "allPages": job.all_pages(), "cut": job.is_cut(), "page": one}));
    }
    let list: Vec<Json> = (0..n).filter_map(|i| job.page_info(wb, i)).collect();
    Ok(json!({"pages": n, "allPages": job.all_pages(), "cut": job.is_cut(), "pageList": list}))
}

fn page_setup(s: &mut Session, p: &Json) -> Result<Json> {
    let si = target_sheet(s, p)?;
    let changes = SetupChanges::from_params(p, "pageLayout.pageSetup")?;
    edit(s, |cx| {
        changes.apply(&mut cx.sheet_mut(si)?.print);
        Ok(())
    })?;
    let pr = s.doc()?.wb.sheet(si).map(|sh| sh.print.clone()).unwrap_or_default();
    Ok(serde_json::to_value(&pr).unwrap_or(Json::Null))
}

#[cfg(test)]
mod choices_tests;
#[cfg(test)]
mod job_tests;
#[cfg(test)]
mod tests;
