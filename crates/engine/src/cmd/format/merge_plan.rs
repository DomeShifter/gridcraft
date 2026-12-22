//! What a merge keeps and what it would drop (StarSheets card 413). The host asks with it before
//! it merges, and the merge commands refuse by it, so there is one rule for both.

use std::collections::BTreeSet;

use gridcraft_core::{CellRef, RangeRef, Value};
use gridcraft_model::Sheet;

/// Why `home.merge…` with `overwrite: false` is refused.
pub const MERGE_LOSES: &str = "Merging these cells would lose what some of them hold.";
/// Why merging ranges that share cells is refused.
pub const MERGE_OVERLAP: &str = "The selected ranges overlap, so they can't be merged. Select ranges that don't share cells.";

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
    /// Exactly what would be lost or hidden ([`Lost`]); empty when nothing would.
    pub lost: String,
    /// Why the ranges can't be merged at all.
    pub blocked: Option<&'static str>,
}

/// Sums up what a command would lose (which cells, and what they hold) in a few characters, so a
/// yes can say what it was a yes to: the same in a tab and on the server. A formula counts by its
/// text, as its value may be worked out again meanwhile.
#[derive(Default)]
pub(crate) struct Lost {
    cells: usize,
    hash: u64,
}

impl Lost {
    fn add(&mut self, c: CellRef, held: &str) {
        self.cells += 1;
        // FNV-1a: std's hasher may differ between Rust versions, and `usize` between wasm and the server.
        for b in format!("{},{}:{held};", c.row, c.col).bytes() {
            self.hash = (self.hash ^ u64::from(b)).wrapping_mul(0x0100_0000_01b3);
        }
    }

    pub(crate) fn content(&mut self, sh: &Sheet, c: CellRef) {
        let held = match sh.cell(c).filter(|x| x.has_content()) {
            Some(x) if x.py.is_some() => format!("{:?}", x.py),
            Some(x) => x.formula.as_ref().map_or_else(|| format!("{:?}", x.value), |f| format!("={}", f.text)),
            None => "picture or spilled".into(),
        };
        self.add(c, &held);
    }

    pub(crate) fn sum(&self) -> String {
        if self.cells == 0 { String::new() } else { format!("{}-{:016x}", self.cells, self.hash) }
    }
}

/// Whether a command may lose `lost`: nothing is lost, or the person said yes to losing
/// (`overwrite`), and to exactly this if the command says what the yes was about (`agreed`).
pub(crate) fn agreed(p: &serde_json::Value, overwrite: bool, lost: &str) -> bool {
    lost.is_empty() || overwrite && crate::cmd::str_param(p, "agreed").is_none_or(|a| a == lost)
}

/// The parameters for a step of a macro or script, which nobody is asked about while it runs: a
/// merge or split that doesn't say `overwrite` gets `yes`, so it keeps and refuses by the same
/// plans as the menu's. A recorded yes was about what the cells held that day, so it doesn't count.
pub(crate) fn step_params(id: &str, p: &mut serde_json::Value, yes: bool) {
    let loses = matches!(id, "home.mergeCells" | "home.mergeCenter" | "home.mergeAcross" | "home.mergeDown" | "data.textToColumns");
    if !loses {
        return;
    }
    if p.is_null() {
        *p = serde_json::json!({});
    }
    let Some(o) = p.as_object_mut() else { return };
    // Moves run before the plan is made and could write over a filled cell; the plan moves the
    // value that is kept itself.
    o.remove("moves");
    // A split step from before `overwrite` keeps the pieces between quotation marks whole.
    if id == "data.textToColumns" && !o.contains_key("overwrite") && !o.contains_key("textQualifier") {
        o.insert("textQualifier".into(), "\"".into());
    }
    if o.remove("agreed").is_some() {
        o.remove("overwrite");
    }
    if o.get("overwrite").is_none_or(|v| !v.is_boolean()) {
        o.insert("overwrite".into(), yes.into());
    }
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

/// Whether any two of `ranges` share a cell.
pub(super) fn overlap(ranges: &[RangeRef]) -> bool {
    ranges.iter().enumerate().any(|(i, r)| ranges[..i].iter().any(|o| o.intersects(r)))
}

/// What merging `ranges` does to what they hold; `how` is "cells", "center", "across" or "down".
/// Each block keeps its first value, row by row, wherever it stands, and that value's comment.
pub fn merge_plan(sh: &Sheet, ranges: &[RangeRef], how: &str) -> MergePlan {
    let mut plan = MergePlan::default();
    // Each block is planned on the sheet as it is, so no block may touch another's cells.
    if overlap(ranges) {
        plan.blocked = Some(MERGE_OVERLAP);
        return plan;
    }
    let mut lost = Lost::default();
    for b in ranges.iter().flat_map(|r| blocks(sh, *r, how)).filter(|b| !b.is_single()) {
        let values = filled(sh, b);
        let comments: Vec<CellRef> = commented(sh, b).collect();
        let first = values.first().copied();
        if let Some(from) = first.filter(|c| *c != b.start) {
            plan.moves.push((from, b.start));
        }
        let others: Vec<CellRef> = values.iter().copied().skip(1).chain(spilled(sh, b).filter(|c| !values.contains(c))).collect();
        plan.loses_values |= !others.is_empty();
        others.iter().for_each(|c| lost.content(sh, *c));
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
        for c in comments.iter().filter(|c| Some(**c) != kept) {
            plan.hides_comments = true;
            let said = sh.comments.get(c).map(|x| (&x.author, &x.text, &x.replies));
            lost.add(*c, &format!("comment {said:?}"));
        }
    }
    plan.lost = lost.sum();
    plan
}
