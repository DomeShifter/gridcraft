//! StarSheets card 113 slice 2b: right-clicking a cell that holds a comment thread used to offer
//! "Edit note" and "Delete note" (the Google Sheets cell menu). Edit note wrote a note over the
//! thread, replies and all; Delete note deleted the thread. A cell keeps one comment, so the note
//! rows are left out on a thread's cell; a note's cell keeps them.

use egui::{Event, Modifiers, PointerButton, Pos2};
use egui_kittest::kittest::Queryable as _;
use gridcraft_engine::Session;
use gridcraft_engine::core::CellRef;
use gridcraft_ui_egui::{SheetApp, grid::Geo};
use serde_json::json;

fn harness(sheets: bool) -> egui_kittest::Harness<'static, SheetApp> {
    let mut session = Session::new();
    session.new_workbook();
    session.execute("review.newComment", json!({"cell": "B2", "text": "is 148 right?", "author": "Maya Lee (maya)"})).unwrap();
    session.execute("review.replyComment", json!({"cell": "B2", "text": "yes", "author": "Sam Ode (sam)"})).unwrap();
    session.execute("review.newNote", json!({"cell": "D2", "text": "a note", "author": "Ed"})).unwrap();
    session.execute("selection.set", json!({"cell": "A1"})).unwrap();
    let mut h = crate::support::stepped_harness(session);
    h.state_mut().ui.sheets_keys = sheets;
    h.run_steps(2);
    h
}

fn center(h: &egui_kittest::Harness<'_, SheetApp>, cell: &str) -> Pos2 {
    let app = h.state();
    let sheet = app.session.active().unwrap().wb.active().unwrap();
    let geo = Geo::new(sheet, app.grid.rect.unwrap(), app.view().scroll);
    geo.cell_rect(sheet, CellRef::parse(cell).unwrap()).center()
}

/// Opens the cell menu on `cell` and returns which of the note rows it shows.
fn note_rows(h: &mut egui_kittest::Harness<'_, SheetApp>, cell: &str) -> Vec<&'static str> {
    h.state_mut().grid.context_menu = None;
    h.run_steps(2);
    let pos = center(h, cell);
    h.input_mut().events.push(Event::PointerMoved(pos));
    for pressed in [true, false] {
        h.input_mut().events.push(Event::PointerButton { pos, button: PointerButton::Secondary, pressed, modifiers: Modifiers::NONE });
        h.run_steps(2);
    }
    assert!(h.state().grid.context_menu.is_some(), "the cell menu opens on {cell}");
    // "Cut" is in every cell menu: the read below sees the menu's rows.
    h.get_by_label("Cut");
    ["Insert note", "Edit note", "Delete note", "New Note"].into_iter().filter(|l| h.query_by_label(l).is_some()).collect()
}

fn thread(h: &egui_kittest::Harness<'_, SheetApp>) -> gridcraft_engine::model::Comment {
    h.state().session.active().unwrap().wb.active().unwrap().comments[&CellRef::parse("B2").unwrap()].clone()
}

#[test]
fn a_comment_threads_cell_menu_offers_no_note_rows() {
    let mut h = harness(true);
    let before = thread(&h);
    assert_eq!(note_rows(&mut h, "D2"), ["Edit note", "Delete note"], "a note's cell");
    assert_eq!(note_rows(&mut h, "C5"), ["Insert note"], "an empty cell");
    assert_eq!(note_rows(&mut h, "B2"), Vec::<&str>::new(), "a thread's cell");
    assert_eq!(thread(&h), before);
    // Excel's cell menu: New Note is left out on a thread's cell too.
    let mut h = harness(false);
    assert_eq!(note_rows(&mut h, "C5"), ["New Note"]);
    assert_eq!(note_rows(&mut h, "B2"), Vec::<&str>::new());
}
