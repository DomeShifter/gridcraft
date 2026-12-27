//! Column widths for a text file (.csv, .tsv), which has none of its own.
use gridcraft_core::Value;
use gridcraft_core::parse::LocaleScope;
use gridcraft_model::{Sheet, Workbook};

use crate::cmd::format::wrap_text_width;

/// Words make a column at most this wide; longer text is cut or runs on, as in any column.
const WORDS_MAX: f32 = 300.0;
/// The space a cell keeps free on both sides, and a little for rounding.
const ROOM: f32 = 8.0;
/// General shows at most this many characters, fewer when the column is narrow.
const GENERAL_CHARS: f32 = 11.0;

/// Makes every column of the first sheet wide enough for what stands in it, and none narrower than the default. A date
/// or a number that doesn't fit shows as `####`, which nobody would have asked for.
///
/// Part of reading: no edit, nothing to undo, and never in the bytes written. It depends on the file alone (not on the
/// fonts or the region of whoever reads it), so a server and a page get the same widths.
pub(super) fn fit(wb: &mut Workbook) {
    let _scope = LocaleScope::text_file();
    let Some(sheet) = wb.sheet(0) else { return };
    let default = sheet.default_col_width;
    let wide = widths(wb, sheet, default);
    let Some(sheet) = wb.sheet_mut(0) else { return };
    for (col, width) in (0u32..).zip(wide).filter(|(_, w)| *w > default) {
        sheet.cols.insert(col, gridcraft_model::features::LineInfo { size: Some(width.ceil()), ..gridcraft_model::features::LineInfo::default() });
    }
}

/// The width each column needs, at least `least`. Most cells are done with after a look at their length.
fn widths(wb: &Workbook, sheet: &Sheet, least: f32) -> Vec<f32> {
    let mut wide: Vec<f32> = vec![];
    for (at, cell) in sheet.cells.iter() {
        let col = at.col as usize;
        if wide.len() <= col {
            wide.resize(col + 1, least);
        }
        let Some(widest) = wide.get_mut(col) else { continue };
        let style = wb.styles.get(cell.style);
        let (size, bold) = (style.font.size, style.font.bold);
        // No character is wider than this, but for a few ligatures.
        let em = size * 96.0 / 72.0;
        let need = |text: &str| wrap_text_width(text, size, bold) + ROOM;
        match &cell.value {
            Value::Empty => {}
            Value::Text(text) => {
                if *widest < WORDS_MAX && text.len() as f32 * em + ROOM > *widest {
                    let longest = text.lines().map(need).fold(0.0, f32::max);
                    *widest = widest.max(longest.min(WORDS_MAX));
                }
            }
            Value::Number(_) if style.num_fmt.as_str() == "General" && GENERAL_CHARS * em + ROOM <= *widest => {}
            value => *widest = widest.max(need(&crate::display::value_text_as(wb, value, style.num_fmt.as_str()))),
        }
    }
    wide
}
