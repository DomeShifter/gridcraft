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
    assert_eq!(entries(&on(&s, "C3").unwrap()), [("Note", "a note"), ("Ben", "first")]);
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

/// The thread's id, as a save holds it ("" = none).
fn id(s: &Session, a: &str) -> String {
    let c = serde_json::to_value(on(s, a).unwrap_or_else(|| panic!("nothing on {a}"))).unwrap();
    c["id"].as_str().unwrap_or("").to_string()
}

fn refused(s: &mut Session, id: &str, p: Json) -> String {
    s.execute(id, p).expect_err(id).to_string()
}

/// Two notes nobody signed, each made a thread by a comment of Ben's: no name or date tells them apart.
fn two_alike() -> Session {
    let mut s = s();
    for cell in ["B2", "B3"] {
        run(&mut s, "review.newNote", json!({"cell": cell, "text": "check this"}));
        run(&mut s, "review.newComment", json!({"cell": cell, "text": "why?", "author": "Ben"}));
    }
    s
}

#[test]
fn note_and_comment_threads_that_look_the_same_have_their_own_ids() {
    let mut s = two_alike();
    let (two, three) = (id(&s, "B2"), id(&s, "B3"));
    assert!(!two.is_empty() && !three.is_empty() && two != three, "{two} {three}");
    // Row 2 goes, and the other thread lies in its place: nothing meant for the first reaches it.
    run(&mut s, "home.deleteRows", json!({"rows": "2:2"}));
    assert_eq!(id(&s, "B2"), three, "it keeps its id where it moves");
    let before = on(&s, "B2");
    for (command, p) in [
        ("review.replyComment", json!({"cell": "B2", "text": "late", "author": "Ann", "of": two})),
        ("review.newComment", json!({"cell": "B2", "text": "late", "was": "check this", "of": two})),
        ("review.resolveComment", json!({"cell": "B2", "of": two})),
        ("review.deleteComment", json!({"cell": "B2", "of": two})),
    ] {
        let e = refused(&mut s, command, p);
        assert!(e.contains(crate::COMMENT_CHANGED), "{command}: {e}");
        assert_eq!(on(&s, "B2"), before, "{command}");
    }
    // Meant for the one that moved, under its old cell: it finds it.
    run(&mut s, "review.replyComment", json!({"cell": "B3", "text": "in time", "author": "Ann", "of": three}));
    assert_eq!(entries(&on(&s, "B2").unwrap()).last(), Some(&("Ann", "in time")));
    assert_eq!(id(&s, "B2"), three, "a reply changes nothing about it");
}

#[test]
fn note_and_comment_an_id_lasts_through_the_file_and_a_copy_gets_its_own() {
    let mut s = two_alike();
    // Written in since: its id can't be worked out again from what it says now.
    run(&mut s, "review.replyComment", json!({"cell": "B2", "text": "because", "author": "Ann"}));
    let ids = |wb: &gridcraft_model::Workbook| -> Vec<String> {
        wb.sheets
            .iter()
            .flat_map(|sh| sh.comments.values())
            .map(|c| serde_json::to_value(c).unwrap()["id"].as_str().unwrap_or("").to_string())
            .collect()
    };
    let mine = ids(&s.doc().unwrap().wb);
    assert!(mine.iter().all(|i| !i.is_empty()));
    let through = |wb: &gridcraft_model::Workbook| gridcraft_xlsx::read_xlsx(&gridcraft_xlsx::write_xlsx(wb).unwrap()).unwrap().0;
    let back = through(&s.doc().unwrap().wb);
    assert_eq!(ids(&back), mine);
    assert_eq!(ids(&through(&back)), mine, "and a second time");
    // Copied on the sheet, and with the sheet: the first keep theirs.
    run(&mut s, "edit.copy", json!({"range": "B2"}));
    run(&mut s, "edit.paste", json!({"at": "A1"}));
    run(&mut s, "sheet.move", json!({"copy": true, "to": 1}));
    let all = ids(&s.doc().unwrap().wb);
    assert_eq!(all.len(), 6, "{all:?}");
    assert_eq!(all.iter().collect::<std::collections::BTreeSet<_>>().len(), 6, "{all:?}");
    let first: Vec<String> = s.doc().unwrap().wb.sheets[0]
        .comments
        .iter()
        .filter(|(c, _)| c.col == 1)
        .map(|(_, c)| serde_json::to_value(c).unwrap()["id"].as_str().unwrap_or("").into())
        .collect();
    assert_eq!(first, mine);
    // Cut and pasted, or sorted with its row, it is the same thread.
    run(&mut s, "sheet.activate", json!({"sheet": 0}));
    run(&mut s, "edit.cut", json!({"range": "B3"}));
    run(&mut s, "edit.paste", json!({"at": "D9"}));
    assert_eq!(id(&s, "D9"), mine[1]);
}

/// The same commands in two copies of the workbook (a tab and the server) give the same ids.
#[test]
fn note_and_comment_everybody_gives_a_thread_the_same_id() {
    let (a, b) = (two_alike(), two_alike());
    assert_eq!((id(&a, "B2"), id(&a, "B3")), (id(&b, "B2"), id(&b, "B3")));
    assert!(!id(&a, "B2").is_empty());
}

/// Words stand under a person's name only when that person wrote exactly those words.
#[test]
fn note_and_comment_words_never_stand_under_somebody_elses_name() {
    let first = |write: &[Json]| {
        let mut s = with_note("Ann's words");
        for p in write {
            run(&mut s, "review.newNote", p.clone());
        }
        run(&mut s, "review.newComment", json!({"cell": "B2", "text": "hm", "author": "Cy"}));
        let c = on(&s, "B2").unwrap();
        (c.author, c.text)
    };
    let is = |a: &str, t: &str| (a.to_string(), t.to_string());
    assert_eq!(first(&[]), is("Ann", "Ann's words"));
    assert_eq!(first(&[json!({"cell": "B2", "text": "Ben's words", "was": "Ann's words"})]), is("Note", "Ben's words"));
    assert_eq!(first(&[json!({"cell": "B2", "text": "Ben's", "was": "", "author": "Ben"})]), is("Note", "Ann's words\n\nBen's"));
    assert_eq!(first(&[json!({"cell": "B2", "text": "Ann's words", "was": "Ann's words", "author": "Ben"})]), is("Ann", "Ann's words"));
    assert_eq!(first(&[json!({"cell": "B2", "text": "Ann again", "was": "Ann's words", "author": "Ann"})]), is("Ann", "Ann again"));
}

/// Deleted as the person saw it: with a reply that came meanwhile it stays, and `kept` tells.
#[test]
fn note_and_comment_a_thread_with_an_unseen_reply_is_not_deleted() {
    let mut s = two_alike();
    let seen = s.execute("review.deleteComment", json!({"cell": "B2"})).unwrap()["seen"].clone();
    assert_eq!(s.kept, None);
    run(&mut s, "edit.undo", json!({}));
    run(&mut s, "review.replyComment", json!({"cell": "B2", "text": "wait", "author": "Ann"}));
    let was = s.doc().unwrap().wb.clone();
    run(&mut s, "review.deleteComment", json!({"cell": "B2", "seen": seen}));
    assert_eq!(s.kept.take().map(|k| (k.cells, k.gone)), Some((vec![(at("B2"), false)], 0)));
    assert!(std::sync::Arc::ptr_eq(&was, &s.doc().unwrap().wb), "nothing to undo");
    assert_eq!(on(&s, "B2").unwrap().replies.len(), 2);
    run(&mut s, "edit.undo", json!({}));
    run(&mut s, "review.deleteComment", json!({"cell": "B2", "seen": seen}));
    assert_eq!(on(&s, "B2"), None, "as it was seen");
}

/// Something arrived while a menu was open: the delete is judged by what stood there before. And
/// what is told: which stayed, whether a note was deleted there, how many went.
#[test]
fn note_and_comment_a_delete_from_an_open_menu() {
    let mut s = with_note("mine");
    run(&mut s, "review.newNote", json!({"cell": "B3", "text": "old"}));
    s.looked_at = Some(s.doc().unwrap().wb.clone());
    run(&mut s, "review.newComment", json!({"cell": "B3", "text": "why?", "author": "Ben", "new": true}));
    run(&mut s, "review.deleteComment", json!({"range": "B2:B3"}));
    let kept = crate::KeptComments { sheet: "Sheet1".into(), cells: vec![(at("B3"), true)], gone: 1 };
    assert_eq!(s.kept.take(), Some(kept));
    assert_eq!((on(&s, "B2"), entries(&on(&s, "B3").unwrap()).len()), (None, 2));
    s.looked_at = None;
    run(&mut s, "review.deleteComment", json!({"range": "B2:B3"}));
    assert_eq!((on(&s, "B3"), s.kept.take()), (None, None));
}

/// Every way to delete, on notes and a comment that somebody changed, commented on or wrote since:
/// those stay, the others go, and one Undo brings those back.
#[test]
fn note_and_comment_a_delete_leaves_what_was_not_seen() {
    let make = || {
        let mut s = with_note("mine");
        for (cell, text) in [("B3", "changed"), ("B4", "commented on")] {
            run(&mut s, "review.newNote", json!({"cell": cell, "text": text, "author": "Ann"}));
        }
        run(&mut s, "review.newComment", json!({"cell": "B5", "text": "thread", "author": "Ann", "new": true}));
        s
    };
    for id in ["review.deleteComment", "edit.clearAll", "edit.clearComments"] {
        let mut s = make();
        s.sync_log = Some(Vec::new());
        run(&mut s, id, json!({"range": "B2:B6"}));
        assert!(s.doc().unwrap().wb.active().unwrap().comments.is_empty(), "{id}: as it was seen");
        let sent = s.sync_log.take().unwrap().remove(0).params;

        let mut there = make();
        run(&mut there, "review.newNote", json!({"cell": "B3", "text": "Ben's words", "was": "changed"}));
        run(&mut there, "review.newComment", json!({"cell": "B4", "text": "why?", "author": "Ben", "new": true}));
        run(&mut there, "review.replyComment", json!({"cell": "B5", "text": "wait", "author": "Ben"}));
        run(&mut there, "review.newNote", json!({"cell": "B6", "text": "new", "was": ""}));
        let before = there.doc().unwrap().wb.active().unwrap().comments.clone();
        run(&mut there, id, sent);
        let left: Vec<String> = there.doc().unwrap().wb.active().unwrap().comments.keys().map(CellRef::a1).collect();
        assert_eq!(left, ["B3", "B4", "B5", "B6"], "{id}");
        for cell in ["B3", "B4", "B5", "B6"] {
            assert_eq!(on(&there, cell).as_ref(), before.get(&at(cell)), "{id}: {cell} is as it was");
        }
        run(&mut there, "edit.undo", json!({}));
        assert_eq!(there.doc().unwrap().wb.active().unwrap().comments, before, "{id}: undone");
        // Seen now: a second delete takes them all.
        run(&mut there, "edit.redo", json!({}));
        run(&mut there, id, json!({"range": "B2:B6"}));
        assert!(there.doc().unwrap().wb.active().unwrap().comments.is_empty(), "{id}: a second time");
    }
}

/// A note put on a cell since the person cleared it, seeing none there.
#[test]
fn note_and_comment_clear_leaves_a_note_that_came_since() {
    let mut s = s();
    run(&mut s, "cell.set", json!({"cell": "B2", "input": "5"}));
    s.sync_log = Some(Vec::new());
    run(&mut s, "edit.clearAll", json!({"range": "B2"}));
    let sent = s.sync_log.take().unwrap().remove(0).params;
    let mut there = with_note("Ann's words");
    run(&mut there, "cell.set", json!({"cell": "B2", "input": "5"}));
    run(&mut there, "edit.clearAll", sent);
    assert_eq!(on(&there, "B2").map(|c| c.text).as_deref(), Some("Ann's words"));
    assert!(there.doc().unwrap().wb.active().unwrap().cell(at("B2")).is_none(), "the cell itself is cleared");
}

/// What a person can type into a note or a comment is the same after a save. (Characters that XML
/// can't hold, such as a bell, are left out of a comment.)
#[test]
fn note_and_comment_texts_are_the_same_after_a_save() {
    let texts = [
        " two spaces  in front and behind  ",
        "\ttab\tand\ttab",
        "line\nline\n\nline\n",
        "\n\nempty lines first",
        "Ben:\nwords",
        "Ben: words",
        "Ann:\nwords",
        "Ben:",
        "<b>&amp; \"quotes\" 'and'</b> ]]>",
        "_x0041_ and _x000D_",
        "=1+1",
        "'quoted",
        "\u{1F600} \u{5D0}\u{5D1} e\u{301} \u{200B}x",
        "a\u{A0}b\u{2028}c",
        "a\r\nb",
    ];
    let mut changed = Vec::new();
    for (i, text) in texts.iter().enumerate() {
        let mut s = s();
        run(&mut s, "review.newNote", json!({"cell": "A1", "text": text, "author": "Ben"}));
        run(&mut s, "review.newNote", json!({"cell": "A2", "text": text, "author": ""}));
        run(&mut s, "review.newComment", json!({"cell": "A3", "text": text, "author": "Ben"}));
        run(&mut s, "review.replyComment", json!({"cell": "A3", "text": text, "author": "Ann"}));
        let (back, _) = gridcraft_xlsx::read_xlsx(&gridcraft_xlsx::write_xlsx(&s.doc().unwrap().wb).unwrap()).unwrap();
        for cell in ["A1", "A2", "A3"] {
            let (was, now) = (on(&s, cell).unwrap(), back.active().unwrap().comments[&at(cell)].clone());
            if entries(&was) != entries(&now) {
                changed.push(format!("CHANGED {i} {cell} {:?} -> {:?}", entries(&was), entries(&now)));
            }
        }
    }
    assert!(changed.is_empty(), "{}", changed.join("\n"));
}
