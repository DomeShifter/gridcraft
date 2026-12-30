//! The first letter of a cell, as a browser's hidden text input sends it (StarSheets card 710): the
//! input keeps the keyboard while the cells have it, so an accent made with two keys comes as
//! finished text without a key, and the character of a key comes after the key, often a frame later.

use egui::{Event, ImeEvent, Key, Modifiers};
use gridcraft_engine::Session;
use gridcraft_engine::core::{CellRef, Value};
use gridcraft_ui_egui::SheetApp;
use gridcraft_ui_egui::grid::TextGoes;
use serde_json::json;

type Harness = egui_kittest::Harness<'static, SheetApp>;

fn harness() -> Harness {
    let mut s = Session::new();
    s.new_workbook();
    s.execute("selection.set", json!({"cell": "B2"})).unwrap();
    let mut h = crate::support::harness(s, 4);
    h.state_mut().ui.sheets_keys = true;
    h.state_mut().ui.cells_take_text = true;
    h.run_steps(2);
    h
}

fn frame(h: &mut Harness, events: impl IntoIterator<Item = Event>) {
    h.input_mut().events.extend(events);
    h.run_steps(1);
}

fn key(key: Key, pressed: bool, modifiers: Modifiers) -> Event {
    Event::Key { key, physical_key: Some(key), pressed, repeat: false, modifiers }
}

fn press(h: &mut Harness, k: Key) {
    frame(h, [key(k, true, Modifiers::NONE), key(k, false, Modifiers::NONE)]);
    h.run_steps(2);
}

fn text(t: &str) -> Event {
    Event::Text(t.into())
}

fn value(h: &Harness, a1: &str) -> Value {
    let at = CellRef::parse(a1).unwrap();
    h.state().session.active().and_then(|d| d.wb.sheet(0)).map(|sh| sh.value(at)).unwrap_or_default()
}

fn open_text(h: &Harness) -> Option<&str> {
    h.state().editor.as_ref().map(|e| e.text.as_str())
}

/// Whether the browser would keep its input for text after this frame.
fn offered(h: &Harness) -> bool {
    h.output().platform_output.ime.is_some()
}

#[test]
fn the_cells_take_text_in_every_frame_while_a_cell_opens_and_closes() {
    let mut h = harness();
    assert!(offered(&h) && h.state().grid.text_goes == TextGoes::Cells, "nothing open");
    frame(&mut h, [text("ê")]);
    assert!(offered(&h) && h.state().grid.text_goes == TextGoes::OpenCell, "the frame that opened it");
    for t in ["t", "a"] {
        frame(&mut h, [text(t)]);
        assert!(offered(&h), "while {t} is typed");
    }
    frame(&mut h, [key(Key::Enter, true, Modifiers::NONE)]);
    assert!(offered(&h) && h.state().grid.text_goes == TextGoes::Cells, "the frame that closed it");
    frame(&mut h, [key(Key::Enter, false, Modifiers::NONE)]);
    assert!(offered(&h));
    assert_eq!(value(&h, "B2"), Value::text("êta"));
}

#[test]
fn the_input_stands_on_the_active_cell() {
    let mut h = harness();
    let left = |h: &Harness| h.output().platform_output.ime.as_ref().unwrap().cursor_rect.center();
    let from = left(&h);
    press(&mut h, Key::ArrowRight);
    assert!(left(&h).x > from.x + 20.0 && left(&h).y == from.y);
}

#[test]
fn a_host_that_did_not_ask_gets_no_offer() {
    let mut h = harness();
    h.state_mut().ui.cells_take_text = false;
    h.run_steps(2);
    assert!(!offered(&h));
    assert_eq!(h.state().grid.text_goes, TextGoes::Cells);
}

#[test]
fn a_message_or_a_dialog_takes_the_offer_away() {
    let mut h = harness();
    h.state_mut().message = Some(("GridCraft".into(), "No.".into()));
    h.run_steps(2);
    assert!(!offered(&h) && h.state().grid.text_goes == TextGoes::Elsewhere);
    h.state_mut().message = None;
    h.run_steps(2);
    assert!(offered(&h) && h.state().grid.text_goes == TextGoes::Cells);
    h.state_mut().ui.sheets_keys = false; // that look's Close sign is not in the tests' fonts
    h.state_mut().open_dialog("columnWidth", json!({}));
    h.run_steps(3);
    assert_eq!(h.state().grid.text_goes, TextGoes::Elsewhere);
}

/// Shift+Space from C3: its space opens no cell, whether it comes with the key or after it.
#[test]
fn shift_space_selects_the_row_and_types_nothing() {
    let shift = Modifiers::SHIFT;
    for frames in [1, 2, 3] {
        let mut h = harness();
        let mut events = vec![vec![key(Key::Space, true, shift)], vec![text(" ")], vec![key(Key::Space, false, shift)]];
        while events.len() > frames {
            let last = events.pop().unwrap();
            events.last_mut().unwrap().extend(last);
        }
        for e in events {
            frame(&mut h, e);
        }
        assert_eq!(open_text(&h), None, "{frames} frames");
        assert_eq!(h.state().session.active().unwrap().selection.current().a1(), "2:2");
        frame(&mut h, [text("ê")]);
        assert_eq!(open_text(&h), Some("ê"), "{frames} frames: the next letter counts");
    }
}

#[test]
fn space_ticks_a_checkbox_and_does_not_open_it() {
    for frames in [1, 2, 3] {
        let mut h = harness();
        h.state_mut().session.execute("insert.checkbox", json!({"range": "B2"})).unwrap();
        h.run_steps(2);
        for ticked in [true, false] {
            let mut events = vec![vec![key(Key::Space, true, Modifiers::NONE)], vec![text(" ")], vec![key(Key::Space, false, Modifiers::NONE)]];
            while events.len() > frames {
                let last = events.pop().unwrap();
                events.last_mut().unwrap().extend(last);
            }
            for e in events {
                frame(&mut h, e);
            }
            h.run_steps(2);
            assert_eq!(open_text(&h), None, "{frames} frames");
            assert_eq!(value(&h, "B2"), Value::Bool(ticked), "{frames} frames");
        }
    }
}

#[test]
fn space_on_another_cell_still_begins_it() {
    for one in [true, false] {
        let mut h = harness();
        frame(&mut h, [key(Key::Space, true, Modifiers::SHIFT), text(" "), key(Key::Space, false, Modifiers::SHIFT)]);
        if one {
            frame(&mut h, [key(Key::Space, true, Modifiers::NONE), text(" ")]);
        } else {
            frame(&mut h, [key(Key::Space, true, Modifiers::NONE)]);
            frame(&mut h, [text(" ")]);
        }
        assert_eq!(open_text(&h), Some(" "), "one frame: {one}");
    }
}

/// A finished accent has no key of its own, so a shortcut still held must not take it.
#[test]
fn an_accent_right_after_shift_space_is_kept() {
    let mut h = harness();
    frame(&mut h, [key(Key::Space, true, Modifiers::SHIFT)]);
    frame(&mut h, [text("ê")]);
    assert_eq!(open_text(&h), Some("ê"));
}

/// The key of a shortcut let go while a message or a dialog covered the cells: the accent typed
/// after it has no key of its own, and still counts.
#[test]
fn a_shortcut_let_go_under_a_message_takes_no_later_accent() {
    let strike = Modifiers { alt: true, shift: true, ..Modifiers::NONE };
    let mut h = harness();
    frame(&mut h, [key(Key::Num5, true, strike)]);
    frame(&mut h, [text("%")]);
    assert_eq!(open_text(&h), None, "control: the shortcut's own character opens nothing");
    frame(&mut h, [key(Key::Num5, true, strike)]);
    h.state_mut().message = Some(("GridCraft".into(), "No.".into()));
    h.run_steps(1);
    frame(&mut h, [key(Key::Num5, false, strike)]);
    h.state_mut().message = None;
    h.run_steps(2);
    frame(&mut h, [text("ê")]);
    assert_eq!(open_text(&h), Some("ê"));
}

/// The accent begun while the cell above was still open is finished after its Enter.
#[test]
fn an_accent_finished_after_enter_begins_the_next_cell() {
    let mut h = harness();
    frame(&mut h, [text("a")]);
    h.run_steps(2);
    frame(&mut h, [key(Key::Enter, true, Modifiers::NONE), key(Key::Enter, false, Modifiers::NONE)]);
    frame(&mut h, [Event::Ime(ImeEvent::Commit("ê".into()))]);
    for t in ["t", "a"] {
        frame(&mut h, [text(t)]);
    }
    press(&mut h, Key::Enter);
    assert_eq!((value(&h, "B2"), value(&h, "B3"), value(&h, "B4")), (Value::text("a"), Value::text("êta"), Value::Empty));
}

/// Several cells typed with accents in one busy frame.
#[test]
fn accents_and_enters_of_one_frame_go_to_their_own_cells() {
    let mut h = harness();
    let mut all = Vec::new();
    for word in ["ê1", "ü2", "ñu"] {
        all.extend(word.chars().map(|c| text(&c.to_string())));
        all.extend([key(Key::Enter, true, Modifiers::NONE), key(Key::Enter, false, Modifiers::NONE)]);
    }
    frame(&mut h, all);
    h.run_steps(8);
    assert_eq!((value(&h, "B2"), value(&h, "B3"), value(&h, "B4")), (Value::text("ê1"), Value::text("ü2"), Value::text("ñu")));
}

#[test]
fn a_locked_cell_takes_no_accent() {
    let mut h = harness();
    h.state_mut().session.execute("review.protectSheet", json!({})).unwrap();
    h.run_steps(2);
    frame(&mut h, [text("ê")]);
    h.run_steps(2);
    assert_eq!((open_text(&h), value(&h, "B2")), (None, Value::Empty));
    assert!(h.state().message.is_some() && !offered(&h));
}

#[test]
fn a_sheet_that_may_only_be_viewed_takes_nothing() {
    let mut h = harness();
    h.state_mut().session.read_only = true;
    frame(&mut h, [text("ê")]);
    press(&mut h, Key::Enter);
    assert_eq!(value(&h, "B2"), Value::Empty);
}

/// Without the offer the character comes before its key, so a missed release costs no letter.
#[test]
fn without_the_offer_nothing_is_remembered_for_a_later_frame() {
    let mut h = harness();
    h.state_mut().ui.cells_take_text = false;
    frame(&mut h, [key(Key::Space, true, Modifiers::SHIFT)]);
    frame(&mut h, [text(" ")]);
    assert_eq!(open_text(&h), Some(" "));
}
