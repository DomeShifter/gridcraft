//! Card 328 slice 2c-A: the room hint a reader gives the cell store (`row_size_hint`). It only
//! changes how big a new row's list is made; it must never create a row, change what is stored,
//! or outlive the row it was given for.

use gridcraft_core::{CellRef, Value};

use crate::cell::Cell;
use crate::store::CellStore;
use crate::style::StyleId;

fn styled(n: u32) -> Cell {
    Cell { style: StyleId(n), ..Cell::default() }
}

fn number(n: f64) -> Cell {
    Cell { value: Value::Number(n), ..Cell::default() }
}

/// A hint of 36 and 36 stored cells: the row's list has room for exactly 36 (it used to grow
/// 4, 8, 16, 32, 64).
#[test]
fn hint_sizes_the_new_row_exactly() {
    let mut s = CellStore::new();
    s.row_size_hint(7, 36);
    for c in 0..36 {
        s.set(CellRef::new(7, c), styled(2));
    }
    assert_eq!(s.len(), 36);
    assert_eq!(s.row_capacity(CellRef::new(7, 0)), Some(36));
}

/// Without a hint the list still grows by doubling (positive control for the capacity reading).
#[test]
fn no_hint_grows_in_steps() {
    let mut s = CellStore::new();
    for c in 0..36 {
        s.set(CellRef::new(7, c), styled(2));
    }
    assert_eq!(s.row_capacity(CellRef::new(7, 0)), Some(64));
}

/// A hint followed only by blank (not stored) cells makes no row: `len`, the cells and the JSON
/// are those of an empty store.
#[test]
fn hint_alone_creates_no_row() {
    let mut s = CellStore::new();
    s.row_size_hint(3, 50);
    for c in 0..5 {
        s.set(CellRef::new(3, c), Cell::default());
    }
    assert_eq!(s.len(), 0);
    assert!(s.is_empty());
    assert_eq!(s.row_capacity(CellRef::new(3, 0)), None);
    assert_eq!(serde_json::to_string(&s).unwrap(), serde_json::to_string(&CellStore::new()).unwrap());
    assert_eq!(s, CellStore::new());
}

/// A hint for one row is dropped by the first stored cell of another row, and a row that
/// already exists keeps its list.
#[test]
fn hint_does_not_outlive_its_row() {
    let mut s = CellStore::new();
    s.set(CellRef::new(1, 0), number(1.0));
    s.row_size_hint(2, 30);
    s.set(CellRef::new(1, 1), number(2.0)); // another row: the hint is spent
    s.set(CellRef::new(2, 0), number(3.0)); // row 2 is new, but the hint is gone
    assert_eq!(s.row_capacity(CellRef::new(2, 0)), Some(4));
    s.row_size_hint(1, 90); // row 1 exists: the hint changes nothing
    s.set(CellRef::new(1, 2), number(4.0));
    assert!(s.row_capacity(CellRef::new(1, 0)).unwrap() < 90);
    assert_eq!(s.len(), 4);
}

/// A hint changes nothing about what is stored: the same cells with and without it are equal,
/// in the same order, with the same JSON.
#[test]
fn hinted_and_plain_stores_are_equal() {
    let mut a = CellStore::new();
    let mut b = CellStore::new();
    for r in 0..130u32 {
        a.row_size_hint(r, 12);
        for c in 0..12u32 {
            let cell = if c % 5 == 0 { number(f64::from(c)) } else { styled(1 + c % 3) };
            a.set(CellRef::new(r, c), cell.clone());
            b.set(CellRef::new(r, c), cell);
        }
    }
    assert_eq!(a, b);
    assert_eq!(a.iter().collect::<Vec<_>>(), b.iter().collect::<Vec<_>>());
    assert_eq!(serde_json::to_string(&a).unwrap(), serde_json::to_string(&b).unwrap());
}
