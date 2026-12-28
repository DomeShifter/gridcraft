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

/// Every cell of the first rows that holds something.
fn filled(h: &Harness) -> String {
    let all = (1..=12).flat_map(|r| ["A", "B", "C", "D", "E"].map(|c| format!("{c}{r}")));
    all.filter_map(|a| value(h, &a).as_text().map(|t| format!("{a}={t}"))).collect::<Vec<_>>().join(" ")
}

/// From D9: `keys` and "x" in one frame (`one`) or each in its own, then "7", "y" and Enter.
fn keys_then_typing(keys: &[(Key, Modifiers)], one: bool, sheets_keys: bool) -> String {
    let mut h = harness();
    h.state_mut().ui.sheets_keys = sheets_keys;
    h.state_mut().session.execute("selection.set", json!({"cell": "D9"})).unwrap();
    h.run_steps(2);
    let frames = keys.iter().map(|(k, m)| {
        press(*k).map(|e| match e {
            Event::Key { key, physical_key, pressed, repeat, .. } => Event::Key { key, physical_key, pressed, repeat, modifiers: *m },
            e => e,
        })
    });
    for events in frames {
        h.input_mut().events.extend(events);
        if !one {
            h.run_steps(2);
        }
    }
    h.input_mut().events.push(press(Key::X)[0].clone());
    h.input_mut().events.push(Event::Text("x".into()));
    h.run_steps(2);
    for t in ["7", "y"] {
        h.input_mut().events.push(Event::Text(t.into()));
        h.run_steps(2);
    }
    h.input_mut().events.extend(press(Key::Enter));
    h.run_steps(4);
    filled(&h)
}

/// StarSheets card 674: the first letter was lost after Ctrl+Home, and entered by itself after an arrow.
#[test]
fn a_key_and_a_letter_in_one_frame_count_in_their_order() {
    let ctrl = Modifiers { ctrl: true, command: true, ..Modifiers::NONE };
    let none = Modifiers::NONE;
    for sheets_keys in [false, true] {
        for (keys, want) in [
            (vec![(Key::Home, ctrl)], "A1=x7y"),
            (vec![(Key::ArrowDown, none)], "D10=x7y"),
            (vec![(Key::ArrowDown, none), (Key::ArrowLeft, none)], "C10=x7y"),
            (vec![(Key::Tab, none)], "E9=x7y"),
            (vec![(Key::Home, none)], "A9=x7y"),
            (vec![(Key::F2, none)], "D9=x7y"),
            (vec![(Key::B, ctrl)], "D9=x7y"),
        ] {
            for one in [false, true] {
                assert_eq!(keys_then_typing(&keys, one, sheets_keys), want, "{keys:?}, one frame {one}, sheets_keys {sheets_keys}");
            }
        }
    }
}

/// The character a shortcut's own key types starts no edit.
#[test]
fn a_shortcuts_own_character_starts_no_edit() {
    let mut h = harness();
    let shift = Modifiers::SHIFT;
    h.input_mut().events.push(Event::Key { key: Key::Space, physical_key: Some(Key::Space), pressed: true, repeat: false, modifiers: shift });
    h.input_mut().events.push(Event::Text(" ".into()));
    h.run_steps(3);
    assert!(h.state().editor.is_none());
}

/// A cell being typed in: a key that enters it and the next letter in one frame.
#[test]
fn entering_and_the_next_letter_in_one_frame() {
    let ways = [(Key::Enter, "B2=ab B3=cd"), (Key::Tab, "B2=ab C2=cd"), (Key::ArrowDown, "B2=ab B3=cd"), (Key::ArrowRight, "B2=ab C2=cd")];
    for (key, want) in ways {
        let mut h = harness();
        for t in ["a", "b"] {
            h.input_mut().events.push(Event::Text(t.into()));
            h.run_steps(2);
        }
        h.input_mut().events.extend(press(key));
        h.input_mut().events.push(press(Key::C)[0].clone());
        h.input_mut().events.push(Event::Text("c".into()));
        h.run_steps(3);
        h.input_mut().events.push(Event::Text("d".into()));
        h.run_steps(2);
        h.input_mut().events.extend(press(Key::Enter));
        h.run_steps(4);
        assert_eq!(filled(&h), want, "{key:?}");
    }
}

/// One frame as a host gives it: the app sees the raw input first.
fn hosts_frame(h: &mut Harness) {
    let (ctx, mut raw) = (h.ctx.clone(), std::mem::take(h.input_mut()));
    h.state_mut().raw_input_hook(&ctx, &mut raw);
    *h.input_mut() = raw;
    h.step();
}

/// Letters, Enter, letters and a whole click on another cell, all in one frame.
#[test]
fn keys_and_a_click_in_one_frame_count_in_their_order() {
    let mut h = harness();
    let cells = h.state().grid.cells_rect.unwrap();
    let pos = cells.min + egui::vec2(300.0, 200.0);
    let events = |h: &mut Harness| {
        h.input_mut().events.extend([Event::PointerMoved(pos), Event::Text("a".into()), Event::Text("b".into())]);
        h.input_mut().events.extend(press(Key::Enter));
        h.input_mut().events.push(Event::Text("c".into()));
        for pressed in [true, false] {
            h.input_mut().events.push(Event::PointerButton {
                pos,
                button: egui::PointerButton::Primary,
                pressed,
                modifiers: Modifiers::NONE,
            });
        }
    };
    events(&mut h);
    for _ in 0..5 {
        hosts_frame(&mut h);
    }
    assert_eq!(filled(&h), "B2=ab B3=c");
    assert!(h.state().editor.is_none(), "the click entered the second");
    assert!(!["B2", "B3", "B4"].contains(&active(&h).as_str()), "and went where it was made: {}", active(&h));
}

/// Input that no pass took is given again with what came since: the held click stays between them.
#[test]
fn a_held_click_keeps_its_place_in_input_given_twice() {
    let mut h = harness();
    let ctx = h.ctx.clone();
    let click = |pressed| Event::PointerButton {
        pos: egui::pos2(400.0, 400.0),
        button: egui::PointerButton::Primary,
        pressed,
        modifiers: Modifiers::SHIFT,
    };
    let mut raw = egui::RawInput {
        events: vec![Event::Text("a".into()), click(true), click(false), Event::ModifiersChanged(Modifiers::NONE)],
        ..Default::default()
    };
    h.state_mut().raw_input_hook(&ctx, &mut raw);
    assert_eq!(raw.events, [Event::Text("a".into())]);
    raw.events.push(Event::Text("b".into()));
    h.state_mut().raw_input_hook(&ctx, &mut raw);
    assert_eq!(raw.events, [Event::Text("a".into())]);
    h.step();
    let mut next = egui::RawInput::default();
    h.state_mut().raw_input_hook(&ctx, &mut next);
    assert_eq!(next.events, [click(true), click(false), Event::ModifiersChanged(Modifiers::NONE)]);
    h.step();
    let mut last = egui::RawInput::default();
    h.state_mut().raw_input_hook(&ctx, &mut last);
    assert_eq!(last.events, [Event::Text("b".into())], "a letter after the click waits for the click");
}

fn click_at(pos: egui::Pos2) -> [Event; 3] {
    let button = |pressed| Event::PointerButton { pos, button: egui::PointerButton::Primary, pressed, modifiers: Modifiers::NONE };
    [Event::PointerMoved(pos), button(true), button(false)]
}

/// Where a click on a cell away from B2 goes, and that cell.
fn a_cell_to_click() -> (egui::Pos2, String) {
    let mut h = harness();
    let pos = h.state().grid.cells_rect.unwrap().min + egui::vec2(300.0, 200.0);
    h.input_mut().events.extend(click_at(pos));
    (0..4).for_each(|_| hosts_frame(&mut h));
    (pos, active(&h))
}

/// "a", a whole click and "7" in one frame, then "5" and Enter: the click's cell gets 75.
#[test]
fn a_letter_after_a_click_in_the_same_frame_goes_to_the_clicked_cell() {
    let (pos, cell) = a_cell_to_click();
    for first in [vec![Event::Text("a".into())], [vec![Event::Text("a".into())], press(Key::Enter).to_vec()].concat(), vec![]] {
        let mut h = harness();
        h.input_mut().events.extend(first.clone());
        h.input_mut().events.extend(click_at(pos));
        h.input_mut().events.push(Event::Text("7".into()));
        (0..5).for_each(|_| hosts_frame(&mut h));
        burst(&mut h, "5", Key::Enter);
        assert_eq!(value(&h, &cell), Value::Number(75.0), "{first:?}");
        assert_eq!(value(&h, "B2"), if first.is_empty() { Value::default() } else { Value::text("a") });
    }
}

/// The "7" comes a frame later, when the held click is being done.
#[test]
fn a_letter_in_the_frame_of_a_held_click_goes_to_the_clicked_cell() {
    let (pos, cell) = a_cell_to_click();
    let mut h = harness();
    h.input_mut().events.push(Event::Text("a".into()));
    h.input_mut().events.extend(click_at(pos));
    hosts_frame(&mut h);
    h.input_mut().events.push(Event::Text("7".into()));
    (0..5).for_each(|_| hosts_frame(&mut h));
    burst(&mut h, "5", Key::Enter);
    assert_eq!((value(&h, "B2"), value(&h, &cell)), (Value::text("a"), Value::Number(75.0)));
}

/// At the lower edge Enter scrolls the cells. A click made before that is seen goes to the cell that was under it.
#[test]
fn a_click_after_enter_at_the_lower_edge_takes_the_cell_that_was_there() {
    let scroll = |h: &Harness| h.state().view().scroll.y;
    let at_the_edge = || {
        let mut h = harness();
        for _ in 0..200 {
            h.input_mut().events.extend(press(Key::ArrowDown));
            h.run_steps(3);
            if scroll(&h) > 0.0 {
                return h;
            }
        }
        panic!("the cells never scrolled");
    };
    let pos = at_the_edge().state().grid.cells_rect.unwrap().min + egui::vec2(300.0, 200.0);
    let mut plain = at_the_edge();
    plain.input_mut().events.extend(click_at(pos));
    (0..4).for_each(|_| hosts_frame(&mut plain));
    for (key, release_later) in [(Key::Enter, false), (Key::Enter, true), (Key::ArrowDown, false), (Key::ArrowDown, true)] {
        let mut h = at_the_edge();
        let before = scroll(&h);
        if key == Key::Enter {
            h.input_mut().events.push(Event::Text("a".into()));
        }
        h.input_mut().events.extend(press(key));
        let [moved, down, up] = click_at(pos);
        h.input_mut().events.extend([moved, down]);
        if release_later {
            (0..4).for_each(|_| hosts_frame(&mut h));
        }
        h.input_mut().events.push(up);
        (0..4).for_each(|_| hosts_frame(&mut h));
        assert_eq!(active(&h), active(&plain), "{key:?}, release later: {release_later}");
        assert_eq!(scroll(&h), before, "the clicked cell is in sight: nothing scrolls");
    }
    // Without a click the cells scroll as ever, also for the next key after one.
    let mut h = plain;
    let before = scroll(&h);
    for _ in 0..60 {
        h.input_mut().events.extend(press(Key::ArrowDown));
        hosts_frame(&mut h);
    }
    assert!(scroll(&h) > before);
}
