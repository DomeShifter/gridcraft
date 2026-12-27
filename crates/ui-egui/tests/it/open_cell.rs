//! A command chosen while a cell is being typed in (StarSheets card 674): the text goes into its
//! own cell first, or stays in the open box. It is never put elsewhere, replaced or dropped.

use egui::{Event, Key, Modifiers};
use gridcraft_engine::core::CellRef;
use gridcraft_ui_egui::{KEEPS_OPEN_CELL, SheetApp};
use serde_json::{Value, json};

type Harness = egui_kittest::Harness<'static, SheetApp>;

fn book() -> gridcraft_engine::Session {
    let mut s = crate::support::blank_session();
    for (r, name) in ["Pears", "Apples", "Quinces", "Dates"].iter().enumerate() {
        s.execute("cell.set", json!({"cell": format!("A{}", r + 1), "input": name})).unwrap();
        s.execute("cell.set", json!({"cell": format!("B{}", r + 1), "input": format!("={}*2", r + 1)})).unwrap();
    }
    s.execute("selection.set", json!({"cell": "D3"})).unwrap();
    s
}

fn typing(text: &str) -> Harness {
    let mut h = crate::support::harness(book(), 4);
    letters(&mut h, text);
    assert_eq!(open(&h).as_deref(), Some(text), "the cell is open");
    h
}

fn letters(h: &mut Harness, text: &str) {
    for c in text.chars() {
        h.input_mut().events.push(Event::Text(c.to_string()));
        h.run_steps(1);
    }
    h.run_steps(2);
}

fn press(h: &mut Harness, key: Key, modifiers: Modifiers) {
    for pressed in [true, false] {
        h.input_mut().events.push(Event::Key { key, physical_key: Some(key), pressed, repeat: false, modifiers });
        h.run_steps(1);
    }
    h.run_steps(2);
}

fn open(h: &Harness) -> Option<String> {
    h.state().editor.as_ref().map(|e| e.text.clone())
}

fn cell(app: &SheetApp, a1: &str) -> String {
    app.session.active().unwrap().wb.active().unwrap().input_text(CellRef::parse(a1).unwrap())
}

fn all(app: &SheetApp) -> Vec<String> {
    (1..=12).flat_map(|r| ["A", "B", "C", "D", "E"].map(|c| cell(app, &format!("{c}{r}")))).collect()
}

fn undo_steps(h: &Harness) -> usize {
    h.state().session.active().unwrap().undo.len()
}

#[test]
fn no_command_that_keeps_the_cell_open_moves_cells() {
    // Enough of everything for most commands to run.
    let params = json!({"range": "A1:B2", "color": "#ff0000", "size": 20, "width": 60, "height": 30, "name": "Arial", "font": "Arial",
        "format": "0.00", "style": {"font": {"bold": true}}, "sheet": 0, "scale": 1.0, "zoom": 1.0, "percent": 90, "value": true,
        "on": true, "angle": 45, "data": "{}", "preset": "all", "row": 2, "col": 2, "text": "x"});
    let mut ran = 0;
    for id in KEEPS_OPEN_CELL {
        for p in [params.clone(), json!({})] {
            let mut app = crate::common::app(book());
            app.begin_edit(Some("half".into()), false);
            let before = all(&app);
            ran += usize::from(app.run(id, p).is_ok());
            assert_eq!(all(&app), before, "{id} is on the list and moved or changed cells");
            let left = app.editor.as_ref().map_or("", |e| e.text.as_str());
            let names = matches!(*id, "formulas.useInFormula" | "formulas.pasteName") && left.starts_with("half");
            assert!(left == "half" || names, "{id} is on the list and closed or changed the cell: {left:?}");
        }
    }
    assert!(ran > KEEPS_OPEN_CELL.len(), "only {ran} runs went through: this looks at nothing");
}

#[test]
fn a_command_that_is_not_listed_enters_the_text_first() {
    for (id, p, at) in [
        ("home.insertRows", json!({"row": 1, "count": 1}), "D4"),
        ("home.insertSheet", json!({}), ""),
        ("a.command.nobody.listed", json!({}), "D3"),
    ] {
        let mut h = typing("Plums");
        let _ = h.state_mut().run(id, p);
        h.run_steps(2);
        assert_eq!(open(&h), None, "{id}");
        if !at.is_empty() {
            let found: Vec<usize> = all(h.state()).iter().enumerate().filter(|(_, v)| *v == "Plums").map(|(i, _)| i).collect();
            assert_eq!(found.len(), 1, "{id}: once, and not lost");
        }
    }
}

#[test]
fn half_a_formula_stays_and_nothing_runs() {
    let mut h = typing("=A1*");
    let (before, steps) = (all(h.state()), undo_steps(&h));
    assert!(h.state_mut().run("home.insertSheet", json!({})).is_err());
    assert_eq!(open(&h).as_deref(), Some("=A1*"));
    assert_eq!(all(h.state()), before);
    assert_eq!(undo_steps(&h), steps);
    assert_eq!(h.state().session.active().unwrap().wb.sheets.len(), 1);
    assert!(h.state().message.is_some(), "it says why");
}

#[test]
fn a_locked_or_a_parked_cell_keeps_its_text_and_nothing_runs() {
    let mut h = typing("Plums");
    h.state_mut().session.execute("review.protectSheet", json!({})).unwrap();
    assert!(h.state_mut().run("home.insertSheet", json!({})).is_err());
    assert_eq!(open(&h).as_deref(), Some("Plums"), "locked while it was open");

    let mut h = typing("Plums");
    h.state_mut().editor.as_mut().unwrap().sheet_uid = 0;
    assert!(h.state_mut().run("home.insertSheet", json!({})).is_err());
    assert_eq!(open(&h).as_deref(), Some("Plums"), "its cell is gone");
    assert_eq!(h.state().session.active().unwrap().wb.sheets.len(), 1);
}

#[test]
fn undo_and_redo_work_in_the_open_cell_only() {
    let mut h = typing("Plums");
    let steps = undo_steps(&h);
    h.state_mut().run("edit.undo", Value::Null).unwrap();
    h.run_steps(4);
    let left = open(&h).expect("the cell stays open");
    assert!(left.len() < 5, "Undo took typing back: {left}");
    h.state_mut().run("edit.redo", Value::Null).unwrap();
    h.run_steps(4);
    assert_eq!(open(&h).as_deref(), Some("Plums"));
    for _ in 0..6 {
        h.state_mut().run("edit.undo", Value::Null).unwrap();
        h.run_steps(3);
    }
    assert_eq!(undo_steps(&h), steps, "the sheet's own undo was not used");
    assert_eq!(cell(h.state(), "B4"), "=4*2");
}

#[test]
fn the_undo_of_a_cell_does_not_bring_back_the_cell_before() {
    let mut h = typing("Plums");
    press(&mut h, Key::Enter, Modifiers::NONE);
    letters(&mut h, "x");
    for _ in 0..8 {
        press(&mut h, Key::Z, Modifiers::COMMAND);
        assert!(!open(&h).unwrap_or_default().contains("Pl"), "text of another cell: {:?}", open(&h));
    }
}

#[test]
fn sum_goes_into_an_open_formula_and_never_over_text() {
    let mut h = typing("=1+");
    h.state_mut().run("formulas.autoSum", json!({})).unwrap();
    assert_eq!(open(&h).as_deref(), Some("=1+SUM()"));

    let mut h = typing("Plums");
    assert!(h.state_mut().run("formulas.autoSum", json!({})).is_err());
    assert_eq!((open(&h), cell(h.state(), "D3").as_str()), (None, "Plums"));
    assert!(h.state().message.as_ref().is_some_and(|m| m.1.contains("empty cell")));
}

#[test]
fn a_program_leaves_the_open_cell_as_it_is() {
    let mut h = typing("=1+");
    h.state_mut().run_beside("home.insertSheet", json!({})).unwrap();
    assert_eq!(open(&h).as_deref(), Some("=1+"));
}

#[test]
fn a_late_paste_only_goes_where_it_was_asked_for() {
    let mut h = typing("Plums");
    assert!(!h.state_mut().paste_answer("late".into()), "nothing was asked for");
    assert_eq!(open(&h).as_deref(), Some("Plums"));
}
