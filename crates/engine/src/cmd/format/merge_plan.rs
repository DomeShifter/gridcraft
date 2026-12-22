//! What a merge keeps and what it would drop (StarSheets card 413). The host asks with it before
//! it merges, and the merge commands refuse by it, so there is one rule for both.

use std::collections::BTreeSet;

use gridcraft_core::{CellRef, RangeRef, Value};
use gridcraft_model::Sheet;

/// Why `home.merge…` with `overwrite: false` is refused.
pub const MERGE_LOSES: &str = "Merging these cells would lose what some of them hold.";

/// What merging some ranges moves, and what it would lose.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct MergePlan {
    /// The kept value of a block that isn't in its top-left cell yet: from, to.
    pub moves: Vec<(CellRef, CellRef)>,
    /// The only comment of a block with no values, when it isn't on the top-left cell: from, to.
    pub comment_moves: Vec<(CellRef, CellRef)>,
    /// Some block has more than one value (or shows values a formula spilled into it).
    pub loses_values: bool,
    /// Some block has a comment that would end up out of sight, under the merged cell.
    pub hides_comments: bool,
}

impl MergePlan {
    /// Whether to ask before merging.
    pub fn loses(&self) -> bool {
        self.loses_values || self.hides_comments
    }
}

/// The cells of `b` that hold something: a value, a formula, Python code or a picture.
fn filled(sh: &Sheet, b: RangeRef) -> BTreeSet<CellRef> {
    let cells = sh.cells.iter_range(b).filter(|(_, cell)| cell.has_content()).map(|(c, _)| c);
    cells.chain(sh.cell_pictures.range(b.start..=b.end).map(|(c, _)| *c).filter(|c| b.contains(*c))).collect()
}

/// The cells of `b` with a comment or note.
fn commented(sh: &Sheet, b: RangeRef) -> impl Iterator<Item = CellRef> + '_ {
    sh.comments.range(b.start..=b.end).map(|(c, _)| *c).filter(move |c| b.contains(*c))
}

/// The cells of `b` showing a value a formula elsewhere spilled there.
fn spilled(sh: &Sheet, b: RangeRef) -> impl Iterator<Item = CellRef> + '_ {
    sh.spill.range(b.start..=b.end).filter(move |(c, v)| b.contains(**c) && **v != Value::Empty).map(|(c, _)| *c)
}

/// The blocks merging `r` makes, leaving out those with nothing in them (a whole column merged
/// across is a million rows).
fn blocks(sh: &Sheet, r: RangeRef, how: &str) -> Vec<RangeRef> {
    let held = || filled(sh, r).into_iter().chain(commented(sh, r)).chain(spilled(sh, r));
    match how {
        "across" => {
            let rows: BTreeSet<u32> = held().map(|c| c.row).collect();
            rows.into_iter().map(|row| RangeRef::new(CellRef::new(row, r.start.col), CellRef::new(row, r.end.col))).collect()
        }
        "down" => {
            let cols: BTreeSet<u32> = held().map(|c| c.col).collect();
            cols.into_iter().map(|col| RangeRef::new(CellRef::new(r.start.row, col), CellRef::new(r.end.row, col))).collect()
        }
        _ => vec![r],
    }
}

/// What merging `ranges` does to what they hold; `how` is "cells", "center", "across" or "down".
/// Each block keeps its first value, row by row, wherever it stands, and that value's comment.
pub fn merge_plan(sh: &Sheet, ranges: &[RangeRef], how: &str) -> MergePlan {
    let mut plan = MergePlan::default();
    for b in ranges.iter().flat_map(|r| blocks(sh, *r, how)).filter(|b| !b.is_single()) {
        let values = filled(sh, b);
        let comments: Vec<CellRef> = commented(sh, b).collect();
        let first = values.first().copied();
        if let Some(from) = first.filter(|c| *c != b.start) {
            plan.moves.push((from, b.start));
        }
        plan.loses_values |= values.len() > 1 || spilled(sh, b).any(|c| !values.contains(&c));
        // The one comment that stays in sight: the top-left cell's own, else the one that comes
        // along with the kept value, else (no values at all) the first.
        let kept = if comments.contains(&b.start) {
            Some(b.start)
        } else if first.is_some() {
            first.filter(|c| comments.contains(c))
        } else {
            comments.first().copied()
        };
        if first.is_none()
            && let Some(from) = kept.filter(|c| *c != b.start)
        {
            plan.comment_moves.push((from, b.start));
        }
        plan.hides_comments |= comments.iter().any(|c| Some(*c) != kept);
    }
    plan
}
