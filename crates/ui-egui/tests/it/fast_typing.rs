//! Keys that arrive in the same frame as the one that opens the cell editor are not lost: fast
//! typing (or a slow frame) delivers several letters and the Enter or Tab that commits them in
//! one pass (StarSheets card 132: up to 9 letters per cell were dropped).

use egui::{Event, Key, Modifiers};
use gridcraft_engine::Session;
use gridcraft_engine::core::{CellRef, Value};
use gridcraft_ui_egui::SheetApp;
use serde_json::json;

type Harness = egui_kittest::Harness<'static, SheetApp>;

fn harness() -> Harness {
    let mut s = Session::new();
    s.new_workbook();
    s.execute("selection.set", json!({"cell": "B2"})).unwrap();
    crate::support::harness(s, 4)
}

fn press(k: Key) -> [Event; 2] {
    [
        Event::Key { key: k, physical_key: Some(k), pressed: true, repeat: false, modifiers: Modifiers::NONE },
        Event::Key { key: k, physical_key: Some(k), pressed: false, repeat: false, modifiers: Modifiers::NONE },
    ]
}

/// One frame's worth of typing: each letter's key press, its text and release, then `commit`.
fn burst(h: &mut Harness, text: &str, commit: Key) {
    for c in text.chars() {
        let k = Key::from_name(&c.to_ascii_uppercase().to_string()).unwrap_or(Key::Space);
        let [down, up] = press(k);
        h.input_mut().events.extend([down, Event::Text(c.to_string()), up]);
    }
    h.input_mut().events.extend(press(commit));
    h.run_steps(3);
}

fn value(h: &Harness, a1: &str) -> Value {
    let at = CellRef::parse(a1).unwrap();
    h.state().session.active().and_then(|d| d.wb.sheet(0)).map(|sh| sh.value(at)).unwrap_or_default()
}

fn active(h: &Harness) -> String {
    h.state().session.active().unwrap().selection.active.a1()
}

#[test]
fn a_burst_with_enter_keeps_every_letter_and_commits() {
    let mut h = harness();
    burst(&mut h, "Fast typing 42", Key::Enter);
    assert!(h.state().editor.is_none(), "Enter in the same frame committed the edit");
    assert_eq!(value(&h, "B2"), Value::text("Fast typing 42"));
    assert_eq!(active(&h), "B3", "Enter moved down");
}

#[test]
fn a_burst_with_tab_keeps_every_letter_and_moves_right() {
    let mut h = harness();
    burst(&mut h, "abc", Key::Tab);
    assert_eq!(value(&h, "B2"), Value::text("abc"));
    assert_eq!(active(&h), "C2", "Tab moved right, not the focus to another widget");
    // The grid still has the keyboard: the next burst types into C2.
    burst(&mut h, "xyz", Key::Enter);
    assert_eq!(value(&h, "C2"), Value::text("xyz"));
}

#[test]
fn abc_enter_in_one_frame_commits_abc() {
    let mut h = harness();
    burst(&mut h, "abc", Key::Enter);
    assert!(h.state().editor.is_none());
    assert_eq!(value(&h, "B2"), Value::text("abc"));
    assert_eq!(active(&h), "B3");
}

#[test]
fn typing_across_two_cells_in_one_frame_fills_both() {
    let mut h = harness();
    // "ab", Tab, "cd", Enter all in one pass: the text after the Tab belongs to the next cell.
    for c in "ab".chars() {
        h.input_mut().events.push(Event::Text(c.to_string()));
    }
    h.input_mut().events.extend(press(Key::Tab));
    for c in "cd".chars() {
        h.input_mut().events.push(Event::Text(c.to_string()));
    }
    h.input_mut().events.extend(press(Key::Enter));
    h.run_steps(4);
    assert_eq!(value(&h, "B2"), Value::text("ab"));
    assert_eq!(value(&h, "C2"), Value::text("cd"));
}

#[test]
fn a_typed_formula_evaluates_through_the_engine() {
    let mut h = harness();
    burst(&mut h, "=6*7", Key::Enter);
    assert_eq!(value(&h, "B2"), Value::Number(42.0));
}
