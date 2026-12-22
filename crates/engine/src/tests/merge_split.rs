//! StarSheets cards 413 and 414: merging and splitting text to columns with `overwrite` given lose
//! nothing without being told to: `false` refuses and changes nothing, `true` goes ahead, and one
//! Undo brings everything back, comments too.

use gridcraft_core::{CellRef, RangeRef, Value};
use gridcraft_model::Comment;
use serde_json::{Value as Json, json};

use super::{s, v};
use crate::cmd::data::{SPLIT_MERGED, SPLIT_NO_ROOM, split_plan};
use crate::cmd::format::merge_plan;
use crate::{EngineError, Session};

fn at(a: &str) -> CellRef {
    CellRef::parse(a).unwrap()
}

fn set(s: &mut Session, cells: &[(&str, &str)]) {
    for (cell, input) in cells {
        s.execute("cell.set", json!({"cell": cell, "input": input})).unwrap();
    }
}

fn comment(s: &Session, a: &str) -> Option<Comment> {
    s.doc().unwrap().wb.active().unwrap().comments.get(&at(a)).cloned()
}

/// The whole workbook, to see that nothing at all changed.
fn all(s: &Session) -> String {
    serde_json::to_string(&*s.doc().unwrap().wb).unwrap()
}

fn merges(s: &Session) -> Vec<String> {
    let mut m: Vec<String> = s.doc().unwrap().wb.active().unwrap().merges.iter().map(RangeRef::a1).collect();
    m.sort();
    m
}

/// Runs `cmd` with `overwrite: false`, which must refuse and change nothing.
fn refused(s: &mut Session, cmd: &str, range: &str) {
    let (before, steps) = (all(s), s.doc().unwrap().undo.len());
    let r = s.execute(cmd, json!({"range": range, "overwrite": false}));
    assert!(matches!(r, Err(EngineError::Confirm(_))), "{cmd} {range}: {r:?}");
    assert!(all(s) == before, "{cmd} {range}: a refusal changed the sheet");
    assert_eq!(s.doc().unwrap().undo.len(), steps, "{cmd} {range}: a refusal left something to undo");
}

/// Runs `cmd`, then one Undo, which must bring back exactly what was there; then Redo.
fn done_and_undone(s: &mut Session, cmd: &str, p: Json) -> Json {
    let before = all(s);
    let r = s.execute(cmd, p.clone()).unwrap_or_else(|e| panic!("{cmd} {p}: {e}"));
    let after = all(s);
    assert!(after != before, "{cmd} {p} did nothing");
    s.execute("edit.undo", json!({})).unwrap();
    assert!(all(s) == before, "{cmd} {p}: one Undo doesn't bring everything back");
    s.execute("edit.redo", json!({})).unwrap();
    assert!(all(s) == after, "{cmd} {p}: Redo");
    r
}

#[test]
fn a_lone_value_is_kept_wherever_it_stands() {
    for (cmd, range, ends) in [
        ("home.mergeCells", "A1:B2", ["A1", "A1", "A1", "A1"]),
        ("home.mergeCenter", "A1:B2", ["A1", "A1", "A1", "A1"]),
        ("home.mergeDown", "A1:B2", ["A1", "B1", "A1", "B1"]),
        ("home.mergeAcross", "A1:B2", ["A1", "A1", "A2", "A2"]),
    ] {
        for (from, to) in ["A1", "B1", "A2", "B2"].into_iter().zip(ends) {
            let mut s = s();
            set(&mut s, &[(from, "lone")]);
            s.execute("review.newNote", json!({"cell": from, "text": "its note", "author": "Ed"})).unwrap();
            done_and_undone(&mut s, cmd, json!({"range": range, "overwrite": false}));
            assert_eq!(v(&s, to), Value::text("lone"), "{cmd}: {from} is kept in {to}");
            assert!(comment(&s, to).is_some(), "{cmd}: the note of {from} came along to {to}");
            assert!(!merges(&s).is_empty());
        }
    }
}

#[test]
fn losing_a_value_is_refused_until_told_to_and_the_first_value_is_kept() {
    for (cmd, a, b) in [("home.mergeCells", "A2", "B2"), ("home.mergeAcross", "B1", "C1"), ("home.mergeDown", "A2", "A3")] {
        let mut s = s();
        // The top-left cell is empty: the first value must still be the one that is kept.
        set(&mut s, &[(a, "first"), (b, "=1+1")]);
        refused(&mut s, cmd, "A1:C3");
        done_and_undone(&mut s, cmd, json!({"range": "A1:C3", "overwrite": true}));
        assert_eq!(v(&s, "A1"), Value::text("first"), "{cmd}");
        assert_eq!(v(&s, b), Value::Empty, "{cmd}");
    }
}

#[test]
fn a_comment_that_would_go_out_of_sight_is_asked_about_and_none_is_replaced() {
    // A value in A1 and a thread on B1.
    let mut s = s();
    set(&mut s, &[("A1", "x")]);
    s.execute("review.newComment", json!({"cell": "B1", "text": "why?", "author": "Ann (ann)"})).unwrap();
    refused(&mut s, "home.mergeCells", "A1:B1");
    done_and_undone(&mut s, "home.mergeCells", json!({"range": "A1:B1", "overwrite": true}));
    assert!(comment(&s, "B1").is_some(), "out of sight, but still there");

    // The kept value and the top-left cell both have a comment: neither takes the other's place.
    for kind in ["review.newNote", "review.newComment"] {
        let mut s = super::s();
        s.execute(kind, json!({"cell": "A1", "text": "on A1", "author": "Ann (ann)"})).unwrap();
        set(&mut s, &[("A2", "lone")]);
        s.execute(kind, json!({"cell": "A2", "text": "on A2", "author": "Bob (bob)"})).unwrap();
        let (a1, a2) = (comment(&s, "A1"), comment(&s, "A2"));
        refused(&mut s, "home.mergeCells", "A1:A2");
        done_and_undone(&mut s, "home.mergeCells", json!({"range": "A1:A2", "overwrite": true}));
        assert_eq!(v(&s, "A1"), Value::text("lone"), "{kind}");
        assert_eq!((comment(&s, "A1"), comment(&s, "A2")), (a1, a2), "{kind}: both comments stay");
    }

    // A comment on the empty top-left cell and a value without one: both stay in sight, so there
    // is nothing to refuse.
    let mut s = super::s();
    s.execute("review.newNote", json!({"cell": "A1", "text": "on A1", "author": "Ed"})).unwrap();
    set(&mut s, &[("A2", "lone")]);
    done_and_undone(&mut s, "home.mergeCells", json!({"range": "A1:A2", "overwrite": false}));
    assert_eq!(v(&s, "A1"), Value::text("lone"));
    assert_eq!(comment(&s, "A1").map(|c| c.text), Some("on A1".into()));

    // Only a comment, on an empty cell: it moves to the merged cell, and the look of A1 stays.
    let mut s = super::s();
    s.execute("home.bold", json!({"range": "A1"})).unwrap();
    s.execute("review.newComment", json!({"cell": "B2", "text": "alone", "author": "Ann (ann)"})).unwrap();
    let style = s.doc().unwrap().wb.active().unwrap().style_id(at("A1"));
    done_and_undone(&mut s, "home.mergeCells", json!({"range": "A1:B2", "overwrite": false}));
    assert_eq!(comment(&s, "A1").map(|c| c.text), Some("alone".into()));
    assert_eq!(s.doc().unwrap().wb.active().unwrap().style_id(at("A1")), style);
}

#[test]
fn values_a_formula_spills_into_the_block_count_as_values() {
    let mut s = s();
    set(&mut s, &[("A1", "=SEQUENCE(3)")]);
    assert_eq!(v(&s, "A3"), Value::number(3.0), "the formula fills A1:A3");
    refused(&mut s, "home.mergeCells", "A1:A3");
    refused(&mut s, "home.mergeCells", "A2:B2");
    // Beside it nothing is lost.
    s.execute("home.mergeCells", json!({"range": "C1:C3", "overwrite": false})).unwrap();
}

#[test]
fn whole_columns_and_rows_are_planned_from_what_they_hold() {
    let mut s = s();
    set(&mut s, &[("B900000", "low")]);
    let sh = s.doc().unwrap().wb.active().unwrap().clone();
    let whole = RangeRef::parse("A:B").unwrap();
    let plan = merge_plan(&sh, &[whole], "across");
    assert_eq!(plan.moves, vec![(at("B900000"), at("A900000"))]);
    assert!(!plan.loses());
    assert_eq!(merge_plan(&sh, &[whole], "cells").moves, vec![(at("B900000"), at("A1"))]);
    assert_eq!(merge_plan(&sh, &[whole], "down").moves, vec![(at("B900000"), at("B1"))]);
}

#[test]
fn without_overwrite_a_merge_does_what_it_always_did() {
    let mut s = s();
    set(&mut s, &[("A2", "lone")]);
    s.execute("home.mergeCells", json!({"range": "A1:A2"})).unwrap();
    assert_eq!((v(&s, "A1"), v(&s, "A2")), (Value::Empty, Value::Empty));
}

fn text(s: &mut Session, cell: &str, t: &str) {
    s.execute("range.setValues", json!({"range": cell, "values": [[t]], "parse": false})).unwrap();
}

#[test]
fn splitting_leaves_formulas_numbers_and_whole_text_alone() {
    let mut s = s();
    set(&mut s, &[("A1", "=1/3"), ("A2", "0.12345678901234"), ("A4", "=\"a\"&CHAR(9)&\"b\"")]);
    text(&mut s, "A3", "007");
    text(&mut s, "A5", "one\ttwo\tthree");
    s.execute("review.newNote", json!({"cell": "A5", "text": "keep me", "author": "Ed"})).unwrap();
    s.execute("review.newNote", json!({"cell": "B5", "text": "me too", "author": "Ed"})).unwrap();
    let before = ["A1", "A2", "A3", "A4"].map(|c| (s.doc().unwrap().wb.active().unwrap().cell(at(c)).cloned(), v(&s, c)));
    let r = done_and_undone(&mut s, "data.textToColumns", json!({"range": "A1:A5", "overwrite": false}));
    assert_eq!(r, json!({"split": 1, "formulas": 2, "overwritten": 0}));
    assert_eq!(["A1", "A2", "A3", "A4"].map(|c| (s.doc().unwrap().wb.active().unwrap().cell(at(c)).cloned(), v(&s, c))), before);
    assert_eq!(["A5", "B5", "C5"].map(|c| v(&s, c)), ["one", "two", "three"].map(Value::text));
    assert!(comment(&s, "A5").is_some() && comment(&s, "B5").is_some(), "comments stay on their cells");
}

#[test]
fn splitting_over_filled_cells_is_refused_until_told_to() {
    for (cell, input) in [("B1", "mine"), ("C1", "=2*2"), ("B1", "=SEQUENCE(1,2)")] {
        let mut s = s();
        text(&mut s, "A1", "a\tb\tc");
        set(&mut s, &[(cell, input)]);
        refused(&mut s, "data.textToColumns", "A1");
        done_and_undone(&mut s, "data.textToColumns", json!({"range": "A1", "overwrite": true}));
        assert_eq!(["A1", "B1", "C1"].map(|c| v(&s, c)), ["a", "b", "c"].map(Value::text), "{cell} {input}");
    }
    // Only a value spilled from a formula in another row is in the way: writing there would break
    // that formula, so it counts.
    let mut s = s();
    set(&mut s, &[("B1", "=SEQUENCE(2)")]);
    text(&mut s, "A2", "a\tb");
    assert_eq!(v(&s, "B2"), Value::number(2.0), "spilled from B1");
    refused(&mut s, "data.textToColumns", "A1:A2");
    // An empty piece would clear a filled cell: that counts too.
    let mut s = super::s();
    text(&mut s, "A1", "a\t\tc");
    set(&mut s, &[("B1", "mine")]);
    refused(&mut s, "data.textToColumns", "A1");
    // A filled cell the pieces don't reach is nothing to ask about.
    let mut s = super::s();
    text(&mut s, "A1", "a\tb");
    set(&mut s, &[("C1", "far"), ("B2", "below")]);
    s.execute("data.textToColumns", json!({"range": "A1", "overwrite": false})).unwrap();
}

#[test]
fn splitting_into_merged_cells_or_past_the_last_column_is_refused_whole() {
    let mut s = s();
    text(&mut s, "A1", "a\tb");
    text(&mut s, "A2", "c\td");
    s.execute("home.mergeCells", json!({"range": "B2:C2"})).unwrap();
    let before = all(&s);
    for overwrite in [false, true] {
        let e = s.execute("data.textToColumns", json!({"range": "A1:A2", "overwrite": overwrite})).unwrap_err();
        assert_eq!(e.to_string(), SPLIT_MERGED);
        assert!(all(&s) == before, "nothing is split, not even A1");
    }
    text(&mut s, "XFD1", "a\tb");
    let before = all(&s);
    let e = s.execute("data.textToColumns", json!({"range": "XFD1", "overwrite": true})).unwrap_err();
    assert_eq!(e.to_string(), SPLIT_NO_ROOM);
    assert!(all(&s) == before);
}

#[test]
fn pieces_say_what_they_said_in_the_text() {
    let mut s = s();
    let pieces = ["007", "+4412345678", "1234567890123456789", "'quoted", "=SUM(", "=1+1", "5\" pipe", "-(x)"];
    for (i, p) in pieces.iter().enumerate() {
        text(&mut s, &format!("A{}", i + 1), &format!("x\t{p}"));
    }
    text(&mut s, "A20", "x\t12.5\t-3\t0");
    s.execute("data.textToColumns", json!({"range": "A1:A20", "overwrite": false})).unwrap();
    for (i, p) in pieces.iter().enumerate() {
        assert_eq!(v(&s, &format!("B{}", i + 1)), Value::text(*p));
    }
    assert_eq!(["B20", "C20", "D20"].map(|c| v(&s, c)), [12.5, -3.0, 0.0].map(Value::number), "plain numbers are still numbers");
}

#[test]
fn a_plan_counts_and_a_split_with_nothing_to_split_changes_nothing() {
    let mut s = s();
    set(&mut s, &[("A1", "=1/3"), ("A2", "x,y")]);
    let before = all(&s);
    let r = s.execute("data.textToColumns", json!({"range": "A1:A2", "overwrite": false})).unwrap();
    assert_eq!(r, json!({"split": 0, "formulas": 1, "overwritten": 0}));
    assert!(all(&s) == before);
    let sh = s.doc().unwrap().wb.active().unwrap().clone();
    let by_comma = split_plan(&sh, RangeRef::parse("A:A").unwrap(), &[','], false);
    assert_eq!((by_comma.split, by_comma.formulas, by_comma.pieces.len()), (1, 1, 2));
    // The options `overwrite` doesn't look at are refused, not ignored.
    assert!(s.execute("data.textToColumns", json!({"range": "A1", "overwrite": true, "destination": "D1"})).is_err());
}

#[test]
fn a_piece_that_is_no_formula_is_kept_as_text_without_overwrite_too() {
    let mut s = s();
    text(&mut s, "A1", "x\t=SUM(");
    s.execute("data.textToColumns", json!({"range": "A1"})).unwrap();
    assert_eq!(v(&s, "B1"), Value::text("=SUM("));
}
