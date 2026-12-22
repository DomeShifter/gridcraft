//! Splitting text to columns without losing anything (StarSheets card 414): what each cell becomes,
//! which cells stay as they are, and what stands in the way. The host asks with it before it
//! splits, and `data.textToColumns` with `overwrite` splits by it.

use gridcraft_core::{CellRef, MAX_COLS, RangeRef, Value};
use gridcraft_model::Sheet;

use super::tools::split_delimited;
use crate::cmd::format::Lost;

/// Why a split with `overwrite: false` is refused.
pub const SPLIT_OVERWRITES: &str = "Splitting would write over cells that hold something.";
/// Why a split into merged cells is refused.
pub const SPLIT_MERGED: &str = "There are merged cells where the pieces would go. Unmerge them first.";
/// Why a split past the last column is refused.
pub const SPLIT_NO_ROOM: &str = "There aren't enough columns to the right for all the pieces.";

/// What splitting the first column of a range does.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct SplitPlan {
    /// Each piece and its cell.
    pub pieces: Vec<(CellRef, String)>,
    /// Cells that are split.
    pub split: usize,
    /// Cells left as they are because a formula (or Python code) makes what they show.
    pub formulas: usize,
    /// Cells to the right that hold something and would be written over.
    pub filled: usize,
    /// Exactly what those cells hold (`Lost`); empty when there are none.
    pub lost: String,
    /// Why the split can't be done at all.
    pub blocked: Option<&'static str>,
}

/// What splitting the first column of `r` at any of `delims` does. Only typed text that holds a
/// delimiter is split: numbers, dates and text in one piece are not read again, so they can't change.
/// Quotation marks are part of the text and stay.
pub fn split_plan(sh: &Sheet, r: RangeRef, delims: &[char], consecutive: bool) -> SplitPlan {
    split_plan_quoted(sh, r, delims, consecutive, '\0')
}

/// [`split_plan`] where what stands between two `quote`s is one piece, without them.
pub(super) fn split_plan_quoted(sh: &Sheet, r: RangeRef, delims: &[char], consecutive: bool, quote: char) -> SplitPlan {
    let mut plan = SplitPlan::default();
    let mut lost = Lost::default();
    let col = RangeRef::new(r.start, CellRef::new(r.end.row, r.start.col));
    plan.formulas = sh.spill.range(col.start..=col.end).filter(|(c, _)| col.contains(**c) && !sh.cell(**c).is_some_and(|x| x.has_content())).count();
    for (at, cell) in sh.cells.iter_range(col) {
        if cell.formula.is_some() || cell.py.is_some() {
            plan.formulas += 1;
            continue;
        }
        let Value::Text(text) = &cell.value else { continue };
        if sh.cell_pictures.contains_key(&at) {
            continue;
        }
        let pieces = split_delimited(text, delims, consecutive, quote);
        if pieces.len() < 2 && pieces.first().is_none_or(|p| **p == **text) {
            continue;
        }
        plan.split += 1;
        for (j, piece) in pieces.into_iter().enumerate() {
            let c = CellRef::new(at.row, at.col.saturating_add(j as u32));
            if c.col >= MAX_COLS {
                plan.blocked = Some(SPLIT_NO_ROOM);
                break;
            }
            if c != at {
                if sh.merge_at(c).is_some_and(|m| !m.is_single()) {
                    plan.blocked.get_or_insert(SPLIT_MERGED);
                }
                if holds(sh, c) {
                    plan.filled += 1;
                    lost.content(sh, c);
                }
            }
            plan.pieces.push((c, piece));
        }
    }
    plan.lost = lost.sum();
    plan
}

/// Whether writing to `c` would replace something: content, a picture or a spilled value.
pub(super) fn holds(sh: &Sheet, c: CellRef) -> bool {
    sh.cell(c).is_some_and(|x| x.has_content()) || sh.cell_pictures.contains_key(&c) || sh.spill.get(&c).is_some_and(|v| *v != Value::Empty)
}

/// Whether a piece is stored as the text it is, because typing it would change what it says: a
/// leading zero, plus sign or apostrophe goes, digits past the fifteenth become zeros, 1E10 is
/// written out, and something like a formula would be worked out.
pub(super) fn stays_text(piece: &str) -> bool {
    if piece.starts_with('\'') || crate::cmd::edit::is_formula_input(piece) {
        return true;
    }
    let p = piece.trim();
    // A number behind its sign, bracket and currency. Dates and times hold other signs.
    let body = p.trim_start_matches(|c: char| "+-($£€¥ ".contains(c));
    if !body.starts_with(|c: char| c.is_ascii_digit() || c == '.' || c == ',') {
        return false;
    }
    let exponent = body.contains(['e', 'E']);
    let marks = if exponent { ".,'%) \u{a0}\u{202f}eE+-" } else { ".,'%) \u{a0}\u{202f}" };
    if !body.chars().all(|c| c.is_ascii_digit() || marks.contains(c)) {
        return false;
    }
    let digits: String = body.chars().filter(char::is_ascii_digit).collect();
    // 00.50, but not 0.50, and not 01.02.2020, which is a date.
    let zero = body.starts_with('0') && body[1..].starts_with(|c: char| c.is_ascii_digit()) && body.matches('.').count() < 2;
    exponent || p.contains('+') || zero || digits.trim_start_matches('0').len() > 15
}
