//! StarSheets card 400 (part a): a paste or a move never replaces a comment thread. Pasting (Paste,
//! Paste special › Comments) or moving (cut and paste, dragging the border) a cell with a note or
//! another thread onto a cell holding a thread used to write over it, with its replies, dates and
//! resolved mark. A copy now leaves the thread where it is (the copied note is still at its own
//! cell); a move that would land a note or thread on a thread is refused, so neither is lost, and
//! the refusal leaves nothing to undo.

use gridcraft_core::CellRef;
use gridcraft_model::Comment;
use serde_json::json;

use super::s;
use crate::{Session, THREAD_IN_THE_WAY};

fn at(a: &str) -> CellRef {
    CellRef::parse(a).unwrap()
}

fn comment(s: &Session, a: &str) -> Option<Comment> {
    s.doc().unwrap().wb.active().unwrap().comments.get(&at(a)).cloned()
}

/// B2 holds Maya's thread with Sam's reply (resolved); D2 a note with "4" in it; F2 another thread.
fn seeded() -> (Session, Comment) {
    let mut s = s();
    s.execute("review.newComment", json!({"cell": "B2", "text": "is 148 right?", "author": "Maya Lee (maya)", "date": "2026-12-20T09:12:00Z"}))
        .unwrap();
    s.execute("review.replyComment", json!({"cell": "B2", "text": "yes", "author": "Sam Ode (sam)"})).unwrap();
    s.execute("review.resolveComment", json!({"cell": "B2", "resolved": true})).unwrap();
    s.execute("cell.set", json!({"cell": "D2", "input": "4"})).unwrap();
    s.execute("review.newNote", json!({"cell": "D2", "text": "a note", "author": "Ed"})).unwrap();
    s.execute("review.newComment", json!({"cell": "F2", "text": "other thread", "author": "Ann Bo (ann)"})).unwrap();
    let thread = comment(&s, "B2").unwrap();
    (s, thread)
}

fn undo_len(s: &Session) -> usize {
    s.doc().unwrap().undo.len()
}

#[test]
fn pasting_a_note_or_thread_keeps_the_thread_already_there() {
    for what in ["all", "comments"] {
        for from in ["D2", "F2"] {
            let (mut s, thread) = seeded();
            let copied = comment(&s, from).unwrap();
            // Positive control for the read: the same paste onto an empty cell writes the comment.
            s.execute("selection.set", json!({"range": from})).unwrap();
            s.execute("edit.copy", json!({})).unwrap();
            s.execute("edit.pasteSpecial", json!({"what": what, "at": "H5"})).unwrap();
            let pasted = comment(&s, "H5").unwrap();
            assert_eq!(pasted.id != copied.id, copied.threaded, "a copied thread is another one (card 580)");
            assert_eq!(Comment { id: copied.id.clone(), ..pasted }, copied, "{what} from {from}: pasted onto an empty cell");
            // Onto the thread's cell: the thread stays exactly as it was; the copy stays at home.
            s.execute("edit.pasteSpecial", json!({"what": what, "at": "B2"})).unwrap();
            assert_eq!(comment(&s, "B2").as_ref(), Some(&thread), "{what} from {from}: the thread is kept");
            assert_eq!(comment(&s, from).as_ref(), Some(&copied), "{what} from {from}: the copied comment stays");
            if what == "all" && from == "D2" {
                assert_eq!(super::v(&s, "B2"), gridcraft_core::Value::number(4.0), "the cell's contents are still pasted");
            }
        }
    }
}

#[test]
fn moving_a_note_onto_a_thread_is_refused_and_keeps_both() {
    for how in ["cut", "drag"] {
        let (mut s, thread) = seeded();
        let note = comment(&s, "D2").unwrap();
        let undo = undo_len(&s);
        let r = if how == "cut" {
            s.execute("selection.set", json!({"range": "D2"})).unwrap();
            s.execute("edit.cut", json!({})).unwrap();
            s.execute("edit.pasteSpecial", json!({"what": "all", "at": "B2"}))
        } else {
            s.execute("range.move", json!({"range": "D2", "to": "B2", "overwrite": true}))
        };
        let err = r.map(|_| ()).expect_err("a note moved onto a thread");
        assert_eq!(err.to_string(), THREAD_IN_THE_WAY, "{how}");
        assert_eq!(comment(&s, "B2").as_ref(), Some(&thread), "{how}: the thread is kept");
        assert_eq!(comment(&s, "D2").as_ref(), Some(&note), "{how}: the note stays at home");
        assert_eq!(super::v(&s, "D2"), gridcraft_core::Value::number(4.0), "{how}: nothing moved");
        assert_eq!(undo_len(&s), undo, "{how}: a refusal leaves nothing to undo");
        // Positive control: the same move onto an empty cell moves the note and can be undone.
        let r = if how == "cut" {
            s.execute("selection.set", json!({"range": "D2"})).unwrap();
            s.execute("edit.cut", json!({})).unwrap();
            s.execute("edit.pasteSpecial", json!({"what": "all", "at": "H5"}))
        } else {
            s.execute("range.move", json!({"range": "D2", "to": "H5", "overwrite": true}))
        };
        r.unwrap();
        assert_eq!(comment(&s, "H5").as_ref(), Some(&note), "{how}: moved onto an empty cell");
        assert_eq!(comment(&s, "D2"), None, "{how}: the move takes the note along");
        assert_eq!(undo_len(&s), undo + 1, "{how}");
    }
}

#[test]
fn moving_a_thread_onto_a_thread_is_refused_and_a_value_move_keeps_it() {
    let (mut s, thread) = seeded();
    let other = comment(&s, "F2").unwrap();
    let err = s.execute("range.move", json!({"range": "F2", "to": "B2", "overwrite": true})).map(|_| ()).expect_err("thread onto thread");
    assert_eq!(err.to_string(), THREAD_IN_THE_WAY);
    assert_eq!((comment(&s, "B2"), comment(&s, "F2")), (Some(thread.clone()), Some(other)));
    // A plain value moved onto the thread's cell: the value goes in, the thread stays.
    s.execute("cell.set", json!({"cell": "J9", "input": "7"})).unwrap();
    s.execute("range.move", json!({"range": "J9", "to": "B2", "overwrite": true})).unwrap();
    assert_eq!(super::v(&s, "B2"), gridcraft_core::Value::number(7.0));
    assert_eq!(comment(&s, "B2"), Some(thread.clone()), "the thread is kept");
    // A block moving over itself takes its own thread along: B2's thread moves to B3.
    s.execute("range.move", json!({"range": "B2:B3", "to": "B3", "overwrite": true})).unwrap();
    assert_eq!((comment(&s, "B3"), comment(&s, "B2")), (Some(thread), None));
}
