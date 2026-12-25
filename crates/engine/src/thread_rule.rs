//! Who may delete a comment thread (StarSheets card 400). Every path that removes a thread
//! (Review › Delete Comment, the Comments pane, Clear All, Clear Comments and Notes, deleting
//! rows or columns, Remove Duplicates, a script) runs a command; [`execute_checked`] compares the
//! workbook's threads before and after a top-level command and asks the host's [`ThreadRule`]
//! about each thread that is gone. One refusal puts back what the command changed (the workbook,
//! the selection, the history, the clipboard, the journal, the recording and a macro being
//! debugged) and returns the rule's words with the cell named.
//!
//! A thread is still there when the workbook after the command has one that began the same way
//! (the same id, author and first date or, with no date, author and words) and still holds every reply. Each
//! thread there stands for one thread only, looked for first where the cell went (rows deleted
//! above it, say), so a copy elsewhere never stands in for the original. A reply, Resolve, new
//! words in a dated thread and a move remove nothing. A thread whose author changed in place is
//! an edit when the rule lets this person take away its first entry (their own thread, under a
//! new display name), and a delete otherwise.
//!
//! Undo and Redo bring back an older copy of the workbook, which lacks what other people wrote
//! since (live editing): [`keep`] puts back every thread and reply the rule would not let this
//! person delete, and refuses only when nothing else would be undone or a thread has no place.

use std::borrow::Cow;
use std::collections::HashMap;
use std::sync::Arc;

use gridcraft_core::CellRef;
use gridcraft_formula::adjust::{Edit, adjust};
use gridcraft_formula::{Anchor, Expr, RefKind, Reference, SheetSel};
use gridcraft_model::{Comment, Workbook};
use serde_json::Value as Json;

use crate::macros::debug::Debugger;
use crate::{Clipboard, EngineError, HistoryEntry, OpenGroup, Result, Selection, Session};

/// The host's rule: may this session delete `thread`? The flag is [`Session::commenting`]. `Err`
/// carries the words to show. It is also asked about a thread without its replies (whose is its
/// first entry?) and about one reply as if it were a thread (whose is that reply?).
pub type ThreadRule = Arc<dyn Fn(&Comment, bool) -> std::result::Result<(), String> + Send + Sync>;

/// Why a commenting session with no [`ThreadRule`] deletes no thread (it fails closed).
pub const THREAD_DELETE_REFUSED: &str = "Only people who can change this spreadsheet can delete comments.";

/// The rule as this session asks it: with none set, a commenting session may delete nothing and
/// any other session everything.
struct Asker<'a> {
    rule: Option<&'a ThreadRule>,
    commenting: bool,
}

impl Asker<'_> {
    fn ask(&self, c: &Comment) -> std::result::Result<(), String> {
        match self.rule {
            Some(rule) => rule(c, self.commenting),
            None if self.commenting => Err(THREAD_DELETE_REFUSED.to_string()),
            None => Ok(()),
        }
    }
    /// About the thread's first entry alone.
    fn ask_first(&self, c: &Comment) -> std::result::Result<(), String> {
        self.ask(&Comment { replies: Vec::new(), dates: c.dates.first().cloned().into_iter().collect(), ..c.clone() })
    }
    /// About one reply.
    fn ask_reply(&self, (author, text): &(String, String)) -> std::result::Result<(), String> {
        let thread = Comment {
            author: author.clone(),
            text: text.clone(),
            replies: Vec::new(),
            threaded: true,
            resolved: false,
            visible: false,
            dates: Vec::new(),
            note_box: None,
            id: String::new(),
        };
        self.ask(&thread)
    }
}

/// Why one thread was kept: its sheet, its cell and the rule's words.
struct Kept {
    sheet: String,
    cell: CellRef,
    why: String,
}

impl Kept {
    fn words(self) -> String {
        format!("The comment in cell {} on {} was kept. {}", self.cell.a1(), self.sheet, self.why)
    }
}

/// When the thread was begun ("" = unknown).
fn begun(c: &Comment) -> &str {
    c.dates.first().map_or("", String::as_str)
}

/// Which thread it is, and how it began (see the module notes).
fn key(c: &Comment) -> (&str, &str, &str) {
    match begun(c) {
        "" => (&c.id, &c.author, &c.text),
        d => (&c.id, &c.author, d),
    }
}

/// Every thread an edit made or copied gets an id of its own (card 580); one that was there keeps
/// its own, also where the `edits` moved its cell.
pub(crate) fn name_threads(before: &Workbook, after: &mut Workbook, edits: &[(String, Edit)]) {
    let as_before = |sh: &Arc<gridcraft_model::Sheet>| {
        !sh.comments.values().any(|c| c.threaded)
            || before.sheets.iter().any(|b| Arc::ptr_eq(b, sh) || (b.uid.get() == sh.uid.get() && b.comments == sh.comments))
    };
    if after.sheets.iter().all(as_before) {
        return;
    }
    let twins = twins(before, after);
    let mut home = HashMap::new();
    for (sh, twin) in before.sheets.iter().zip(&twins) {
        for (cell, c) in sh.comments.iter().filter(|(_, c)| c.threaded) {
            if let Some(place) = twin.zip(follow(*cell, &sh.name, edits)) {
                home.insert(c.id.clone(), place);
            }
        }
    }
    gridcraft_model::threads::name_threads(after, &home);
}

/// Whether `now` holds every reply of `was`, in the same order.
fn holds_replies(was: &Comment, now: &Comment) -> bool {
    let mut rest = now.replies.iter();
    was.replies.iter().all(|r| rest.any(|x| x == r))
}

/// A thread and where it is (sheet index, cell).
struct At<'a> {
    sheet: usize,
    cell: CellRef,
    c: &'a Comment,
}

/// The sheet of `after` that each sheet of `before` became: by identity, else by name.
fn twins(before: &Workbook, after: &Workbook) -> Vec<Option<usize>> {
    let mut free: Vec<bool> = vec![true; after.sheets.len()];
    let mut out = vec![None; before.sheets.len()];
    for by_name in [false, true] {
        for (twin, sh) in out.iter_mut().zip(&before.sheets).filter(|(t, _)| t.is_none()) {
            let found =
                after.sheets.iter().zip(&free).position(|(x, free)| *free && if by_name { x.name == sh.name } else { x.uid.get() == sh.uid.get() });
            if let Some(i) = found {
                free[i] = false;
                *twin = Some(i);
            }
        }
    }
    out
}

/// Where `cell` of `sheet` went by the command's structural edits (rows deleted above it…);
/// `None` when it was deleted or left the sheet.
fn follow(cell: CellRef, sheet: &str, edits: &[(String, Edit)]) -> Option<CellRef> {
    edits.iter().filter(|(target, _)| target == sheet).try_fold(cell, |at, (target, e)| {
        let a = Anchor { row: at.row, col: at.col, row_abs: false, col_abs: false };
        match adjust(Expr::Ref(Reference { sheet: SheetSel::Current, kind: RefKind::Cell(a) }), target, target, e) {
            Expr::Ref(Reference { sheet: SheetSel::Current, kind: RefKind::Cell(a) }) => Some(a.cell()),
            _ => None,
        }
    })
}

/// The threads of two versions of a workbook, each of `before` with the one of `after` it became.
/// Threads on sheets whose comments are equal in both are left out: they are all still there.
struct Pairs<'a> {
    before: Vec<At<'a>>,
    after: Vec<At<'a>>,
    /// For each of `before`: its cell's place in the later version, and its thread there.
    place: Vec<Option<(usize, CellRef)>>,
    to: Vec<Option<usize>>,
    /// Which of `after` stand for no thread yet, and all of them by place.
    free: Vec<bool>,
    at: HashMap<(usize, CellRef), usize>,
    twins: Vec<Option<usize>>,
}

impl<'a> Pairs<'a> {
    fn new(before: &'a Workbook, after: &'a Workbook, edits: &[(String, Edit)]) -> Pairs<'a> {
        let twins = twins(before, after);
        let (mut skip, mut skip_after) = (vec![false; before.sheets.len()], vec![false; after.sheets.len()]);
        for (i, twin) in twins.iter().enumerate() {
            if let Some(j) = *twin
                && (Arc::ptr_eq(&before.sheets[i], &after.sheets[j]) || before.sheets[i].comments == after.sheets[j].comments)
            {
                (skip[i], skip_after[j]) = (true, true);
            }
        }
        let threads = |wb: &'a Workbook, skip: &[bool]| -> Vec<At<'a>> {
            let sheets = wb.sheets.iter().enumerate().filter(|(i, _)| !skip[*i]);
            sheets.flat_map(|(sheet, sh)| sh.comments.iter().filter(|(_, c)| c.threaded).map(move |(cell, c)| At { sheet, cell: *cell, c })).collect()
        };
        let (from, to) = (threads(before, &skip), threads(after, &skip_after));
        let place = from.iter().map(|x| Some((twins[x.sheet]?, follow(x.cell, &before.sheets[x.sheet].name, edits)?))).collect();
        let at = to.iter().enumerate().map(|(j, a)| ((a.sheet, a.cell), j)).collect();
        let mut pairs = Pairs { to: vec![None; from.len()], free: vec![true; to.len()], before: from, after: to, place, at, twins };
        pairs.in_place(|x, a| key(x) == key(a) && holds_replies(x, a));
        pairs.anywhere(|x, a| x.text == a.text && x.replies == a.replies);
        pairs.anywhere(holds_replies);
        pairs
    }

    /// The thread of `after` where thread `i` should be, unless it stands for another one.
    fn there(&self, i: usize) -> Option<usize> {
        self.place[i].and_then(|p| self.at.get(&p).copied()).filter(|j| self.free[*j])
    }

    fn join(&mut self, i: usize, j: usize) {
        self.to[i] = Some(j);
        self.free[j] = false;
    }

    /// Pairs the threads left with the one in their place that is the `same`.
    fn in_place(&mut self, same: impl Fn(&Comment, &Comment) -> bool) {
        for i in 0..self.before.len() {
            if self.to[i].is_none()
                && let Some(j) = self.there(i).filter(|j| same(self.before[i].c, self.after[*j].c))
            {
                self.join(i, j);
            }
        }
    }

    /// Pairs the threads left with one that began the same way and is the `same`, wherever it is.
    fn anywhere(&mut self, same: impl Fn(&Comment, &Comment) -> bool) {
        let mut by_key: HashMap<(&'a str, &'a str, &'a str), Vec<usize>> = HashMap::new();
        for (j, a) in self.after.iter().enumerate().filter(|(j, _)| self.free[*j]) {
            by_key.entry(key(a.c)).or_default().push(j);
        }
        for i in 0..self.before.len() {
            let x = self.before[i].c;
            if self.to[i].is_none()
                && let Some(left) = by_key.get_mut(&key(x))
                && let Some(n) = left.iter().position(|j| same(x, self.after[*j].c))
            {
                let j = left.remove(n);
                self.join(i, j);
            }
        }
    }
}

/// The first thread of `before` that is gone in `after` (the command made `edits`) and that the
/// rule refuses to let go.
fn refusal(before: &Workbook, after: &Workbook, edits: &[(String, Edit)], asker: &Asker) -> Option<Kept> {
    let pairs = Pairs::new(before, after, edits);
    pairs.before.iter().enumerate().filter(|(i, _)| pairs.to[*i].is_none()).find_map(|(i, x)| {
        // The same thread in place with another author or, undated, other words: an edit, which
        // takes away its first entry only.
        let edited = pairs.there(i).is_some_and(|j| begun(x.c) == begun(pairs.after[j].c) && holds_replies(x.c, pairs.after[j].c));
        let why = if edited { asker.ask_first(x.c) } else { asker.ask(x.c) }.err()?;
        Some(Kept { sheet: before.sheets[x.sheet].name.clone(), cell: x.cell, why })
    })
}

/// `back` (what Undo or Redo brought back) with everything in the threads of `now` that the rule
/// would not let this person delete: a thread `back` lacks goes in its cell of `now`; in one it
/// has, another person's words and replies stay as they are in `now`. `None`: nothing to keep.
/// `Err`: a thread has no place there, or keeping a thread or a reply leaves the workbook as it
/// was. When only words would differ, the undone step is what changed them (each step changed
/// something), so they go back as the step had them.
fn keep(now: &Workbook, back: &Workbook, asker: &Asker) -> std::result::Result<Option<Workbook>, Kept> {
    let mut pairs = Pairs::new(now, back, &[]);
    // `back` may lack replies made since, or hold older words.
    pairs.in_place(|x, a| {
        let same_replies = !x.replies.is_empty() && !a.replies.is_empty() && (holds_replies(x, a) || holds_replies(a, x));
        key(x) == key(a) || begun(x) == begun(a) && (!begun(x).is_empty() || same_replies)
    });
    pairs.anywhere(|_, _| true);
    let mut lost: Option<Kept> = None;
    let mut puts: Vec<(usize, CellRef, Comment)> = Vec::new();
    for (i, x) in pairs.before.iter().enumerate() {
        let Err(why) = asker.ask(x.c) else { continue };
        let kept = Kept { sheet: now.sheets[x.sheet].name.clone(), cell: x.cell, why };
        let old = pairs.to[i].map(|j| &pairs.after[j]);
        let put = match old {
            Some(a) => (a.sheet, a.cell, merged(x.c, a.c, asker)),
            None => match pairs.twins[x.sheet].filter(|j| !back.sheets[*j].comments.contains_key(&x.cell)) {
                Some(j) => (j, x.cell, Cow::Borrowed(x.c)),
                None => return Err(kept),
            },
        };
        if back.sheets[put.0].comments.get(&put.1) != Some(put.2.as_ref()) {
            puts.push((put.0, put.1, put.2.into_owned()));
            if !old.is_some_and(|a| holds_replies(x.c, a.c)) {
                lost.get_or_insert(kept);
            }
        }
    }
    if puts.is_empty() {
        return Ok(None);
    }
    let mut out = back.clone();
    for (sheet, cell, c) in puts {
        if let Some(sh) = out.sheet_mut(sheet) {
            sh.comments.insert(cell, c);
            if cell.row >= sh.row_count() || cell.col >= sh.col_count() {
                sh.fit_grid_to_content();
            }
        }
    }
    if out != *now { Ok(Some(out)) } else { lost.map_or(Ok(None), Err) }
}

/// Thread `back` (an older or undone version of `now`) with what other people wrote in `now`.
fn merged<'a>(now: &Comment, back: &'a Comment, asker: &Asker) -> Cow<'a, Comment> {
    if (&now.author, &now.text, &now.replies, &now.dates) == (&back.author, &back.text, &back.replies, &back.dates) {
        return Cow::Borrowed(back);
    }
    let date = |c: &Comment, i: usize| c.dates.get(i).cloned().unwrap_or_default();
    let mut extra: Vec<usize> = (0..back.replies.len()).collect();
    let mut replies: Vec<((String, String), String)> = Vec::new();
    for (i, r) in now.replies.iter().enumerate() {
        let held = extra.iter().position(|j| back.replies[*j] == *r);
        if let Some(n) = held {
            extra.remove(n);
        }
        if held.is_some() || asker.ask_reply(r).is_err() {
            replies.push((r.clone(), date(now, i + 1)));
        }
    }
    replies.extend(extra.into_iter().map(|j| (back.replies[j].clone(), date(back, j + 1))));
    let first = if asker.ask_first(now).is_ok() { back } else { now };
    let mut dates: Vec<String> = std::iter::once(date(first, 0)).chain(replies.iter().map(|(_, d)| d.clone())).collect();
    // As they are written: no entry after the last known date.
    dates.truncate(dates.iter().rposition(|d| !d.is_empty()).map_or(0, |n| n + 1));
    let out = Comment {
        author: first.author.clone(),
        text: first.text.clone(),
        replies: replies.into_iter().map(|(r, _)| r).collect(),
        dates,
        ..back.clone()
    };
    if out == *back { Cow::Borrowed(back) } else { Cow::Owned(out) }
}

/// The session as it was before a command, for putting it back after a refusal.
struct Before {
    uid: u64,
    wb: Arc<Workbook>,
    sheet: usize,
    selection: Selection,
    sheet_selections: Vec<Selection>,
    undo: Vec<HistoryEntry>,
    redo: Vec<HistoryEntry>,
    revision: u64,
    clipboard: Option<Clipboard>,
    groups: Vec<OpenGroup>,
    debug: Option<Debugger>,
    journal: usize,
    sync: Option<usize>,
    requests: usize,
    /// Where the recording was, and how many steps it had dropped.
    recorded: Option<((u64, u64), usize)>,
}

impl Before {
    fn of(s: &Session) -> Option<Before> {
        let d = s.active()?;
        #[cfg(test)]
        crate::tests::HISTORY_COPIES.with(|n| n.set(n.get().saturating_add(1)));
        Some(Before {
            uid: d.uid,
            wb: d.wb.clone(),
            sheet: d.wb.active_sheet(),
            selection: d.selection.clone(),
            sheet_selections: d.sheet_selections.clone(),
            undo: d.undo.clone(),
            redo: d.redo.clone(),
            revision: d.revision,
            clipboard: s.clipboard.clone(),
            groups: s.groups.clone(),
            debug: s.macro_debug.as_ref().map(Debugger::copy),
            journal: s.journal.len(),
            sync: s.sync_log.as_ref().map(Vec::len),
            requests: s.ui_requests.len(),
            recorded: s.recorder.as_ref().map(|r| (r.mark(), r.dropped)),
        })
    }

    fn put_back(self, s: &mut Session) {
        if let Some(d) = s.docs.iter_mut().find(|d| d.uid == self.uid) {
            d.wb = self.wb;
            d.wb.set_active_sheet(self.sheet);
            d.selection = self.selection;
            d.sheet_selections = self.sheet_selections;
            d.undo = self.undo;
            d.redo = self.redo;
            d.revision = self.revision;
            d.calc.rebuild(&d.wb);
        }
        s.clipboard = self.clipboard;
        s.groups = self.groups;
        s.macro_debug = self.debug;
        s.truncate_journal(self.journal);
        if let (Some(log), Some(n)) = (s.sync_log.as_mut(), self.sync) {
            log.truncate(n);
        }
        s.ui_requests.truncate(self.requests);
        if let (Some(rec), Some((mark, dropped))) = (s.recorder.as_mut(), self.recorded) {
            rec.cut_back(mark, self.uid);
            rec.dropped = dropped;
        }
    }
}

/// Runs a top-level command, then undoes it all if it removed a thread the rule refuses. Undo and
/// Redo keep such threads instead ([`keep`]). A query changes nothing, and with no thread in the
/// workbook there is none to remove: both run as they are.
pub(crate) fn execute_checked(s: &mut Session, id: &str, params: Json) -> Result<Json> {
    let query = crate::find_command(id).is_some_and(|c| !c.journal && !c.undoable);
    let has_thread = |wb: &Workbook| wb.sheets.iter().any(|sh| sh.comments.values().any(|c| c.threaded));
    if query || !s.active().is_some_and(|d| has_thread(&d.wb)) {
        return s.execute_unchecked(id, params);
    }
    let Some(before) = Before::of(s) else { return s.execute_unchecked(id, params) };
    // The structural edits the command makes, so each thread is looked for where its cell went.
    let logged = s.active_mut().and_then(|d| d.edits.replace(Vec::new()));
    let result = s.execute_unchecked(id, params);
    let Some(d) = s.docs.iter_mut().find(|d| d.uid == before.uid) else { return result };
    let edits = std::mem::replace(&mut d.edits, logged).unwrap_or_default();
    // Whoever was listening hears of them too.
    if let Some(log) = d.edits.as_mut() {
        log.extend(edits.iter().cloned());
    }
    let now = d.wb.clone();
    if Arc::ptr_eq(&now, &before.wb) {
        return result;
    }
    let asker = Asker { rule: s.thread_rule.as_ref(), commenting: s.read_only && s.comment_only };
    let kept = if matches!(id, "edit.undo" | "edit.redo") {
        match keep(&before.wb, &now, &asker) {
            Ok(None) => return result,
            Ok(Some(wb)) => {
                let wb = Arc::new(wb);
                // The step a live host reads ends where the command now does.
                if let Some(step) = s.sync_log.as_mut().and_then(|l| l.last_mut()).filter(|st| Arc::ptr_eq(&st.after, &now)) {
                    step.after = wb.clone();
                }
                // Comments are no part of the calculation: its graph still fits.
                if let Some(d) = s.docs.iter_mut().find(|d| d.uid == before.uid) {
                    d.wb = wb;
                }
                return result;
            }
            Err(kept) => kept,
        }
    } else {
        // A command that failed is judged too: it may have changed the workbook before it did.
        match refusal(&before.wb, &now, &edits, &asker) {
            None => return result,
            Some(kept) => kept,
        }
    };
    before.put_back(s);
    Err(EngineError::Disabled(id.to_string(), kept.words()))
}
