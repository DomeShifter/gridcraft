//! Who may delete a comment thread (StarSheets card 400). Every path that removes a thread
//! (Review › Delete Comment, the Comments pane, Clear All, Clear Comments and Notes, deleting
//! rows or columns, Remove Duplicates, a script) runs a command; [`execute_checked`] compares the
//! workbook's threads before and after a top-level command and asks the host's [`ThreadRule`]
//! about each thread that is gone. One refusal puts the workbook, its history and the journal back
//! as they were and returns the rule's words with the cell named.
//!
//! A thread is the same thread while its author and first date stay (or, with no date, its author
//! and words): a reply, Resolve, an edit of a dated thread's words or a move to another cell or
//! sheet removes nothing.

use std::collections::HashMap;
use std::sync::Arc;

use gridcraft_core::CellRef;
use gridcraft_model::{Comment, Workbook};
use serde_json::Value as Json;

use crate::{EngineError, Result, Session};

/// The host's rule: may this session delete `thread`? The flag is [`Session::commenting`]. `Err`
/// carries the words to show.
pub type ThreadRule = Arc<dyn Fn(&Comment, bool) -> std::result::Result<(), String> + Send + Sync>;

/// Why a commenting session with no [`ThreadRule`] deletes no thread (it fails closed).
pub const THREAD_DELETE_REFUSED: &str = "Only people who can change this spreadsheet can delete comments.";

/// What identifies a thread across a command (see the module notes).
fn key(c: &Comment) -> (&str, &str) {
    match c.dates.first().filter(|d| !d.is_empty()) {
        Some(d) => (&c.author, d),
        None => (&c.author, &c.text),
    }
}

/// The threads of `before` that `after` no longer has: (sheet name, cell, thread), in sheet and
/// cell order.
pub fn removed<'a>(before: &'a Workbook, after: &Workbook) -> Vec<(&'a str, CellRef, &'a Comment)> {
    let threads = |wb: &Workbook| -> Vec<(usize, CellRef)> {
        wb.sheets.iter().enumerate().flat_map(|(i, sh)| sh.comments.iter().filter(|(_, c)| c.threaded).map(move |(at, _)| (i, *at))).collect()
    };
    let mut left: HashMap<(&str, &str), usize> = HashMap::new();
    for sh in &after.sheets {
        for c in sh.comments.values().filter(|c| c.threaded) {
            *left.entry(key(c)).or_default() += 1;
        }
    }
    let mut gone = Vec::new();
    for (i, at) in threads(before) {
        let sh = &before.sheets[i];
        let c = &sh.comments[&at];
        match left.get_mut(&key(c)) {
            Some(n) if *n > 0 => *n -= 1,
            _ => gone.push((sh.name.as_str(), at, c)),
        }
    }
    gone
}

/// The first thread removed from `before` in `after` that `rule` refuses (no rule: every one,
/// when `commenting`), as the words to show with its cell named.
pub fn refusal(before: &Workbook, after: &Workbook, rule: Option<&ThreadRule>, commenting: bool) -> Option<String> {
    removed(before, after).into_iter().find_map(|(sheet, at, c)| {
        let why = match rule {
            Some(rule) => rule(c, commenting).err()?,
            None if commenting => THREAD_DELETE_REFUSED.to_string(),
            None => return None,
        };
        Some(format!("The comment in cell {} on {sheet} was kept. {why}", at.a1()))
    })
}

/// Runs a top-level command, then undoes it all if it removed a thread the rule refuses.
pub(crate) fn execute_checked(s: &mut Session, id: &str, params: Json) -> Result<Json> {
    let snap = s.active().map(|d| (d.uid, d.wb.clone(), d.selection.clone(), d.undo.clone(), d.redo.clone(), d.revision));
    let lens = (s.journal.len(), s.sync_log.as_ref().map(Vec::len), s.ui_requests.len(), s.recorder.as_ref().map(|r| r.steps.len()));
    let result = s.execute_unchecked(id, params)?;
    let Some((uid, wb, selection, undo, redo, revision)) = snap else { return Ok(result) };
    let Some(now) = s.docs.iter().find(|d| d.uid == uid).map(|d| d.wb.clone()) else { return Ok(result) };
    if Arc::ptr_eq(&now, &wb) {
        return Ok(result);
    }
    let Some(why) = refusal(&wb, &now, s.thread_rule.as_ref(), s.commenting()) else { return Ok(result) };
    if let Some(d) = s.docs.iter_mut().find(|d| d.uid == uid) {
        d.wb = wb;
        d.selection = selection;
        d.undo = undo;
        d.redo = redo;
        d.revision = revision;
        d.calc.rebuild(&d.wb);
    }
    let (journal, sync, requests, recorded) = lens;
    s.truncate_journal(journal);
    if let (Some(log), Some(n)) = (s.sync_log.as_mut(), sync) {
        log.truncate(n);
    }
    s.ui_requests.truncate(requests);
    if let (Some(rec), Some(n)) = (s.recorder.as_mut(), recorded) {
        rec.steps.truncate(n);
    }
    Err(EngineError::Disabled(id.to_string(), why))
}
