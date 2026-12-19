//! Card 328 slice 2b-1: a random comparison of the cell store against a plain reference (a
//! sorted map from (row, column) to cell), over every store function, before the store changes
//! how it keeps formatting-only cells. Every step of a long random run is applied to both, and
//! after every step the two must agree on: every cell (get, has), the stored count, iteration
//! (all cells, a range, one row; the ORDER too), the used range, the Ctrl+arrow run, the JSON the
//! store writes (against a writer of the same shape done by hand here), the JSON read back, the
//! difference and equality against earlier snapshots, and that those snapshots never change.
//! Mostly formatting-only cells in long same-style stretches (the slow sheet), cut across by
//! edits, by clears and by the four shifts at band and grid edges.
//!
//! Only the public API is used, so the whole file passes unchanged on any store with that API.

use std::collections::BTreeMap;

use gridcraft_core::{CellRef, MAX_COLS, MAX_ROWS, RangeRef, Value};

use crate::cell::Cell;
use crate::store::CellStore;
use crate::style::StyleId;

type Pos = (u32, u32);

fn at(p: Pos) -> CellRef {
    CellRef::new(p.0, p.1)
}

/// The plain store: one map, `set` keeps no blank cell, everything else is a loop.
#[derive(Clone, Default, PartialEq, Debug)]
struct Reference(BTreeMap<Pos, Cell>);

/// `v + delta` when it lies in `0..limit`.
fn moved(v: u32, delta: i64, limit: u32) -> Option<u32> {
    let to = i64::from(v) + delta;
    (0..i64::from(limit)).contains(&to).then_some(to as u32)
}

impl Reference {
    fn set(&mut self, p: Pos, cell: Cell) {
        if cell.is_blank() {
            self.0.remove(&p);
        } else {
            self.0.insert(p, cell);
        }
    }
    fn take(&mut self, inside: impl Fn(Pos) -> bool) -> Vec<(Pos, Cell)> {
        let keys: Vec<Pos> = self.0.keys().copied().filter(|p| inside(*p)).collect();
        keys.into_iter().filter_map(|k| self.0.remove(&k).map(|c| (k, c))).collect()
    }
    fn put(&mut self, cells: Vec<(Pos, Cell)>, to: impl Fn(Pos) -> Option<Pos>) {
        for (p, cell) in cells {
            if let Some(p) = to(p) {
                self.set(p, cell);
            }
        }
    }
    fn shift_rows(&mut self, from: u32, d: i64) {
        let cells = self.take(|p| p.0 >= from);
        self.put(cells, |p| Some((moved(p.0, d, MAX_ROWS)?, p.1)));
    }
    fn shift_cols(&mut self, from: u32, d: i64) {
        let cells = self.take(|p| p.1 >= from);
        self.put(cells, |p| Some((p.0, moved(p.1, d, MAX_COLS)?)));
    }
    fn shift_cols_in_rows(&mut self, r0: u32, r1: u32, from: u32, d: i64) {
        // Up to the last column of the grid: a cell beyond it stays where it is (as the old per-cell shifts left it).
        let cells = self.take(|p| (r0..=r1).contains(&p.0) && (from..MAX_COLS).contains(&p.1));
        self.put(cells, |p| Some((p.0, moved(p.1, d, MAX_COLS)?)));
    }
    fn shift_rows_in_cols(&mut self, c0: u32, c1: u32, from: u32, d: i64) {
        let cells = self.take(|p| (c0..=c1).contains(&p.1) && (from..MAX_ROWS).contains(&p.0));
        self.put(cells, |p| Some((moved(p.0, d, MAX_ROWS)?, p.1)));
    }
    fn in_range(p: Pos, a: Pos, b: Pos) -> bool {
        (a.0..=b.0).contains(&p.0) && (a.1..=b.1).contains(&p.1)
    }
    fn range(&self, a: Pos, b: Pos) -> Vec<(Pos, Cell)> {
        self.0.iter().filter(|(p, _)| Self::in_range(**p, a, b)).map(|(p, c)| (*p, c.clone())).collect()
    }
    fn used_range(&self) -> Option<RangeRef> {
        let rows = self.0.keys().map(|p| p.0);
        let cols = self.0.keys().map(|p| p.1);
        Some(RangeRef::new(CellRef::new(rows.clone().min()?, cols.clone().min()?), CellRef::new(rows.max()?, cols.max()?)))
    }
    fn run(&self, from: Pos, cap: u32) -> Option<u32> {
        let (mut last, mut r) = (None, from.0);
        while r <= cap && self.0.get(&(r, from.1)).is_some_and(|c| !c.value.is_empty()) {
            last = Some(r);
            r += 1;
        }
        last
    }
    /// The JSON the store writes: bands of 64 rows, each with its rows and their cells, keys in
    /// numeric order, then the count. Written by hand so the shape is pinned independently.
    fn json(&self) -> String {
        let mut out = String::from("{\"bands\":{");
        let mut first_band = true;
        let mut i = 0;
        let cells: Vec<(&Pos, &Cell)> = self.0.iter().collect();
        while i < cells.len() {
            let band = cells[i].0.0 / 64;
            out += &format!("{}\"{band}\":{{\"rows\":{{", if first_band { "" } else { "," });
            first_band = false;
            let mut first_row = true;
            while i < cells.len() && cells[i].0.0 / 64 == band {
                let row = cells[i].0.0;
                out += &format!("{}\"{row}\":{{", if first_row { "" } else { "," });
                first_row = false;
                let mut first_cell = true;
                while i < cells.len() && cells[i].0.0 == row {
                    let json = serde_json::to_string(cells[i].1).unwrap();
                    out += &format!("{}\"{}\":{json}", if first_cell { "" } else { "," }, cells[i].0.1);
                    first_cell = false;
                    i += 1;
                }
                out += "}";
            }
            out += "}}";
        }
        out + &format!("}},\"len\":{}}}", self.0.len())
    }
    /// Positions that differ between two references: on one side only, or not equal.
    fn diff(&self, other: &Reference) -> Vec<Pos> {
        let mut out: Vec<Pos> = self.0.iter().filter(|(p, c)| other.0.get(*p) != Some(*c)).map(|(p, _)| *p).collect();
        out.extend(other.0.keys().filter(|p| !self.0.contains_key(*p)).copied());
        out.sort_unstable();
        out
    }
}

struct Lcg(u64);
impl Lcg {
    fn below(&mut self, n: u64) -> u64 {
        self.0 = self.0.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
        (self.0 >> 33) % n.max(1)
    }
    fn pick<T: Copy>(&mut self, xs: &[T]) -> T {
        xs[self.below(xs.len() as u64) as usize]
    }
}

const ROWS: [u32; 14] = [0, 1, 2, 62, 63, 64, 65, 66, 127, 128, 129, 200, MAX_ROWS - 2, MAX_ROWS - 1];
const COLS: [u32; 12] = [0, 1, 2, 3, 8, 9, 40, 63, 64, 65, MAX_COLS - 2, MAX_COLS - 1];
const DELTAS: [i64; 17] = [0, 1, -1, 2, -2, 3, -3, 63, -63, 64, -64, 65, 100, -100, 1000, MAX_ROWS as i64, -(MAX_COLS as i64)];

fn row(rng: &mut Lcg) -> u32 {
    if rng.below(2) == 0 { rng.pick(&ROWS) } else { rng.below(300) as u32 }
}
fn col(rng: &mut Lcg) -> u32 {
    if rng.below(2) == 0 { rng.pick(&COLS) } else { rng.below(70) as u32 }
}
/// A stored position most of the time (so edits and shifts cut through the runs), else any.
fn pos(rng: &mut Lcg, r: &Reference) -> Pos {
    if !r.0.is_empty() && rng.below(10) < 7 {
        let n = rng.below(r.0.len() as u64) as usize;
        return *r.0.keys().nth(n).unwrap();
    }
    (row(rng), col(rng))
}

/// A change made in place (`get_mut`) to a stored cell.
fn edit(kind: u64, v: u64, c: &mut Cell) {
    match kind {
        0 => c.style = StyleId(v as u32),
        1 => c.value = Value::Number(v as f64),
        2 => c.clear_content(),
        _ => *c = Cell::default(),
    }
}

fn dump(s: &CellStore) -> Vec<(Pos, Cell)> {
    s.iter().map(|(p, c)| ((p.row, p.col), c.clone())).collect()
}

/// Every function of the store, one by one, against the reference. Returns how many comparisons ran.
fn same(rng: &mut Lcg, s: &CellStore, r: &Reference, snaps: &[(CellStore, Reference)], what: &str) -> usize {
    let mut n = 0;
    assert_eq!(s.len(), r.0.len(), "{what}: len");
    assert_eq!(s.is_empty(), r.0.is_empty(), "{what}: is_empty");
    let want: Vec<(Pos, Cell)> = r.0.iter().map(|(p, c)| (*p, c.clone())).collect();
    assert_eq!(dump(s), want, "{what}: iter (cells and order)");
    assert_eq!(s.used_range(), r.used_range(), "{what}: used_range");
    for (p, c) in &r.0 {
        assert_eq!(s.get(at(*p)), Some(c), "{what}: get {p:?}");
        assert_eq!(s.has(at(*p)), c.has_content(), "{what}: has {p:?}");
        n += 1;
    }
    for _ in 0..12 {
        let p = pos(rng, r);
        assert_eq!(s.get(at(p)), r.0.get(&p), "{what}: get {p:?}");
        let (a, b) = ((row(rng).min(p.0), col(rng).min(p.1)), (p.0.max(row(rng)), p.1.max(col(rng))));
        let got: Vec<(Pos, Cell)> = s.iter_range(RangeRef::new(at(a), at(b))).map(|(q, c)| ((q.row, q.col), c.clone())).collect();
        assert_eq!(got, r.range(a, b), "{what}: iter_range {a:?}..{b:?}");
        let cols = (col(rng).min(p.1), p.1.max(col(rng)));
        let got: Vec<(u32, Cell)> = s.row(p.0, cols.0, cols.1).map(|(c, x)| (c, x.clone())).collect();
        let want: Vec<(u32, Cell)> = r.range((p.0, cols.0), (p.0, cols.1)).into_iter().map(|(q, c)| (q.1, c)).collect();
        assert_eq!(got, want, "{what}: row {} {cols:?}", p.0);
        let cap = (p.0 + rng.below(200) as u32).min(MAX_ROWS);
        assert_eq!(s.contiguous_value_run(at(p), cap), r.run(p, cap), "{what}: contiguous_value_run {p:?} cap {cap}");
        n += 4;
    }
    let json = serde_json::to_string(s).unwrap();
    assert_eq!(json, r.json(), "{what}: JSON bytes");
    let back: CellStore = serde_json::from_str(&json).unwrap();
    assert_eq!(&back, s, "{what}: JSON read back");
    assert_eq!(dump(&back), want, "{what}: iter after JSON read back");
    if r.0.values().all(|c| !c.is_blank()) {
        // Same cells, built from nothing in order: the store keeps no trace of how it got here.
        let mut fresh = CellStore::new();
        for (p, c) in &r.0 {
            fresh.set(at(*p), c.clone());
        }
        assert_eq!(&fresh, s, "{what}: a store built from scratch is equal");
        assert_eq!(serde_json::to_string(&fresh).unwrap(), json, "{what}: and writes the same JSON");
    }
    for (i, (ss, sr)) in snaps.iter().enumerate() {
        assert_eq!(dump(ss), sr.0.iter().map(|(p, c)| (*p, c.clone())).collect::<Vec<_>>(), "{what}: snapshot {i} changed");
        let want = r.diff(sr);
        let mut got: Vec<Pos> = s.diff(ss).iter().map(|c| (c.row, c.col)).collect();
        got.sort_unstable();
        assert_eq!(got, want, "{what}: diff against snapshot {i}");
        let mut back: Vec<Pos> = ss.diff(s).iter().map(|c| (c.row, c.col)).collect();
        back.sort_unstable();
        assert_eq!(back, want, "{what}: diff from snapshot {i}");
        assert_eq!(s == ss, r == sr, "{what}: == against snapshot {i}");
        n += 4;
    }
    n + 8
}

/// One random step on both. Returns its name.
fn step(rng: &mut Lcg, s: &mut CellStore, r: &mut Reference, snaps: &mut Vec<(CellStore, Reference)>) -> String {
    match rng.below(18) {
        0..=9 => write_step(rng, s, r),
        10..=15 => shift_step(rng, s, r),
        16 => take_step(rng, s, r),
        _ => snapshot_step(rng, s, r, snaps),
    }
}

/// Runs of formatting-only cells, single sets, removes, and the in-place edits.
fn write_step(rng: &mut Lcg, s: &mut CellStore, r: &mut Reference) -> String {
    match rng.below(10) {
        0..=3 => {
            // A run of one style along a row: the slow sheet's formatting-only cells.
            let (p, len, style) = (pos(rng, r), 1 + rng.below(45) as u32, StyleId(1 + rng.below(4) as u32));
            for i in 0..len {
                let q = (p.0, p.1 + i);
                s.set(at(q), Cell { style, ..Cell::default() });
                r.set(q, Cell { style, ..Cell::default() });
            }
            format!("run {p:?} x{len} style {style:?}")
        }
        4 | 5 => {
            let p = pos(rng, r);
            let cell = match rng.below(3) {
                0 => Cell::value(Value::from("t")),
                1 => Cell::styled(Value::Number(rng.below(100) as f64), StyleId(1 + rng.below(4) as u32)),
                _ => Cell::default(),
            };
            s.set(at(p), cell.clone());
            r.set(p, cell);
            format!("set {p:?}")
        }
        6 => {
            let p = pos(rng, r);
            assert_eq!(s.remove(at(p)), r.0.remove(&p), "remove {p:?} returns the old cell");
            format!("remove {p:?}")
        }
        7..=9 => {
            // The in-place edit sites: a style set, a value, a clear (style kept), a blank cell left stored.
            let (p, kind, v) = (pos(rng, r), rng.below(4), 1 + rng.below(4));
            let had = r.0.get_mut(&p).map(|c| edit(kind, v, c)).is_some();
            assert_eq!(s.get_mut(at(p)).map(|c| edit(kind, v, c)).is_some(), had, "get_mut {p:?} finds the cell the reference has");
            format!("edit {p:?} kind {kind}")
        }
        _ => unreachable!(),
    }
}

/// The four shifts: rows from a row, columns from a column, cells right/left within rows,
/// cells down/up within columns. Starts often sit on a stored cell, so they cut through runs.
fn shift_step(rng: &mut Lcg, s: &mut CellStore, r: &mut Reference) -> String {
    let (a, b) = (row(rng), col(rng));
    let d = rng.pick(&DELTAS);
    match rng.below(6) {
        0 => {
            s.shift_rows(a, d);
            r.shift_rows(a, d);
            format!("shift_rows {a} {d}")
        }
        1 => {
            s.shift_cols(b, d);
            r.shift_cols(b, d);
            format!("shift_cols {b} {d}")
        }
        2 | 3 => {
            let (a2, p) = (a.max(row(rng)), pos(rng, r));
            let (r0, r1, from) = (a.min(a2), a.max(a2), if rng.below(2) == 0 { p.1.min(MAX_COLS - 1) } else { b });
            s.shift_cols_in_rows(r0, r1, from, d);
            r.shift_cols_in_rows(r0, r1, from, d);
            format!("shift_cols_in_rows {r0}..{r1} from {from} {d}")
        }
        _ => {
            let (b2, p) = (b.max(col(rng)), pos(rng, r));
            let (c0, c1, from) = (b.min(b2), b.max(b2), if rng.below(2) == 0 { p.0.min(MAX_ROWS - 1) } else { a });
            s.shift_rows_in_cols(c0, c1, from, d);
            r.shift_rows_in_cols(c0, c1, from, d);
            format!("shift_rows_in_cols {c0}..{c1} from {from} {d}")
        }
    }
}

/// Takes a block out (Delete / Cut); sometimes to the right edge, where the store takes whole rows.
fn take_step(rng: &mut Lcg, s: &mut CellStore, r: &mut Reference) -> String {
    // Ranges start on the grid (a range that starts past its edge is not a range a command makes).
    let p = pos(rng, r);
    let (p, q) = ((p.0.min(MAX_ROWS - 1), p.1.min(MAX_COLS - 1)), (row(rng), col(rng)));
    let (x, y) = ((p.0.min(q.0), p.1.min(q.1)), (p.0.max(q.0), p.1.max(q.1)));
    let y = if rng.below(3) == 0 { (y.0, MAX_COLS - 1) } else { y };
    let want = r.take(|p| Reference::in_range(p, x, y));
    let got: Vec<(Pos, Cell)> = s.take_range(RangeRef::new(at(x), at(y))).into_iter().map(|(c, x)| ((c.row, c.col), x)).collect();
    assert_eq!(got, want, "take_range {x:?}..{y:?}: the cells taken, in order");
    format!("take_range {x:?}..{y:?}")
}

/// Keeps a snapshot (an undo step); now and then also puts a cell off the grid and rebuilds.
fn snapshot_step(rng: &mut Lcg, s: &mut CellStore, r: &mut Reference, snaps: &mut Vec<(CellStore, Reference)>) -> String {
    if snaps.len() == 3 {
        snaps.remove(0);
    }
    snaps.push((s.clone(), r.clone()));
    if rng.below(3) != 0 {
        return "snapshot".into();
    }
    // A cell off the grid (`set` does not check), then `rebuild` drops it and counts it.
    let p = if rng.below(2) == 0 { (MAX_ROWS + rng.below(3) as u32, col(rng)) } else { (row(rng), MAX_COLS + rng.below(3) as u32) };
    s.set(at(p), Cell::value(Value::Number(7.0)));
    r.set(p, Cell::value(Value::Number(7.0)));
    let off = r.0.keys().filter(|p| !at(**p).is_valid()).count();
    r.0.retain(|p, c| at(*p).is_valid() && !c.is_blank()); // rebuild sets every cell again: blank ones go too
    assert_eq!(s.rebuild(), off, "rebuild counts the cells off the grid");
    format!("snapshot, off-grid {p:?}, rebuild")
}

#[test]
fn store_matches_a_plain_reference_over_every_function() {
    let mut rng = Lcg(328);
    let mut compared = 0;
    let mut steps = 0;
    for trial in 0..220 {
        let (mut s, mut r, mut snaps) = (CellStore::new(), Reference::default(), Vec::new());
        let mut log = Vec::new();
        for i in 0..28 {
            let name = step(&mut rng, &mut s, &mut r, &mut snaps);
            log.push(name.clone());
            let what = format!("trial {trial} step {i} ({name}); so far {log:?}");
            compared += same(&mut rng, &s, &r, &snaps, &what);
            steps += 1;
        }
    }
    // A comparison that compares nothing proves nothing: every kind of step must have run.
    assert_eq!(steps, 220 * 28);
    assert!(compared > 100_000, "only {compared} comparisons ran");
}

/// The reference itself, against the store, on cases worked out by hand (so a wrong reference
/// cannot agree with a wrong store).
#[test]
fn reference_and_store_agree_on_worked_examples() {
    let bold = StyleId(1);
    let mut s = CellStore::new();
    let mut r = Reference::default();
    for c in 0..6 {
        s.set(CellRef::new(0, c), Cell { style: bold, ..Cell::default() });
        r.set((0, c), Cell { style: bold, ..Cell::default() });
    }
    // Insert cells at C1, shifting right by 2: A1,B1 stay, C1..F1 become E1..H1.
    s.shift_cols_in_rows(0, 0, 2, 2);
    r.shift_cols_in_rows(0, 0, 2, 2);
    let cols: Vec<u32> = s.iter().map(|(p, _)| p.col).collect();
    assert_eq!(cols, [0, 1, 4, 5, 6, 7]);
    assert_eq!(dump(&s), r.0.iter().map(|(p, c)| (*p, c.clone())).collect::<Vec<_>>());
    assert!(s.iter().all(|(_, c)| c.style == bold), "every moved cell keeps its style");
    // Delete cells A1:B1, shifting left by 2: all four remaining cells move back.
    let taken = s.take_range(RangeRef::new(CellRef::new(0, 0), CellRef::new(0, 1)));
    assert_eq!(taken.len(), 2);
    s.shift_cols_in_rows(0, 0, 2, -2);
    assert_eq!(s.iter().map(|(p, _)| p.col).collect::<Vec<_>>(), [2, 3, 4, 5]);
    assert_eq!(s.len(), 4);
    assert_eq!(s.used_range().map(|u| u.a1()).as_deref(), Some("C1:F1"));
}

/// The JSON a store writes today, pinned byte for byte, so a store that keeps cells another way
/// still writes the per-cell form files and sync peers carry.
#[test]
fn json_shape_is_pinned() {
    let mut s = CellStore::new();
    s.set(CellRef::new(0, 1), Cell { style: StyleId(2), ..Cell::default() });
    s.set(CellRef::new(0, 2), Cell { style: StyleId(2), ..Cell::default() });
    s.set(CellRef::new(70, 0), Cell::value(Value::Number(5.0)));
    let json = serde_json::to_string(&s).unwrap();
    assert_eq!(json, GOLDEN, "the store's JSON changed shape");
    let back: CellStore = serde_json::from_str(GOLDEN).unwrap();
    assert_eq!(back, s);
}

const GOLDEN: &str = concat!(
    r#"{"bands":{"0":{"rows":{"0":{"1":{"value":{"t":"Empty"},"formula":null,"style":2},"#,
    r#""2":{"value":{"t":"Empty"},"formula":null,"style":2}}}},"#,
    r#""1":{"rows":{"70":{"0":{"value":{"t":"Number","v":5.0},"formula":null,"style":0}}}}},"len":3}"#
);

/// Slice 2b-2: a row read from JSON whose columns come out of order, or name one column twice,
/// reads back as the tree map it used to be read into did: sorted, the later cell wins, and the
/// store writes it back in column order.
#[test]
fn json_row_with_unsorted_or_repeated_columns_reads_like_a_map() {
    let cell = |s: u32| format!(r#"{{"value":{{"t":"Empty"}},"formula":null,"style":{s}}}"#);
    let row = format!(r#"{{"9":{},"2":{},"9":{},"0":{}}}"#, cell(1), cell(2), cell(3), cell(4));
    let json = format!(r#"{{"bands":{{"0":{{"rows":{{"3":{row}}}}}}},"len":3}}"#);
    let map: BTreeMap<u32, Cell> = serde_json::from_str(&row).unwrap();
    let mut s: CellStore = serde_json::from_str(&json).unwrap();
    // As read (before `rebuild`) and after it: the same sorted row.
    for pass in 0..2 {
        let got: Vec<(u32, Cell)> = s.iter().map(|(p, c)| (p.col, c.clone())).collect();
        let want: Vec<(u32, Cell)> = map.clone().into_iter().collect();
        assert_eq!(got.len(), 3, "pass {pass}: three columns compared");
        assert_eq!(got, want, "pass {pass}");
        for (col, c) in &want {
            assert_eq!(s.get(CellRef::new(3, *col)), Some(c), "pass {pass}: get col {col}");
        }
        assert_eq!(s.get(CellRef::new(3, 9)).map(|c| c.style), Some(StyleId(3)), "pass {pass}: later cell wins");
        assert_eq!(s.rebuild(), 0);
    }
    let back = serde_json::to_string(&s).unwrap();
    assert!(back.contains(&format!(r#""3":{{"0":{},"2":{},"9":{}}}"#, cell(4), cell(2), cell(3))), "{back}");
}
