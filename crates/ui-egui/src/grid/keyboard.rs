use super::geo::Geo;
use super::menus::is_checkbox;
use super::{CellRef, Drag, Sheet, SheetApp, TextGoes, json, pos2, vec2};

/// The boxes the grid's own text is typed in.
fn own_boxes() -> [egui::Id; 3] {
    [egui::Id::unique("gridcraft.cell_editor"), egui::Id::unique("gridcraft.formula_bar"), crate::text_box::editor_id()]
}

/// Whether something in front of the cells owns the keyboard, whatever has the focus.
/// An open filter menu owns it even when a click inside it left focus on nothing (#1516).
/// So do the fill menu (its Esc closes it, not the copy) and the right-drag that opens it (an
/// arrow key would move the selection the menu fills from), and a macro's question.
fn covered(app: &SheetApp) -> bool {
    app.dialog.is_some()
        || app.message.is_some()
        || app.grid.filter_menu.is_some()
        || app.grid.fill_menu.is_some()
        || app.grid.list_picker.is_some()
        || matches!(app.grid.drag, Drag::Fill { menu: true, .. })
        || app.macros.question.is_some()
}

/// After the grid and its editor: notes where text typed now goes, and with
/// [`cells_take_text`](crate::UiState::cells_take_text) tells egui that the active cell takes it.
/// A text box that drew itself has told so already, and one drawn later takes it over. The offer
/// stands in the frame a cell opens or closes in too: a browser's input that loses the keyboard
/// for one frame loses the accent being made in it.
pub(super) fn offer_text(app: &mut SheetApp, ctx: &egui::Context, grid: egui::Id, geo: &Geo, sh: &Sheet) {
    let elsewhere = covered(app)
        || app.text_box_editor.is_some()
        || app.grid.hf_edit.is_some()
        || ctx.memory(|m| m.focused()).is_some_and(|f| f != grid && !own_boxes().contains(&f));
    app.grid.text_goes = match app.editor {
        _ if elsewhere => TextGoes::Elsewhere,
        Some(_) => TextGoes::OpenCell,
        None => TextGoes::Cells,
    };
    if elsewhere || !app.ui.cells_take_text {
        return;
    }
    let Some(at) = app.session.active().map(|d| d.selection.active) else { return };
    let cell = geo.screen_cell_rect(sh, at);
    let x = if geo.rtl { cell.right() - 3.0 } else { cell.left() + 3.0 };
    let caret = egui::Rect::from_min_size(pos2(x, cell.top()), vec2(0.0, cell.height()));
    ctx.output_mut(|o| {
        o.ime.get_or_insert_with(|| egui::output::IMEOutput::new(grid, 1, egui::IMEPurpose::Normal, cell, caret));
    });
}

/// Grid keyboard handling when no text field has focus.
pub(super) fn keyboard(app: &mut SheetApp, ctx: &egui::Context, resp: &egui::Response, geo: &Geo, sh: &Sheet) {
    // Focus left on an editor that no longer exists goes back to the grid.
    let stale = own_boxes();
    let editing = app.editor.is_some() || app.text_box_editor.is_some();
    if !editing && ctx.memory(|m| m.focused()).is_some_and(|f| stale.contains(&f)) {
        resp.request_focus();
    }
    let other_focus = ctx.memory(|m| m.focused()).is_some_and(|f| f != resp.id && (editing || !stale.contains(&f)));
    let covered = covered(app);
    if covered {
        // The key's release goes unseen under it, so the mark would take a later accent.
        app.grid.shortcut_types = None;
    }
    if editing || other_focus || covered {
        return;
    }
    if ctx.memory(|m| m.focused()).is_none() {
        resp.request_focus();
    }
    // The grid owns arrows, Tab and Escape (egui would otherwise move focus between widgets).
    ctx.memory_mut(|m| {
        m.set_focus_lock_filter(resp.id, egui::EventFilter { tab: true, horizontal_arrows: true, vertical_arrows: true, escape: true })
    });
    let events = grid_events(app, ctx, sh);
    let page = ((geo.cells.height() / geo.z) / sh.default_row_height).floor().max(1.0) as i64;
    // Whether the last key was a shortcut that also types its character: Shift+Space sends
    // Text(" "), Alt+= sends Text("=") on Windows and Linux. That text must not start an edit over
    // what the shortcut did; a letter of the key pressed after it does (StarSheets card 674).
    // `GridState::shortcut_types` is the same for text that comes in a later frame, as it does from
    // a browser's text input; from its canvas the character comes before the key.
    let later = app.ui.cells_take_text;
    let mut shortcuts_text = false;
    let mut events = events.into_iter();
    while let Some(ev) = events.next() {
        match ev {
            egui::Event::Copy => {
                app.copy_to_clipboard(ctx, "edit.copy");
            }
            egui::Event::Cut => {
                app.copy_to_clipboard(ctx, "edit.cut");
            }
            egui::Event::Paste(text) => app.paste_external(text),
            // A picture with no text on the clipboard (a screenshot, a browser image) is pasted as
            // a floating picture at the active cell, as Excel does.
            egui::Event::PasteImage(image) => app.paste_color_image(&image),
            // PRIMARY middle-click paste belongs to egui's TextEdit; the grid has no caret to
            // insert text at, so a middle click on a cell is deliberately not a paste.
            egui::Event::MiddleClickPaste { .. } => {}
            egui::Event::Text(_) if shortcuts_text => app.grid.shortcut_types = None,
            egui::Event::Text(text) if app.grid.shortcut_types.take().is_some_and(|k| k != egui::Key::Space || text == " ") => {}
            egui::Event::Text(text) if text.chars().all(|c| !c.is_control()) && !text.is_empty() => {
                // Keys typed faster than frames arrive together (card 132: up to 9 letters per
                // cell were lost). The letters after the first go straight into the new edit's
                // text (the editor can't read them itself until it is drawn next pass); a plain
                // Enter or Tab commits it here and the loop goes on with the next cell, Backspace
                // and Escape act on the text. Any other key, and everything after it, is carried
                // to the next pass, where the open editor handles it.
                let mut text = text;
                let mut commit = None;
                let mut rest: Vec<egui::Event> = Vec::new();
                for ev in events.by_ref() {
                    if !rest.is_empty() {
                        if is_typing(&ev) {
                            rest.push(ev);
                        }
                        continue;
                    }
                    match ev {
                        egui::Event::Text(t) if t.chars().all(|c| !c.is_control()) => text.push_str(&t),
                        egui::Event::Key { pressed: false, .. } => {}
                        egui::Event::Key { key: egui::Key::Enter | egui::Key::Tab, modifiers: m, .. }
                            if !m.ctrl && !m.command && !m.alt =>
                        {
                            commit = Some(ev);
                            break;
                        }
                        egui::Event::Key { key: egui::Key::Backspace, modifiers: m, .. } if m.is_none() => {
                            text.pop();
                        }
                        egui::Event::Key { key: egui::Key::Escape, modifiers: m, .. } if m.is_none() => text.clear(),
                        egui::Event::Key { key, modifiers: m, .. } if !m.ctrl && !m.command && !m.alt && !is_action_key(key) => {}
                        ev if is_typing(&ev) => rest.push(ev),
                        _ => {}
                    }
                }
                if text.is_empty() && commit.is_none() && rest.is_empty() {
                    // Typed and then Escaped (or backspaced away) within one frame: no edit.
                    continue;
                }
                app.begin_edit(Some(text), false);
                let Some(ed) = app.editor.as_mut() else { return };
                ed.caret = ed.text.chars().count();
                if let Some(egui::Event::Key { key, modifiers: m, .. }) = commit.clone() {
                    let tab = key == egui::Key::Tab;
                    // `=PY` then Tab starts Python mode in the editor: let it see the Tab.
                    if !(tab && !m.shift && ed.is_py_trigger()) {
                        let step = if m.shift { -1 } else { 1 };
                        let (dr, dc) = if tab { (0, step) } else { (step, 0) };
                        if app.commit_edit(dr, dc, false, false) && app.editor.is_none() {
                            app.grid.ensure_visible = true;
                            continue;
                        }
                        // Refused (validation, a bad formula): the draft stays open with the
                        // reason; what follows is the editor's.
                        commit = None;
                    }
                }
                if let Some(c) = commit {
                    rest.insert(0, c);
                }
                rest.extend(events.filter(is_typing));
                leave_to_editor(app, ctx, rest);
                return;
            }
            egui::Event::Key { key, physical_key, pressed: true, modifiers: m, .. } => {
                use egui::Key;
                let ticks = key == Key::Space && !m.command && !m.shift && is_checkbox(sh, app);
                shortcuts_text = ticks || !is_action_key(key) && !m.alt && (m.ctrl || m.command || (m.shift && key == Key::Space));
                app.grid.shortcut_types = (later && (ticks || m.shift && key == Key::Space)).then_some(key);
                if crate::keymap::dispatch(app, ctx, key, physical_key, m, geo, sh) {
                    shortcuts_text = !is_action_key(key);
                    app.grid.shortcut_types = (later && shortcuts_text && (m.alt || key == Key::Space)).then_some(key);
                    if keys_go_elsewhere(app) {
                        return;
                    }
                    continue;
                }
                let cmd = m.command;
                let shift = m.shift;
                let mv = |app: &mut SheetApp, dr: i64, dc: i64| {
                    let from = app.session.active().map(|d| if shift { d.selection.moving_end() } else { d.selection.active });
                    let _ = app.session.run("selection.move", json!({"dr": dr, "dc": dc, "extend": shift, "jump": cmd}));
                    app.grid.ensure_visible = true;
                    app.grid.reveal_moving_end = shift;
                    app.grid.reveal_from = from;
                };
                match key {
                    Key::ArrowUp => mv(app, -1, 0),
                    Key::ArrowDown => mv(app, 1, 0),
                    // Arrows follow the screen: on a right-to-left sheet Left goes to the next column.
                    Key::ArrowLeft => mv(app, 0, if sh.right_to_left { 1 } else { -1 }),
                    Key::ArrowRight => mv(app, 0, if sh.right_to_left { -1 } else { 1 }),
                    Key::PageDown if !cmd => mv(app, page, 0),
                    Key::PageUp if !cmd => mv(app, -page, 0),
                    Key::PageDown => app.run_or_alert("sheet.next", json!({})),
                    Key::PageUp => app.run_or_alert("sheet.previous", json!({})),
                    Key::Home if cmd => {
                        let r = sh.freeze.map(|f| f.0).unwrap_or(0);
                        let c = sh.freeze.map(|f| f.1).unwrap_or(0);
                        let _ = app.session.run("selection.set", json!({"cell": CellRef::new(r, c).a1()}));
                        app.grid.ensure_visible = true;
                    }
                    Key::End if cmd => {
                        let end = sh.used_range().map(|u| u.end).unwrap_or_default();
                        let _ = app.session.run("selection.set", json!({"cell": end.a1()}));
                        app.grid.ensure_visible = true;
                    }
                    Key::Home => {
                        let a = app.session.active().map(|d| d.selection.active).unwrap_or_default();
                        let _ = app.session.run("selection.set", json!({"cell": CellRef::new(a.row, 0).a1()}));
                        app.grid.ensure_visible = true;
                    }
                    // Excel: Enter while a copied range is marked pastes it and ends copy mode.
                    Key::Enter if !m.alt && !m.ctrl && !shift && !cmd && app.session.clipboard.is_some() && !app.ui.sheets_keys => {
                        app.run_or_alert("edit.paste", json!({}));
                        app.session.clipboard = None;
                        app.grid.ensure_visible = true;
                    }
                    Key::Enter => {
                        // Sheets: Enter on a drop-down cell opens its list (arrows and Enter pick).
                        let dropdown = app.ui.sheets_keys && !shift && !m.alt && !m.ctrl && {
                            let a = app.session.active().map(|d| d.selection.active).unwrap_or_default();
                            super::editor::sheets_dropdown_hit(sh, geo, a).is_some()
                        };
                        if dropdown {
                            let a = app.session.active().map(|d| d.selection.active).unwrap_or_default();
                            app.grid.list_picker = Some(a);
                            app.grid.list_key = None;
                            // The list drawn this frame reads the same input: an Enter with no
                            // row chosen closes it, so take this one away.
                            ctx.input_mut(|i| i.events.retain(|e| !matches!(e, egui::Event::Key { key: Key::Enter, .. })));
                        } else if app.ui.sheets_keys && !shift && !m.alt && !m.ctrl {
                            app.begin_edit(None, false);
                            // The editor opened this frame reads the same input: take this Enter
                            // away, or it would commit straight away and move down.
                            ctx.input_mut(|i| i.events.retain(|e| !matches!(e, egui::Event::Key { key: Key::Enter, .. })));
                        } else if m.alt || m.ctrl {
                            app.begin_edit(None, false);
                        } else {
                            app.move_after_enter(if shift { -1 } else { 1 }, 0);
                        }
                    }
                    Key::Tab => app.move_after_enter(0, if shift { -1 } else { 1 }),
                    Key::F2 => app.begin_edit(None, false),
                    // With an object selected, Delete and Backspace delete it, not the cells.
                    Key::Delete if app.delete_selected_object() => {}
                    Key::Delete => {
                        let empty = app.ui.sheets_keys
                            && app.session.active().is_some_and(|d| {
                                d.selection.ranges.iter().all(|r| sh.cells.iter_range(*r).all(|(_, x)| x.value.is_empty() && x.formula.is_none() && x.py.is_none()))
                            });
                        app.run_or_alert("edit.clearContents", json!({}));
                        if empty {
                            app.grid.delete_on_empty = true;
                            ctx.request_repaint();
                        }
                    }
                    Key::Backspace if app.delete_selected_object() => {}
                    Key::Backspace => {
                        // Excel for Mac: Delete clears the cell and starts editing it (Sheets: only clears).
                        app.run_or_alert("edit.clearContents", json!({}));
                        if !app.ui.sheets_keys && app.session.active().is_some_and(|d| d.selection.is_single_cell()) {
                            app.begin_edit(Some(String::new()), false);
                        }
                    }
                    Key::Escape if app.selected_object.is_some() => app.selected_object = None,
                    Key::Escape => {
                        app.session.clipboard = None;
                        app.session.format_painter = None;
                    }
                    Key::Space if ticks => app.run_or_alert("cell.toggleCheckbox", json!({})),
                    Key::F8 if m.alt => {
                        app.open_dialog("macros", json!({}));
                    }
                    Key::F9 => app.run_or_alert("formulas.calculateNow", json!({})),
                    Key::F4 if !cmd => {}
                    // Ctrl+Shift+letter (⌘⇧letter) runs the macro with that shortcut, unless GridCraft uses it.
                    _ if cmd && shift && !m.alt && crate::macro_ui::run_shortcut(app, key) => {}
                    _ if cmd && !crate::keymap::altgr_text(ctx, m, ctx.os() == egui::os::OperatingSystem::Mac) => {
                        crate::ribbon::shortcut(app, key, m)
                    }
                    _ => {}
                }
                if app.editor.is_some() {
                    // F2 or Enter opened the cell: what was pressed after it is the editor's.
                    leave_to_editor(app, ctx, events.filter(is_typing).collect());
                    return;
                }
                if keys_go_elsewhere(app) {
                    return;
                }
            }
            // Its character, if it types one, came before the release.
            egui::Event::Key { key, pressed: false, .. } if app.grid.shortcut_types == Some(key) => app.grid.shortcut_types = None,
            _ => {}
        }
    }
}

/// Keys that reach an open cell in one frame with the Enter, Tab or arrow that leaves it, and after
/// that key: they are for the next cell, so they wait a pass. The box took them all first ("ab",
/// then Enter and "c" in one frame entered "abc").
pub(crate) fn keys_after_leaving(app: &mut SheetApp, ctx: &egui::Context) {
    use egui::Key::{ArrowDown, ArrowLeft, ArrowRight, ArrowUp, Enter, Tab};
    let Some(ed) = app.editor.as_ref().filter(|ed| !ed.python) else { return };
    if app.dialog.is_some() || app.message.is_some() {
        return;
    }
    let leaves = |e: &egui::Event| {
        matches!(e, egui::Event::Key { key, pressed: true, .. } if matches!(key, Enter | Tab)
            || ed.enter_mode && matches!(key, ArrowUp | ArrowDown | ArrowLeft | ArrowRight))
    };
    let rest: Vec<egui::Event> = ctx.input_mut(|i| {
        let Some(at) = i.events.iter().position(leaves) else { return Vec::new() };
        let after = i.events.split_off(at + 1);
        let (keys, others): (Vec<_>, Vec<_>) = after.into_iter().partition(is_typing);
        i.events.extend(others);
        keys
    });
    if !rest.is_empty() {
        app.typed_ahead = (ctx.cumulative_pass_nr(), rest);
        ctx.request_repaint();
    }
}

/// Whether what the last key opened owns the keyboard: later keys of the frame are not for the cells.
fn keys_go_elsewhere(app: &SheetApp) -> bool {
    app.dialog.is_some() || app.message.is_some() || app.text_box_editor.is_some() || app.grid.list_picker.is_some() || app.macros.question.is_some()
}

/// The grid opened the cell editor and did every key up to there. The editor drawn later in this
/// frame must not do them again (Down and a letter in one frame entered the letter at once);
/// `rest`, the keys pressed after them, reach it in the next pass.
fn leave_to_editor(app: &mut SheetApp, ctx: &egui::Context, rest: Vec<egui::Event>) {
    ctx.input_mut(|i| i.events.retain(|e| matches!(e, egui::Event::Key { pressed: false, .. }) || !is_typing(e)));
    if !rest.is_empty() {
        app.typed_ahead = (ctx.cumulative_pass_nr(), rest);
        ctx.request_repaint();
    }
}

/// This frame's input events, without those the focused form control took.
/// A keyboard event, which the editor that a typed key opened should get rather than the grid.
/// A key whose press does something in a text editor beyond typing its character.
fn is_action_key(key: egui::Key) -> bool {
    use egui::Key::*;
    matches!(
        key,
        Enter | Tab | Escape | Backspace | Delete | Insert | Home | End | PageUp | PageDown | ArrowLeft | ArrowRight | ArrowUp | ArrowDown
    ) || key.name().starts_with('F') && key.name().len() > 1 && key.name()[1..].chars().all(|c| c.is_ascii_digit())
}

fn is_typing(ev: &egui::Event) -> bool {
    matches!(ev, egui::Event::Text(_) | egui::Event::Key { .. } | egui::Event::Paste(_) | egui::Event::Ime(_))
}

fn grid_events(app: &mut SheetApp, ctx: &egui::Context, sh: &Sheet) -> Vec<egui::Event> {
    let events = ctx.input(|i| i.events.clone());
    // An accent begun in a cell that closed meanwhile is the next cell's first letter.
    let as_text = |ev| match ev {
        egui::Event::Ime(egui::ImeEvent::Commit(text)) => egui::Event::Text(text),
        ev => ev,
    };
    events.into_iter().map(as_text).filter(|ev| !form_control_event(app, sh, ev)).collect()
}

/// Whether the focused form control takes `ev`: arrows, Page Up and Down, Home, End, Space and
/// Enter without Ctrl, Cmd or Alt, and the space a Space press types when it must not start a
/// cell edit: for a button, which Space presses, and on a checkbox cell, which the Space key
/// toggles (a slider or spin button doesn't take Space, so Space on a cell does what it does with
/// no control focused: it toggles a checkbox cell, or its space starts a cell edit like any other
/// character). A key press the control doesn't take goes to the grid, and a focused button gives
/// the keyboard back with it.
fn form_control_event(app: &mut SheetApp, sh: &Sheet, ev: &egui::Event) -> bool {
    match ev {
        egui::Event::Text(text) => {
            text == " "
                && app.selected_object.is_none()
                && app.grid.focused_control.is_some()
                && (crate::form_controls::focused_button(app, sh) || is_checkbox(sh, app))
        }
        egui::Event::Key { key, pressed: true, repeat, modifiers: m, .. } => {
            if !m.command && !m.ctrl && !m.alt && crate::form_controls::key(app, sh, *key, *repeat) {
                return true;
            }
            crate::form_controls::key_to_grid(app, sh);
            false
        }
        _ => false,
    }
}
