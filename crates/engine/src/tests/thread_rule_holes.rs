//! StarSheets card 400 (c): the holes a review found in the thread rule. A copy of a thread never
//! stands in for the original, Undo and Redo keep what other people wrote since, a new display
//! name is an edit and no delete, and a refusal leaves the clipboard, the recording and a macro
//! being debugged as they were.

use std::sync::Arc;

use gridcraft_core::CellRef;
use gridcraft_model::Comment;
use serde_json::{Value as Json, json};

use super::s;
use crate::{EngineError, Session, ThreadRule};

const D1: &str = "2026-12-20T09:12:00Z";
const D2: &str = "2026-12-21T10:00:00Z";
const OTHERS: &str = "Not yours.";
const REPLIED: &str = "Someone replied.";
const BOB: &str = "Bob (bob)";
const ANN: &str = "Ann (ann)";

fn at(a: &str) -> CellRef {
    CellRef::parse(a).unwrap()
}

fn thread(s: &Session, a: &str) -> Option<Comment> {
    s.doc().unwrap().wb.active().unwrap().comments.get(&at(a)).cloned().filter(|c| c.threaded)
}

fn replies(s: &Session, a: &str) -> Vec<String> {
    thread(s, a).unwrap().replies.into_iter().map(|(_, t)| t).collect()
}

/// StarSheets' rule for the signed-in "bob", whatever name he shows: a commenter deletes an own
/// thread nobody else has replied to; someone who can edit deletes any.
fn bobs() -> ThreadRule {
    let own = |a: &str| a.ends_with("(bob)");
    Arc::new(move |c: &Comment, commenting| match () {
        _ if !commenting => Ok(()),
        _ if !own(&c.author) => Err(OTHERS.into()),
        _ if c.replies.iter().any(|(a, _)| !own(a)) => Err(REPLIED.into()),
        _ => Ok(()),
    })
}

/// A rule that refuses Ann's threads to everyone, commenter or not.
fn not_anns() -> ThreadRule {
    Arc::new(|c: &Comment, _| if c.author == ANN { Err(OTHERS.into()) } else { Ok(()) })
}

fn commenter(s: &mut Session) {
    s.read_only = true;
    s.comment_only = true;
    s.thread_rule = Some(bobs());
}

fn new(s: &mut Session, cell: &str, text: &str, author: &str, date: Option<&str>) {
    let mut p = json!({"cell": cell, "text": text, "author": author});
    if let Some(d) = date {
        p["date"] = json!(d);
    }
    s.execute("review.newComment", p).unwrap();
}

fn reply(s: &mut Session, cell: &str, text: &str, author: &str) {
    s.execute("review.replyComment", json!({"cell": cell, "text": text, "author": author})).unwrap();
}

fn copy_to(s: &mut Session, from: &str, to: &str) {
    s.execute("selection.set", json!({"range": from})).unwrap();
    s.execute("edit.copy", json!({})).unwrap();
    s.execute("edit.pasteSpecial", json!({"what": "all", "at": to})).unwrap();
    let (copy, was) = (thread(s, to).unwrap(), thread(s, from).unwrap());
    assert_ne!(copy.id, was.id, "and is another one (card 580)");
    assert_eq!(Comment { id: was.id.clone(), ..copy }, was, "the copy carries the thread");
}

/// Another person's change arrives, as StarSheets' `sync::apply_cmd` applies it: no rule, not
/// view only, and this session's own history stays as it was.
fn arrives(s: &mut Session, id: &str, params: Json) {
    let (read_only, rule) = (std::mem::take(&mut s.read_only), s.thread_rule.take());
    let (undo, redo) = s.doc().map(|d| (d.undo.clone(), d.redo.clone())).unwrap();
    s.execute(id, params).unwrap();
    let d = s.doc_mut().unwrap();
    (d.undo, d.redo) = (undo, redo);
    (s.read_only, s.thread_rule) = (read_only, rule);
}

fn refused(s: &mut Session, id: &str, params: Json, cell: &str, why: &str) {
    let wb = s.doc().unwrap().wb.clone();
    let err = s.execute(id, params).expect_err(id).to_string();
    assert!(err.contains(&format!("The comment in cell {cell} on Sheet1 was kept.")) && err.contains(why), "{id}: {err}");
    assert_eq!(s.doc().unwrap().wb, wb, "{id} changed the workbook");
}

// ---------------------------------------------------------------- (1) copies

#[test]
fn a_copy_elsewhere_does_not_stand_in_for_the_original() {
    let mut s = s();
    new(&mut s, "A2", "Is this right?", BOB, Some(D1));
    copy_to(&mut s, "A2", "C5");
    reply(&mut s, "A2", "No", ANN);
    commenter(&mut s);
    // The copy has no reply of Ann's: the original does, and stays.
    refused(&mut s, "review.deleteComment", json!({"cell": "A2"}), "A2", REPLIED);
    // Control: the copy is Bob's own and nobody replied there.
    s.execute("review.deleteComment", json!({"cell": "C5"})).unwrap();
    assert!(thread(&s, "C5").is_none());
    assert_eq!(replies(&s, "A2"), ["No"]);
}

#[test]
fn a_copy_that_moves_into_the_deleted_cell_does_not_stand_in_for_it() {
    // The rule refuses a thread Ann replied to, whoever asks.
    let rule: ThreadRule = Arc::new(|c: &Comment, _| if c.replies.is_empty() { Ok(()) } else { Err(REPLIED.into()) });
    let mut s = s();
    new(&mut s, "A2", "Is this right?", BOB, Some(D1));
    copy_to(&mut s, "A2", "A3");
    reply(&mut s, "A2", "No", ANN);
    s.thread_rule = Some(rule);
    refused(&mut s, "home.deleteRows", json!({"rows": "2:2"}), "A2", REPLIED);
    // Control: deleting the copy's row is no delete of the original.
    s.execute("home.deleteRows", json!({"rows": "3:3"})).unwrap();
    assert_eq!(replies(&s, "A2"), ["No"]);
}

#[test]
fn a_thread_that_lost_a_reply_is_not_the_same_thread() {
    // One command deletes the original and moves its copy, without Ann's reply, into its cell.
    crate::register_test_command("test.swapsInTheCopy", |s, _| {
        s.execute("review.deleteComment", json!({"cell": "A2"}))?;
        s.execute("range.move", json!({"range": "C5", "to": "A2", "overwrite": true}))
    });
    // One command drops the replies where they are.
    crate::register_test_command("test.dropsReplies", |s, _| {
        let sheet = Arc::make_mut(&mut s.doc_mut()?.wb).sheet_mut(0).unwrap();
        sheet.comments.get_mut(&at("A2")).unwrap().replies.clear();
        Ok(Json::Null)
    });
    for id in ["test.swapsInTheCopy", "test.dropsReplies"] {
        let mut s = s();
        new(&mut s, "A2", "Is this right?", BOB, Some(D1));
        copy_to(&mut s, "A2", "C5");
        reply(&mut s, "A2", "No", ANN);
        // Control: with every delete allowed, the command does take the reply away.
        let mut free = super::s();
        free.doc_mut().unwrap().wb = s.doc().unwrap().wb.clone();
        free.execute(id, json!({})).unwrap();
        assert_eq!(replies(&free, "A2"), [""; 0], "{id}");
        s.thread_rule = Some(Arc::new(|c: &Comment, _| if c.replies.is_empty() { Ok(()) } else { Err(REPLIED.into()) }));
        refused(&mut s, id, json!({}), "A2", REPLIED);
    }
}

#[test]
fn a_refusal_names_the_thread_that_would_go_not_its_copy() {
    let mut s = s();
    new(&mut s, "A2", "Is this right?", ANN, Some(D1));
    copy_to(&mut s, "A2", "A3");
    copy_to(&mut s, "A2", "A5");
    s.thread_rule = Some(not_anns());
    // Identical copies: rows below move up, so by content alone the last one looks gone.
    refused(&mut s, "home.deleteRows", json!({"rows": "2:2"}), "A2", OTHERS);
    refused(&mut s, "home.deleteRows", json!({"rows": "3:3"}), "A3", OTHERS);
    refused(&mut s, "review.deleteComment", json!({"cell": "A5"}), "A5", OTHERS);
}

// ---------------------------------------------------------------- (2) Undo and Redo

#[test]
fn undo_and_redo_keep_a_thread_that_arrived_since() {
    let mut s = s();
    new(&mut s, "A2", "Total?", ANN, Some(D1));
    commenter(&mut s);
    new(&mut s, "B2", "Mine", BOB, Some(D1));
    arrives(&mut s, "review.newComment", json!({"cell": "C3", "text": "New", "author": ANN, "date": D2}));
    let anns = thread(&s, "C3").unwrap();
    s.execute("edit.undo", json!({})).unwrap();
    assert!(thread(&s, "B2").is_none(), "Undo takes back Bob's own thread");
    assert_eq!(thread(&s, "C3").as_ref(), Some(&anns));
    assert!(thread(&s, "A2").is_some());
    arrives(&mut s, "review.newComment", json!({"cell": "C4", "text": "Newer", "author": ANN, "date": D2}));
    s.execute("edit.redo", json!({})).unwrap();
    assert_eq!(thread(&s, "B2").unwrap().text, "Mine", "Redo brings it back");
    assert_eq!(thread(&s, "C3").as_ref(), Some(&anns));
    assert_eq!(thread(&s, "C4").unwrap().text, "Newer");
}

#[test]
fn undo_and_redo_keep_what_others_wrote_in_a_thread_since() {
    let mut s = s();
    new(&mut s, "A2", "Total?", ANN, Some(D1));
    commenter(&mut s);
    reply(&mut s, "A2", "Bob's", BOB);
    arrives(&mut s, "review.replyComment", json!({"cell": "A2", "text": "Ann's", "author": ANN, "date": D2}));
    arrives(&mut s, "review.newComment", json!({"cell": "A2", "text": "Total for May?"}));
    s.execute("edit.undo", json!({})).unwrap();
    assert_eq!(replies(&s, "A2"), ["Ann's"], "only Bob's own reply goes");
    let c = thread(&s, "A2").unwrap();
    assert_eq!((c.text.as_str(), c.dates.last().map(String::as_str)), ("Total for May?", Some(D2)), "Ann's words and date stay");
    s.execute("edit.redo", json!({})).unwrap();
    assert_eq!(replies(&s, "A2"), ["Ann's", "Bob's"]);
    assert_eq!(thread(&s, "A2").unwrap().text, "Total for May?");
}

#[test]
fn an_undo_that_could_only_drop_someone_elses_words_is_refused() {
    // Ann replied to Bob's new thread: the thread is all the undo would take back.
    let mut s = s();
    commenter(&mut s);
    new(&mut s, "B2", "Mine", BOB, Some(D1));
    arrives(&mut s, "review.replyComment", json!({"cell": "B2", "text": "Yes", "author": ANN}));
    refused(&mut s, "edit.undo", json!({}), "B2", REPLIED);
    assert_eq!(s.doc().unwrap().undo.len(), 1, "the step is still there");

    // Bob deleted his thread and Ann started one in that cell: both can't be there.
    let mut s = super::s();
    commenter(&mut s);
    new(&mut s, "B2", "Mine", BOB, Some(D1));
    s.execute("review.deleteComment", json!({"cell": "B2"})).unwrap();
    arrives(&mut s, "review.newComment", json!({"cell": "B2", "text": "Ann's", "author": ANN, "date": D2}));
    refused(&mut s, "edit.undo", json!({}), "B2", OTHERS);

    // Nor when the same Undo takes back more: Bob's old thread would go without a word.
    let mut s = super::s();
    commenter(&mut s);
    new(&mut s, "B2", "Mine", BOB, Some(D1));
    s.execute("review.deleteComment", json!({"cell": "B2"})).unwrap();
    new(&mut s, "D4", "Mine too", BOB, Some(D2));
    arrives(&mut s, "review.newComment", json!({"cell": "B2", "text": "Ann's", "author": ANN, "date": D2}));
    refused(&mut s, "edit.undo", json!({"steps": 2}), "B2", OTHERS);

    // The sheet Ann commented on is not in the older copy.
    let mut s = super::s();
    commenter(&mut s);
    new(&mut s, "B2", "Mine", BOB, Some(D1));
    arrives(&mut s, "home.insertSheet", json!({}));
    let wb = s.doc().unwrap().wb.clone();
    let (i, name) = wb.sheets.iter().enumerate().find(|(_, sh)| sh.name != "Sheet1").map(|(i, sh)| (i, sh.name.clone())).unwrap();
    wb.set_active_sheet(i);
    arrives(&mut s, "review.newComment", json!({"cell": "D4", "text": "Ann's", "author": ANN, "date": D2}));
    let wb = s.doc().unwrap().wb.clone();
    let err = s.execute("edit.undo", json!({})).expect_err("no such sheet").to_string();
    assert!(err.contains(&format!("cell D4 on {name}")), "{err}");
    assert_eq!(s.doc().unwrap().wb, wb);
}

#[test]
fn someone_who_can_edit_undoes_as_before() {
    let mut s = s();
    s.thread_rule = Some(bobs());
    let before = s.doc().unwrap().wb.clone();
    new(&mut s, "B2", "Mine", BOB, Some(D1));
    reply(&mut s, "B2", "Yes", ANN);
    s.execute("edit.undo", json!({"steps": 2})).unwrap();
    assert_eq!(s.doc().unwrap().wb, before);
}

#[test]
fn a_kept_thread_reaches_the_sync_log_and_stays_inside_the_grid() {
    let mut s = s();
    Arc::make_mut(&mut s.doc_mut().unwrap().wb).sheet_mut(0).unwrap().grid_rows = Some(5);
    commenter(&mut s);
    new(&mut s, "B2", "Mine", BOB, Some(D1));
    // Someone adds rows and comments on one of them.
    Arc::make_mut(&mut s.doc_mut().unwrap().wb).sheet_mut(0).unwrap().grid_rows = Some(20);
    arrives(&mut s, "review.newComment", json!({"cell": "A15", "text": "Ann's", "author": ANN, "date": D2}));
    s.sync_log = Some(Vec::new());
    s.execute("edit.undo", json!({})).unwrap();
    assert!(thread(&s, "A15").is_some() && thread(&s, "B2").is_none());
    let wb = &s.doc().unwrap().wb;
    assert!(wb.sheets[0].row_count() >= 15, "the kept thread's row is on the sheet");
    let step = s.sync_log.as_ref().unwrap().last().unwrap();
    assert!(Arc::ptr_eq(&step.after, wb), "the step ends where the workbook is");
}

// ---------------------------------------------------------------- (3) a new display name

#[test]
fn an_edit_under_a_new_display_name_is_no_delete() {
    for date in [Some(D1), None] {
        let mut s = s();
        new(&mut s, "A2", "Is this right?", BOB, date);
        reply(&mut s, "A2", "No", ANN);
        commenter(&mut s);
        s.execute("review.newComment", json!({"cell": "A2", "text": "Is that right?", "author": "Robert (bob)"}))
            .unwrap_or_else(|e| panic!("{date:?}: {e}"));
        let c = thread(&s, "A2").unwrap();
        assert_eq!((c.author.as_str(), c.text.as_str(), c.replies.len()), ("Robert (bob)", "Is that right?", 1));
        // It stays his to edit, and still not to delete.
        refused(&mut s, "review.deleteComment", json!({"cell": "A2"}), "A2", REPLIED);
        // Undo gives the old name and words back.
        s.execute("edit.undo", json!({})).unwrap();
        assert_eq!(thread(&s, "A2").unwrap().author, BOB);
        assert_eq!(replies(&s, "A2"), ["No"]);
    }
}

#[test]
fn nobody_puts_their_name_on_someone_elses_thread() {
    for date in [Some(D1), None] {
        let mut s = s();
        new(&mut s, "A2", "Is this right?", ANN, date);
        commenter(&mut s);
        refused(&mut s, "review.newComment", json!({"cell": "A2", "text": "Mine now", "author": BOB}), "A2", OTHERS);
    }
}

// ---------------------------------------------------------------- (4), (5) what a refusal leaves

/// Ann's thread on A2, values in A1 and A3; the rule refuses her thread to an editor too.
fn guarded() -> Session {
    let mut s = s();
    s.execute("cell.set", json!({"cell": "A1", "input": "one"})).unwrap();
    s.execute("cell.set", json!({"cell": "A3", "input": "three"})).unwrap();
    new(&mut s, "A2", "Is this right?", ANN, Some(D1));
    s.thread_rule = Some(not_anns());
    s
}

#[test]
fn a_refused_row_or_column_delete_keeps_the_cut_cells() {
    for (id, p) in [("home.deleteRows", json!({"rows": "2:2"})), ("home.deleteColumns", json!({"cols": "A:A"}))] {
        let mut s = guarded();
        s.execute("selection.set", json!({"range": "A3"})).unwrap();
        s.execute("edit.cut", json!({})).unwrap();
        refused(&mut s, id, p, "A2", OTHERS);
        assert!(s.clipboard.as_ref().is_some_and(|c| c.cut), "{id}: the cut is still waiting");
        s.execute("edit.pasteSpecial", json!({"what": "all", "at": "C1"})).unwrap();
        assert_eq!(super::v(&s, "C1").display(), "three", "{id}: and pastes");
    }
}

#[test]
fn a_refused_command_leaves_the_recording_whole() {
    let mut s = guarded();
    s.start_recording();
    s.execute("cell.set", json!({"cell": "B1", "input": "kept"})).unwrap();
    refused(&mut s, "home.deleteRows", json!({"rows": "2:2"}), "A2", OTHERS);
    // A group rolled back later takes back its own step (the steps' numbers are still right).
    let g = s.group_begin("Group").unwrap();
    s.execute("cell.set", json!({"cell": "B2", "input": "rolled back"})).unwrap();
    s.group_rollback(g).unwrap();
    s.execute("cell.set", json!({"cell": "B3", "input": "last"})).unwrap();
    let steps: Vec<Json> = s.stop_recording().unwrap().steps.into_iter().map(|st| st.params["cell"].clone()).collect();
    assert_eq!(steps, [json!("B1"), json!("B3")]);
    // A full recording counts the steps it had no room for: a refused one is none.
    s.start_recording();
    s.recorder.as_mut().unwrap().dropped = 3;
    refused(&mut s, "home.deleteRows", json!({"rows": "2:2"}), "A2", OTHERS);
    assert_eq!(s.recorder.as_ref().unwrap().dropped, 3);
}

#[test]
fn a_refused_command_leaves_the_person_where_they_were() {
    crate::register_test_command("test.looksAwayThenRemoves", |s, _| {
        let d = s.doc_mut()?;
        d.wb.set_active_sheet(1);
        d.sheet_selections.clear();
        Arc::make_mut(&mut d.wb).sheet_mut(0).unwrap().comments.clear();
        Ok(Json::Null)
    });
    let mut s = guarded();
    let d = s.doc_mut().unwrap();
    Arc::make_mut(&mut d.wb).sheets.push(Arc::new(gridcraft_model::Sheet::blank("Other")));
    d.sheet_selections = vec![crate::Selection::at(at("B7"))];
    refused(&mut s, "test.looksAwayThenRemoves", json!({}), "A2", OTHERS);
    let d = s.doc().unwrap();
    assert_eq!((d.wb.active_sheet(), d.sheet_selections.len()), (0, 1));
}

#[test]
fn a_refused_debugger_step_leaves_the_run_where_it_was() {
    // The delete is the middle step (the run goes on after it) or the last (the run ends with it).
    for last in [false, true] {
        let mut s = guarded();
        let mut steps = vec![
            json!({"command": "cell.set", "params": {"cell": "C1", "input": "ran"}}),
            json!({"command": "home.deleteRows", "params": {"rows": "2:2"}}),
        ];
        if !last {
            steps.push(json!({"command": "cell.set", "params": {"cell": "C5", "input": "after"}}));
        }
        let m = crate::macros::parse_macro(&json!({"name": "M", "output": {"onConflict": "overwrite"}, "steps": steps})).unwrap();
        let d = s.doc_mut().unwrap();
        Arc::make_mut(&mut d.wb).macros.push(m);
        let undo = d.undo.len();
        s.execute("macro.debug", json!({"name": "M"})).unwrap();
        s.execute("macro.debug", json!({"action": "step"})).unwrap();
        refused(&mut s, "macro.debug", json!({"action": "step"}), "A2", OTHERS);
        let st = s.execute("macro.debug", json!({"action": "state"})).unwrap();
        assert_eq!((&st["state"], &st["current"]["step"], &st["executed"]), (&json!("paused"), &json!("2"), &json!(1)), "last: {last}");
        // Its undo group is still open: other edits wait, and Stop makes one step of the run.
        let r = s.execute("cell.set", json!({"cell": "A1", "input": "x"}));
        assert!(matches!(&r, Err(EngineError::Disabled(..))), "{r:?}");
        s.execute("macro.debug", json!({"action": "stop", "keep": true})).unwrap();
        assert_eq!(super::v(&s, "C1").display(), "ran");
        assert_eq!(s.doc().unwrap().undo.len(), undo + 1);
        s.execute("edit.undo", json!({})).unwrap();
        assert_eq!(super::v(&s, "C1").display(), "");
        assert!(thread(&s, "A2").is_some());
    }
}

#[test]
fn a_command_that_fails_after_removing_a_thread_is_judged_too() {
    crate::register_test_command("test.removesThenFails", |s, _| {
        let sheet = Arc::make_mut(&mut s.doc_mut()?.wb).sheet_mut(0).unwrap();
        sheet.comments.clear();
        Err(EngineError::Other("late".into()))
    });
    let mut s = guarded();
    refused(&mut s, "test.removesThenFails", json!({}), "A2", OTHERS);
    // Allowed: the command's own error is the one reported.
    s.thread_rule = Some(Arc::new(|_, _| Ok(())));
    let err = s.execute("test.removesThenFails", json!({})).expect_err("fails").to_string();
    assert!(err.contains("late"), "{err}");
}

// ---------------------------------------------------------------- (6) cost

#[test]
fn the_rule_copies_no_history_for_a_query() {
    let mut s = guarded();
    super::HISTORY_COPIES.with(|n| n.set(0));
    for _ in 0..100 {
        s.execute("cell.get", json!({"cell": "A1"})).unwrap();
    }
    assert_eq!(super::HISTORY_COPIES.with(|n| n.get()), 0);
    s.execute("cell.set", json!({"cell": "A1", "input": "x"})).unwrap();
    assert!(super::HISTORY_COPIES.with(|n| n.get()) >= 1, "a command that can change it copies it");
}

/// The rule's cost on 5,000 threads and a full history, each command with and without the rule
/// in turn. Run in a release build: `cargo test --release -p gridcraft-engine --lib
/// the_rules_cost -- --ignored --nocapture`.
#[test]
#[ignore = "a measurement, for a release build on an idle machine"]
#[allow(clippy::disallowed_methods)] // reads the clock; never runs on wasm
fn the_rules_cost_with_5000_threads() {
    let mut s = s();
    let sheet = Arc::make_mut(&mut s.doc_mut().unwrap().wb).sheet_mut(0).unwrap();
    for i in 0..5000u32 {
        let c = Comment {
            author: ANN.into(),
            text: format!("Is the total in row {i} right?"),
            replies: vec![(BOB.into(), "Yes, checked".into())],
            threaded: true,
            resolved: false,
            visible: false,
            dates: vec![format!("2026-12-20T{:02}:{:02}:{:02}Z", i / 3600, i / 60 % 60, i % 60)],
            note_box: None,
            id: String::new(),
        };
        sheet.comments.insert(CellRef::new(i, 3), c);
    }
    for i in 0..100 {
        s.execute("cell.set", json!({"cell": "A1", "input": format!("{i}")})).unwrap();
    }
    let mut n = 0u32;
    for id in ["cell.set", "cell.get", "selection.set", "home.deleteRows"] {
        let mut times = [Vec::new(), Vec::new()];
        for i in 0..80 {
            let on = i % 2 == 1;
            s.thread_rule = on.then(not_anns);
            n += 1;
            let p = match id {
                "selection.set" => json!({"range": "B2"}),
                "home.deleteRows" => json!({"rows": "5500:5500"}),
                _ => json!({"cell": "A1", "input": format!("v{n}")}),
            };
            let t = std::time::Instant::now();
            s.execute(id, p).unwrap();
            times[usize::from(on)].push(t.elapsed().as_secs_f64() * 1000.0);
        }
        let q = |v: &mut Vec<f64>| {
            v.sort_by(f64::total_cmp);
            (v[v.len() / 4], v[v.len() / 2], v[v.len() * 3 / 4])
        };
        let (off, on) = (q(&mut times[0]), q(&mut times[1]));
        println!(
            "COST {id}: no rule {:.3} ms ({:.3}-{:.3}), rule {:.3} ms ({:.3}-{:.3}), +{:.3}",
            off.1,
            off.0,
            off.2,
            on.1,
            on.0,
            on.2,
            on.1 - off.1
        );
    }
}
