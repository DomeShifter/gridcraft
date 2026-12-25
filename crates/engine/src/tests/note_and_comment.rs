//! StarSheets card 580: a cell has one place for a note or a comment thread (the .xlsx file has one
//! too), so what somebody writes there never takes the place of what somebody else wrote.

use gridcraft_core::CellRef;
use gridcraft_model::Comment;
use serde_json::{Value as Json, json};

use super::s;
use crate::Session;

const D1: &str = "2026-12-20T09:12:00Z";
const D2: &str = "2026-12-20T09:40:30Z";

fn at(a: &str) -> CellRef {
    CellRef::parse(a).unwrap()
}

fn on(s: &Session, a: &str) -> Option<Comment> {
    s.doc().unwrap().wb.active().unwrap().comments.get(&at(a)).cloned()
}

fn run(s: &mut Session, id: &str, p: Json) {
    s.execute(id, p).unwrap_or_else(|e| panic!("{id}: {e}"));
}

/// The author and text of the thread's entries.
fn entries(c: &Comment) -> Vec<(&str, &str)> {
    std::iter::once((c.author.as_str(), c.text.as_str())).chain(c.replies.iter().map(|(a, t)| (a.as_str(), t.as_str()))).collect()
}

fn with_note(text: &str) -> Session {
    let mut s = s();
    run(&mut s, "review.newNote", json!({"cell": "B2", "text": text, "author": "Ann"}));
    s
}

#[test]
fn note_and_comment_become_one_thread_and_undo_brings_the_note_back() {
    let mut s = with_note("a note");
    let note = on(&s, "B2").unwrap();
    run(&mut s, "review.newComment", json!({"cell": "B2", "text": "is that so?", "author": "Ben", "date": D1}));
    let c = on(&s, "B2").unwrap();
    assert!(c.threaded && !c.resolved);
    assert_eq!(entries(&c), [("Ann", "a note"), ("Ben", "is that so?")]);
    assert_eq!(c.dates, ["", D1], "the note has no date, the comment has its own");
    // Through the file and back.
    let (back, _) = gridcraft_xlsx::read_xlsx(&gridcraft_xlsx::write_xlsx(&s.doc().unwrap().wb).unwrap()).unwrap();
    let r = &back.active().unwrap().comments[&at("B2")];
    assert!(r.threaded);
    assert_eq!(entries(r), entries(&c));
    assert!(r.dates[0].is_empty() && r.dates[1].starts_with("2026-12-20T09:12:00"), "{:?}", r.dates);
    run(&mut s, "edit.undo", json!({}));
    assert_eq!(on(&s, "B2"), Some(note));
}

/// A reply sent to a thread that has become a note meanwhile is seen, not hidden behind the note.
#[test]
fn note_and_comment_a_reply_to_a_note_is_a_thread_too() {
    let mut s = with_note("a note");
    run(&mut s, "review.replyComment", json!({"cell": "B2", "text": "yes", "author": "Ben", "date": D1}));
    let c = on(&s, "B2").unwrap();
    assert!(c.threaded);
    assert_eq!(entries(&c), [("Ann", "a note"), ("Ben", "yes")]);
}

#[test]
fn note_and_comment_an_empty_note_and_one_without_a_name() {
    let mut s = with_note(" \n");
    run(&mut s, "review.newComment", json!({"cell": "B2", "text": "first", "author": "Ben", "date": D1}));
    assert_eq!(entries(&on(&s, "B2").unwrap()), [("Ben", "first")], "nothing was in it");
    // Written here without a name: the host's program name is nobody's.
    run(&mut s, "review.newNote", json!({"cell": "C3", "text": "a note"}));
    run(&mut s, "review.newComment", json!({"cell": "C3", "text": "first", "author": "Ben"}));
    assert_eq!(entries(&on(&s, "C3").unwrap()), [("Unknown", "a note"), ("Ben", "first")]);
}

/// Two people start a comment on the same cell; the second one arrives when the first is there.
#[test]
fn note_and_comment_a_second_new_comment_is_a_reply() {
    let mut s = s();
    run(&mut s, "review.newComment", json!({"cell": "B2", "text": "Ann's", "author": "Ann", "date": D1, "new": true}));
    run(&mut s, "review.newComment", json!({"cell": "B2", "text": "Ben's", "author": "Ben", "date": D2, "new": true}));
    let c = on(&s, "B2").unwrap();
    assert_eq!(entries(&c), [("Ann", "Ann's"), ("Ben", "Ben's")]);
    assert_eq!(c.dates, [D1, D2]);
}

/// An edit says what the words were: other words, no thread or a note there refuse it.
#[test]
fn note_and_comment_an_edit_of_changed_words_is_refused() {
    let mut s = s();
    run(&mut s, "review.newComment", json!({"cell": "B2", "text": "one", "author": "Ann", "date": D1}));
    run(&mut s, "review.newComment", json!({"cell": "B2", "text": "two", "was": "one"}));
    let c = on(&s, "B2").unwrap();
    assert_eq!(entries(&c), [("Ann", "two")]);
    let e = s.execute("review.newComment", json!({"cell": "B2", "text": "three", "was": "one"})).expect_err("changed").to_string();
    assert!(e.contains(crate::COMMENT_CHANGED), "{e}");
    assert_eq!(on(&s, "B2"), Some(c));
    assert!(s.execute("review.newComment", json!({"cell": "C3", "text": "three", "was": "one"})).is_err(), "deleted meanwhile");
    assert_eq!(on(&s, "C3"), None);
    run(&mut s, "review.newNote", json!({"cell": "D4", "text": "one"}));
    assert!(s.execute("review.newComment", json!({"cell": "D4", "text": "three", "was": "one"})).is_err(), "a note now");
    assert!(!on(&s, "D4").unwrap().threaded);
}

#[test]
fn note_and_comment_a_note_changed_meanwhile_keeps_both_texts() {
    let write = |now: &str, was: &str, mine: &str| {
        let mut s = with_note(now);
        run(&mut s, "review.newNote", json!({"cell": "B2", "text": mine, "was": was}));
        on(&s, "B2").unwrap().text
    };
    assert_eq!(write("one", "one", "mine"), "mine", "nobody was there meanwhile");
    assert_eq!(write("theirs", "one", "mine"), "theirs\n\nmine");
    assert_eq!(write("theirs", "", "mine"), "theirs\n\nmine", "both wrote a first note");
    assert_eq!(write("mine", "one", "mine"), "mine", "both wrote the same");
    assert_eq!(write("theirs", "one", "one"), "theirs", "mine is unchanged");
    assert_eq!(write(" ", "one", "mine"), "mine", "theirs is empty");
    // Deleted meanwhile: what was typed is stored.
    let mut s = s();
    run(&mut s, "review.newNote", json!({"cell": "B2", "text": "mine", "was": "one"}));
    assert_eq!(on(&s, "B2").unwrap().text, "mine");
}

#[test]
fn note_and_comment_deleting_a_note_changed_meanwhile_keeps_it() {
    let mut s = with_note("theirs");
    run(&mut s, "review.deleteComment", json!({"cell": "B2", "was": "one"}));
    assert_eq!(on(&s, "B2").unwrap().text, "theirs");
    run(&mut s, "review.deleteComment", json!({"cell": "B2", "was": "theirs"}));
    assert_eq!(on(&s, "B2"), None);
    // The same words, but a thread: not the note that was emptied.
    run(&mut s, "review.newComment", json!({"cell": "B2", "text": "one", "author": "Ben"}));
    run(&mut s, "review.deleteComment", json!({"cell": "B2", "was": "one"}));
    assert!(on(&s, "B2").is_some());
}
