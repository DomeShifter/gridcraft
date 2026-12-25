//! StarSheets card 113: a date on comments and replies made here, and a view-only session that
//! may comment (`Session::comment_only`).

use gridcraft_core::CellRef;
use gridcraft_model::Comment;
use serde_json::{Value as Json, json};

use super::{s, v};
use crate::{DocState, NOTE_NOT_COMMENT, Session, Trust, VIEW_ONLY};

const D1: &str = "2026-12-20T09:12:00Z";
const D2: &str = "2026-12-20T09:40:30.25Z";
const D3: &str = "2026-12-21T08:00:00+01:00";

fn at(a: &str) -> CellRef {
    CellRef::parse(a).unwrap()
}

fn comment(s: &Session, a: &str) -> Option<Comment> {
    s.doc().unwrap().wb.active().unwrap().comments.get(&at(a)).cloned()
}

fn dates(s: &Session, a: &str) -> Vec<String> {
    comment(s, a).expect("a comment").dates
}

#[test]
fn new_comments_and_replies_keep_the_date_they_were_written() {
    let mut s = s();
    s.execute("review.newComment", json!({"cell": "B2", "text": "first", "author": "Ann", "date": D1})).unwrap();
    assert_eq!(dates(&s, "B2"), vec![D1]);
    s.execute("review.replyComment", json!({"cell": "B2", "text": "yes", "author": "Bob", "date": D2})).unwrap();
    assert_eq!(dates(&s, "B2"), vec![D1, D2]);
    // A reply without a date (a script, an older app) leaves its place empty, so the next reply's
    // date lands on that reply and not on this one.
    s.execute("review.replyComment", json!({"cell": "B2", "text": "no date", "author": "Cy"})).unwrap();
    assert_eq!(dates(&s, "B2"), vec![D1, D2]);
    s.execute("review.replyComment", json!({"cell": "B2", "text": "later", "author": "Ann", "date": D3})).unwrap();
    assert_eq!(dates(&s, "B2"), vec![D1, D2, "", D3]);
    assert_eq!(comment(&s, "B2").unwrap().replies.len(), 3);
    // Editing the thread's words keeps when it was written.
    s.execute("review.newComment", json!({"cell": "B2", "text": "first, edited", "date": "2027-01-01T00:00:00Z"})).unwrap();
    assert_eq!(dates(&s, "B2"), vec![D1, D2, "", D3]);
    assert_eq!(comment(&s, "B2").unwrap().text, "first, edited");
    // A comment without a date has none (as before this change).
    s.execute("review.newComment", json!({"cell": "C3", "text": "undated"})).unwrap();
    assert!(dates(&s, "C3").is_empty());
    // Notes keep no dates.
    s.execute("review.newNote", json!({"cell": "D4", "text": "note", "date": D1})).unwrap();
    assert!(dates(&s, "D4").is_empty());
    // Undo takes the reply and its date away together.
    s.execute("edit.undo", json!({})).unwrap();
    s.execute("edit.undo", json!({})).unwrap();
    s.execute("edit.undo", json!({})).unwrap();
    assert_eq!(dates(&s, "B2"), vec![D1, D2, "", D3]);
    s.execute("edit.undo", json!({})).unwrap();
    assert_eq!(dates(&s, "B2"), vec![D1, D2]);
}

#[test]
fn a_date_the_file_could_not_keep_is_refused() {
    let mut s = s();
    s.execute("review.newComment", json!({"cell": "B2", "text": "first", "date": D1})).unwrap();
    let bad_dates =
        [json!("yesterday"), json!("2026-12-20"), json!("2026-12-20 09:12:00"), json!(1_766_222_000), json!(""), json!("2026-12-20T09:12:00<x>")];
    for bad in bad_dates {
        assert!(s.execute("review.newComment", json!({"cell": "C3", "text": "x", "date": bad})).is_err(), "{bad}");
        assert!(s.execute("review.replyComment", json!({"cell": "B2", "text": "x", "date": bad})).is_err(), "{bad}");
    }
    assert!(comment(&s, "C3").is_none());
    let b2 = comment(&s, "B2").unwrap();
    assert!(b2.replies.is_empty());
    assert_eq!(b2.dates, vec![D1]);
}

/// Older files without dates open and save unchanged; what is written here gets `dT`; the reader
/// (unchanged, so older StarSheets read it the same way) gives each date back in its place.
#[test]
fn xlsx_round_trip_keeps_old_entries_undated_and_dates_new_ones() {
    // The "older file": two threads and a reply, none with a date.
    let mut old = s();
    old.execute("review.newComment", json!({"cell": "B2", "text": "old thread", "author": "Ann"})).unwrap();
    old.execute("review.replyComment", json!({"cell": "B2", "text": "old reply", "author": "Bob"})).unwrap();
    old.execute("review.newComment", json!({"cell": "E5", "text": "untouched", "author": "Cy"})).unwrap();
    let bytes = gridcraft_xlsx::write_xlsx(&old.doc().unwrap().wb).unwrap();
    let (wb, _) = crate::io::open_bytes("book.xlsx", &bytes).unwrap();
    // Opened and saved again with nothing new: still no dates anywhere, comments unchanged.
    let again = gridcraft_xlsx::write_xlsx(&wb).unwrap();
    let (wb2, _) = gridcraft_xlsx::read_xlsx(&again).unwrap();
    assert_eq!(wb2.active().unwrap().comments, wb.active().unwrap().comments);
    assert!(wb2.active().unwrap().comments.values().all(|c| c.dates.is_empty()));
    assert_eq!(wb2.active().unwrap().comments, old.doc().unwrap().wb.active().unwrap().comments);
    // Now someone replies to the old thread and starts a new one, with dates.
    let mut s = Session::new();
    s.add_document(DocState::from_saved(wb, None, "book".into(), Trust::FromFile));
    s.execute("review.replyComment", json!({"cell": "B2", "text": "new reply", "author": "Dee", "date": D1})).unwrap();
    s.execute("review.newComment", json!({"cell": "C3", "text": "new thread", "author": "Dee", "date": D2})).unwrap();
    let (back, _) = gridcraft_xlsx::read_xlsx(&gridcraft_xlsx::write_xlsx(&s.doc().unwrap().wb).unwrap()).unwrap();
    let c = &back.active().unwrap().comments;
    // Old entries: no dT (the reader leaves an entry without one empty).
    // dates[0] = the thread, dates[1] = the old reply (both undated), dates[2] = the new reply.
    // The new dates come back in Excel's own form (UTC, no zone, two decimals), the same instants.
    assert_eq!(c[&at("B2")].dates, vec!["", "", "2026-12-20T09:12:00.00"]);
    assert_eq!(c[&at("B2")].replies.len(), 2);
    assert!(c[&at("E5")].dates.is_empty());
    assert_eq!(c[&at("C3")].dates, vec!["2026-12-20T09:40:30.25"]);
    assert_eq!(c[&at("C3")].text, "new thread");
}

/// What a view-only session may run, with and without `comment_only`: one row per command.
#[test]
fn a_commenting_session_runs_the_comment_commands_and_nothing_else() {
    type Row = (&'static str, fn() -> Json, bool);
    let rows: [Row; 9] = [
        ("review.newComment", || json!({"cell": "C3", "text": "hi", "date": D1}), true),
        ("review.replyComment", || json!({"cell": "B2", "text": "yes", "date": D2}), true),
        ("review.resolveComment", || json!({"cell": "B2", "resolved": true}), true),
        ("review.deleteComment", || json!({"cell": "B2"}), true),
        ("review.newNote", || json!({"cell": "C3", "text": "note"}), false),
        ("review.showNote", || json!({"cell": "A1"}), false),
        ("cell.set", || json!({"cell": "A2", "input": "changed"}), false),
        ("home.bold", || json!({"range": "A2"}), false),
        ("home.hideRows", || json!({"rows": "2"}), false),
    ];
    for comment_only in [false, true] {
        for (id, params, commenter_may) in rows {
            let mut s = s();
            s.execute("cell.set", json!({"cell": "A2", "input": "kept"})).unwrap();
            s.execute("review.newComment", json!({"cell": "B2", "text": "thread", "author": "Ann"})).unwrap();
            s.execute("review.newNote", json!({"cell": "A1", "text": "a note"})).unwrap();
            let before = s.doc().unwrap().wb.clone();
            s.read_only = true;
            s.comment_only = comment_only;
            // The host's rule lets this commenter delete Ann's thread (thread_rule.rs tests refusals).
            s.thread_rule = Some(std::sync::Arc::new(|_, _| Ok(())));
            let r = s.execute(id, params());
            let wb = &s.doc().unwrap().wb;
            if comment_only && commenter_may {
                assert!(r.is_ok(), "{id}: {r:?}");
                assert_ne!(*wb, before, "{id} changed nothing");
                assert_eq!(wb.active().unwrap().cells, before.active().unwrap().cells, "{id} touched a cell");
            } else {
                let err = r.expect_err(id).to_string();
                assert!(err.contains(VIEW_ONLY), "{id}: {err}");
                assert_eq!(*wb, before, "{id}");
            }
        }
    }
    // `comment_only` alone (not view-only) changes nothing: an editor still edits.
    let mut s = s();
    s.comment_only = true;
    s.execute("cell.set", json!({"cell": "A2", "input": "edited"})).unwrap();
    assert_eq!(v(&s, "A2"), gridcraft_core::Value::text("edited"));
}

#[test]
fn a_commenter_leaves_notes_alone() {
    let setup = || {
        let mut s = s();
        s.execute("review.newNote", json!({"cell": "A1", "text": "a note", "author": "Ann"})).unwrap();
        s.execute("review.newComment", json!({"cell": "B2", "text": "thread", "author": "Ann"})).unwrap();
        s
    };
    // An editor's Delete over both takes both (the positive control for the read below).
    let mut s = setup();
    s.execute("review.deleteComment", json!({"range": "A1:B2"})).unwrap();
    assert!(comment(&s, "A1").is_none() && comment(&s, "B2").is_none());
    // A commenter's takes the comment only.
    let mut s = setup();
    s.read_only = true;
    s.comment_only = true;
    s.thread_rule = Some(std::sync::Arc::new(|_, _| Ok(())));
    s.execute("review.deleteComment", json!({"range": "A1:B2"})).unwrap();
    assert_eq!(comment(&s, "A1").unwrap().text, "a note");
    assert!(comment(&s, "B2").is_none());
    // Neither a comment written over the note nor a reply to it.
    let note = comment(&s, "A1");
    for (id, p) in [("review.newComment", json!({"cell": "A1", "text": "over"})), ("review.replyComment", json!({"cell": "A1", "text": "re"}))] {
        let err = s.execute(id, p).expect_err(id).to_string();
        assert!(err.contains(NOTE_NOT_COMMENT), "{id}: {err}");
        assert_eq!(comment(&s, "A1"), note, "{id}");
    }
    // An editor may: the note and the comment become one thread (card 580).
    let mut s = setup();
    s.execute("review.newComment", json!({"cell": "A1", "text": "over"})).unwrap();
    let c = comment(&s, "A1").unwrap();
    assert!(c.threaded && c.text == "a note" && c.replies[0].1 == "over");
}

/// StarSheets card 113 slice 2b: a cell keeps ONE comment (a note and a thread are the same slot,
/// told apart by `threaded`), so a note written on a thread's cell used to REPLACE the whole
/// thread: its words, its author, every reply, the dates and the resolved mark. Now a note is
/// refused there, for everyone, and the thread stays exactly as it was; notes elsewhere still work.
#[test]
fn a_note_never_replaces_a_comment_thread() {
    let mut s = s();
    s.execute("review.newComment", json!({"cell": "B2", "text": "is 148 right?", "author": "Maya Lee (maya)", "date": D1})).unwrap();
    s.execute("review.replyComment", json!({"cell": "B2", "text": "yes", "author": "Sam Ode (sam)", "date": D2})).unwrap();
    s.execute("review.resolveComment", json!({"cell": "B2", "resolved": true})).unwrap();
    let thread = comment(&s, "B2").unwrap();
    assert!(thread.threaded && thread.resolved && thread.replies.len() == 1);
    let err = s.execute("review.newNote", json!({"cell": "B2", "text": "plain", "author": "Ed"})).map(|_| ()).expect_err("a note over a thread");
    assert!(err.to_string().contains("This cell has a comment"), "{err}");
    assert_eq!(comment(&s, "B2"), Some(thread.clone()), "the thread is kept as it was");
    // The positive control for the read above: a note on a plain cell is written, and writing it
    // again edits it.
    s.execute("review.newNote", json!({"cell": "C3", "text": "a note", "author": "Ed"})).unwrap();
    s.execute("review.newNote", json!({"cell": "C3", "text": "changed"})).unwrap();
    let note = comment(&s, "C3").unwrap();
    assert!(!note.threaded && note.text == "changed" && note.author.is_empty(), "nobody says that the new words are Ed's");
    // Saved and opened again, the thread comes back with its reply, dates and resolved mark.
    let (back, _) = gridcraft_xlsx::read_xlsx(&gridcraft_xlsx::write_xlsx(&s.doc().unwrap().wb).unwrap()).unwrap();
    let c = &back.active().unwrap().comments[&at("B2")];
    assert_eq!(
        (c.author.as_str(), c.text.as_str(), c.replies.clone(), c.resolved),
        (thread.author.as_str(), thread.text.as_str(), thread.replies, true)
    );
    assert_eq!(c.dates.len(), 2);
}
