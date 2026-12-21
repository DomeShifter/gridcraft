//! StarSheets card 400 (b): every command that removes a comment thread asks the host's
//! `Session::thread_rule`; a refusal changes nothing (workbook, history, journal) and names the cell.

use std::sync::Arc;

use gridcraft_core::CellRef;
use gridcraft_model::Comment;
use serde_json::{Value as Json, json};

use super::s;
use crate::{Session, THREAD_DELETE_REFUSED, ThreadRule};

const D1: &str = "2026-12-20T09:12:00Z";
const NO: &str = "Only people who can change this file can delete other people's comments.";

fn at(a: &str) -> CellRef {
    CellRef::parse(a).unwrap()
}

fn thread(s: &Session, a: &str) -> Option<Comment> {
    s.doc().unwrap().wb.active().unwrap().comments.get(&at(a)).cloned().filter(|c| c.threaded)
}

/// A rule that refuses Ann's threads only (another person's, for the signed-in "bob").
fn not_anns() -> ThreadRule {
    Arc::new(|c: &Comment, _| if c.author == "Ann (ann)" { Err(NO.to_string()) } else { Ok(()) })
}

/// Values in A1:A3 (A2 repeats A1, for Remove Duplicates), Ann's thread on A2 with Bob's reply.
fn setup() -> Session {
    let mut s = s();
    for (c, v) in [("A1", "x"), ("A2", "x"), ("A3", "y")] {
        s.execute("cell.set", json!({"cell": c, "input": v})).unwrap();
    }
    s.execute("review.newComment", json!({"cell": "A2", "text": "Is this right?", "author": "Ann (ann)", "date": D1})).unwrap();
    s.execute("review.replyComment", json!({"cell": "A2", "text": "Yes", "author": "Bob (bob)"})).unwrap();
    s
}

/// One row per path that removes a thread.
const PATHS: [(&str, fn() -> Json); 7] = [
    ("review.deleteComment", || json!({"cell": "A2"})),
    ("review.deleteComment", || json!({"range": "A1:C3"})),
    ("edit.clearAll", || json!({"range": "A1:C3"})),
    ("edit.clearComments", || json!({"range": "A2"})),
    ("home.deleteRows", || json!({"rows": "2:2"})),
    ("home.deleteColumns", || json!({"cols": "A:A"})),
    ("data.removeDuplicates", || json!({"range": "A1:A3", "header": false})),
];

#[test]
fn every_path_that_removes_a_thread_asks_the_rule_and_a_refusal_changes_nothing() {
    for (id, p) in PATHS {
        // Positive control: with no rule (an editor's session as before) the path removes the
        // thread, and Undo brings it back.
        let mut s = setup();
        let before = s.doc().unwrap().wb.clone();
        s.execute(id, p()).unwrap_or_else(|e| panic!("{id}: {e}"));
        assert!(thread(&s, "A2").is_none() || thread(&s, "A2").unwrap().author != "Ann (ann)", "{id} left the thread");
        s.execute("edit.undo", json!({})).unwrap();
        assert_eq!(s.doc().unwrap().wb, before, "{id}: Undo");

        // Refused: nothing changes, and the words name the cell.
        let mut s = setup();
        s.thread_rule = Some(not_anns());
        let (wb, undo, journal) = (s.doc().unwrap().wb.clone(), s.doc().unwrap().undo.len(), s.journal.len());
        let err = s.execute(id, p()).expect_err(id).to_string();
        assert!(err.contains("The comment in cell A2 on Sheet1 was kept.") && err.contains(NO), "{id}: {err}");
        assert_eq!(s.doc().unwrap().wb, wb, "{id} changed the workbook");
        assert_eq!((s.doc().unwrap().undo.len(), s.journal.len()), (undo, journal), "{id} left a step");
        assert_eq!(thread(&s, "A2").unwrap().replies.len(), 1, "{id}");
    }
}

#[test]
fn a_rule_that_allows_deletes_as_before_and_undo_restores() {
    let mut s = setup();
    s.thread_rule = Some(Arc::new(|_, _| Ok(())));
    let before = s.doc().unwrap().wb.clone();
    s.execute("review.deleteComment", json!({"cell": "A2"})).unwrap();
    assert!(thread(&s, "A2").is_none());
    s.execute("edit.undo", json!({})).unwrap();
    assert_eq!(s.doc().unwrap().wb, before);
}

#[test]
fn replies_resolve_edits_and_moves_remove_no_thread() {
    let mut s = setup();
    s.thread_rule = Some(Arc::new(|_, _| Err("asked".into())));
    s.execute("review.replyComment", json!({"cell": "A2", "text": "And?", "author": "Bob (bob)"})).unwrap();
    s.execute("review.resolveComment", json!({"cell": "A2", "resolved": true})).unwrap();
    s.execute("review.newComment", json!({"cell": "A2", "text": "Is this total right?"})).unwrap();
    // Deleting the row above moves the thread up a row: still the same thread.
    s.execute("home.deleteRows", json!({"rows": "1:1"})).unwrap();
    assert_eq!(thread(&s, "A1").unwrap().replies.len(), 2);
    // Undo of the move and the edit removes no thread either.
    s.execute("edit.undo", json!({})).unwrap();
    s.execute("edit.undo", json!({})).unwrap();
    assert!(thread(&s, "A2").is_some());
}

#[test]
fn a_commenter_with_no_rule_deletes_no_thread() {
    let mut s = setup();
    s.read_only = true;
    s.comment_only = true;
    let wb = s.doc().unwrap().wb.clone();
    let err = s.execute("review.deleteComment", json!({"cell": "A2"})).expect_err("refused").to_string();
    assert!(err.contains("cell A2 on Sheet1") && err.contains(THREAD_DELETE_REFUSED), "{err}");
    assert_eq!(s.doc().unwrap().wb, wb);
    // The rule is told it is a commenter, and decides.
    s.thread_rule = Some(Arc::new(|_, commenting| if commenting { Err("commenter".into()) } else { Ok(()) }));
    let err = s.execute("review.deleteComment", json!({"cell": "A2"})).expect_err("refused").to_string();
    assert!(err.contains("commenter"), "{err}");
    s.comment_only = false;
    s.read_only = false;
    s.execute("review.deleteComment", json!({"cell": "A2"})).unwrap();
    assert!(thread(&s, "A2").is_none());
}
