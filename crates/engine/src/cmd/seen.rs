//! Deleting notes and comments only as the person saw them (StarSheets card 580). Every command
//! that deletes them asks [`judge`]. Where it runs first it answers with `seen`: what it was about,
//! each with a mark of its words. That goes along to wherever the command runs again: what was
//! changed or written there since stays, the rest goes, and [`Session::kept`] tells.

use gridcraft_core::CellRef;
use gridcraft_model::{Comment, Sheet, threads::threads_mark};
use serde_json::{Map, Value as Json, json};

use crate::{KeptComments, Session};

/// How `seen` names one: a thread by its id, wherever rows took it; a note by its cell.
fn key(at: &CellRef, c: &Comment) -> String {
    if c.threaded { c.id.clone() } else { at.a1() }
}

/// What a delete does.
pub(super) struct Judged {
    /// For the answer of the command.
    pub seen: Json,
    /// The cells whose note or comment stays, in order.
    pub stay: Vec<CellRef>,
    /// Whether any goes.
    pub any: bool,
}

/// Judges a delete of the notes and comments of `sheet` that `about` names. `was`: the words of the
/// note the person emptied; only that note goes. Notes what stays in [`Session::kept`].
pub(super) fn judge(s: &mut Session, p: &Json, sheet: usize, was: Option<&str>, about: impl Fn(&CellRef, &Comment) -> bool) -> crate::Result<Judged> {
    let none = || Judged { seen: json!({ "seen": {} }), stay: Vec::new(), any: false };
    let d = s.doc()?;
    let Some(sh) = d.wb.sheet(sheet) else { return Ok(none()) };
    let marks = |sh: &Sheet| -> Map<String, Json> {
        sh.comments.iter().filter(|(at, c)| about(at, c)).map(|(at, c)| (key(at, c), json!(threads_mark([c])))).collect()
    };
    let seen = match p.get("seen") {
        Some(Json::Object(seen)) => seen.clone(),
        // Nothing that can be read: nothing was seen.
        Some(_) => Map::new(),
        None => {
            // A menu was open while something arrived: the person chose for what stood there before.
            let shown = s.looked_at.as_ref().and_then(|wb| {
                let same = |by_name: bool| wb.sheets.iter().find(|x| if by_name { x.name == sh.name } else { x.uid.get() == sh.uid.get() });
                same(false).or_else(|| same(true))
            });
            marks(shown.map_or(sh, |x| x))
        }
    };
    let (mut cells, mut any, mut known) = (Vec::new(), false, 0usize);
    for (at, c) in sh.comments.iter().filter(|(at, c)| about(at, c)) {
        let as_seen = seen.get(&key(at, c)).and_then(Json::as_str) == Some(threads_mark([c]).as_str());
        if as_seen && was.is_none_or(|was| !c.threaded && c.text == was) {
            any = true;
            continue;
        }
        // A note somebody commented on is a thread now; the person deleted a note.
        let was_note = seen.contains_key(&at.a1());
        known += usize::from(was_note || seen.contains_key(&key(at, c)));
        cells.push((*at, was_note || !c.threaded));
    }
    let stay = cells.iter().map(|(at, _)| *at).collect();
    if !cells.is_empty() {
        let kept = KeptComments { sheet: sh.name.clone(), cells, gone: seen.len().saturating_sub(known) };
        s.kept = Some(kept);
    }
    Ok(Judged { seen: json!({ "seen": seen }), stay, any })
}
