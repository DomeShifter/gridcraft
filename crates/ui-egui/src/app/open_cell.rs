//! What a command does with a cell that is still being typed in (StarSheets card 674).
//!
//! A command run while a cell is open used to act around the draft: rows were inserted, sorted or
//! deleted under it and the text went into the wrong row, SUM replaced it, and Undo took back an
//! older entry. [`open_cell_rule`] says for each command what happens to the draft first, whichever
//! way the command was started; one it doesn't know enters the draft.

use super::{Json, SheetApp, clean_error, formula_locale};

/// What a command started by a person does with the open cell first.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum OpenCell {
    /// Enters the text in its cell, then runs. When the text can't be entered, nothing runs.
    Enter,
    /// Leaves the cell open: the command moves no cells and reads none.
    Keep,
    /// Shows another place: a formula stays open (its references are picked there), text is entered.
    Navigate,
    /// Ctrl+Z in the open box.
    Undo,
    /// Ctrl+Y in the open box.
    Redo,
    /// Puts a function in the open formula, at the caret.
    Function,
}

/// Commands that leave an open cell open. None of them moves, removes or reads cells.
pub const KEEPS_OPEN_CELL: &[&str] = &[
    // The look of cells.
    "home.accounting",
    "home.alignBottom",
    "home.alignCenter",
    "home.alignLeft",
    "home.alignMiddle",
    "home.alignRight",
    "home.alignTop",
    "home.bold",
    "home.borders",
    "home.cellStyle",
    "home.comma",
    "home.decreaseDecimal",
    "home.decreaseFontSize",
    "home.decreaseIndent",
    "home.doubleUnderline",
    "home.fillColor",
    "home.fontColor",
    "home.fontName",
    "home.fontSize",
    "home.formatCells",
    "home.increaseDecimal",
    "home.increaseFontSize",
    "home.increaseIndent",
    "home.italic",
    "home.justify",
    "home.numberFormat",
    "home.orientation",
    "home.percent",
    "home.shrinkToFit",
    "home.strikethrough",
    "home.subscript",
    "home.superscript",
    "home.underline",
    "home.wrapText",
    "edit.clearFormats",
    "edit.formatPainter",
    // Sizes given as numbers, and the colour of a sheet's tab.
    "home.columnWidth",
    "home.defaultWidth",
    "home.rowHeight",
    "sheet.tabColor",
    // How the sheet is shown.
    "view.collapseRibbon",
    "view.darkMode",
    "view.expandFormulaBar",
    "view.animations",
    "view.theme",
    "view.interfaceScale",
    "view.formulaBar",
    "view.freezeFirstColumn",
    "view.freezePanes",
    "view.freezeTopRow",
    "view.gridlines",
    "view.headings",
    "view.normal",
    "view.pageBreakPreview",
    "view.pageLayout",
    "view.rightToLeft",
    "view.ruler",
    "view.showObjects",
    "view.showOutlineSymbols",
    "view.showZeros",
    "view.split",
    "view.statusBar",
    "view.unfreezePanes",
    "view.zoom",
    "view.zoom100",
    "view.zoomToSelection",
    // Lists that put a name in the open formula themselves.
    "formulas.pasteName",
    "formulas.useInFormula",
    // The host's own notes in the file.
    "workbook.setHostData",
];

/// Whether `id` shows another window or writes a file: those settle every draft themselves.
pub(super) fn settles_drafts(id: &str, params: &Json) -> bool {
    id.starts_with("file.")
        || id.starts_with("window.")
        || matches!(id, "view.newWindow" | "view.hideWindow" | "view.unhideWindow")
        || (id == "view.switchWindows" && ["window", "doc"].iter().any(|k| params.get(*k).is_some_and(|d| !d.is_null())))
}

/// The one place that says what a command does with an open cell.
pub fn open_cell_rule(id: &str) -> OpenCell {
    match id {
        "edit.undo" => OpenCell::Undo,
        "edit.redo" => OpenCell::Redo,
        "formulas.autoSum" | "formulas.insertFunction" => OpenCell::Function,
        "sheet.activate" | "sheet.next" | "sheet.previous" | "edit.goTo" | "edit.selectAll" | "link.open" => OpenCell::Navigate,
        _ if id.starts_with("selection.") && id != "selection.stats" => OpenCell::Navigate,
        _ if KEEPS_OPEN_CELL.contains(&id) => OpenCell::Keep,
        // The app's own switches and lists.
        _ if ["app.", "ui.", "options.", "help."].iter().any(|p| id.starts_with(p)) => OpenCell::Keep,
        // A question changes nothing.
        _ if gridcraft_engine::find_command(id).is_some_and(|c| !c.journal) => OpenCell::Keep,
        _ => OpenCell::Enter,
    }
}

/// Where a paste asked for now would go, to tell on a late answer that the place is still there.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct PastePlace {
    doc: u64,
    sheet: u64,
    cell: Option<(u64, gridcraft_engine::core::CellRef)>,
    selection: Vec<gridcraft_engine::core::RangeRef>,
}

const MOVED: &str = "The cell you were typing in was moved or deleted, so this can't be entered. Copy the text, then press Escape.";
const OTHER_SHEET: &str = "Your formula was entered on its own sheet, which is shown now. Nothing else was done.";
const NOT_EMPTY: &str = "Choose an empty cell for the function. What you typed was entered.";

impl SheetApp {
    /// Runs a command for a program (a link made of a typed address, a picture that finished
    /// loading) and not for a person: the open cell stays exactly as it is.
    pub fn run_beside(&mut self, id: &str, params: Json) -> Result<Json, String> {
        let r = self.run_now(id, params);
        self.note_copy(id, &r);
        r
    }

    /// [`run_beside`](Self::run_beside), showing the reason when the command is refused.
    pub fn run_beside_or_alert(&mut self, id: &str, params: Json) {
        if let Err(e) = self.run_beside(id, params) {
            self.alert(e);
        }
    }

    /// Does what [`open_cell_rule`] says with the open cell. `Some` when that was all there is to do.
    pub(super) fn apply_open_cell_rule(&mut self, id: &str, params: &Json) -> Option<Result<Json, String>> {
        let ed = self.editor.as_ref()?;
        let rule = open_cell_rule(id);
        let enter = match rule {
            OpenCell::Keep => false,
            OpenCell::Enter => true,
            OpenCell::Navigate => !(ed.is_formula() || ed.python),
            OpenCell::Undo | OpenCell::Redo => {
                let key = if rule == OpenCell::Undo { egui::Key::Z } else { egui::Key::Y };
                self.send_to_open_cell(egui::Event::Key {
                    key,
                    physical_key: None,
                    pressed: true,
                    repeat: false,
                    modifiers: egui::Modifiers::COMMAND,
                });
                return Some(Ok(Json::Null));
            }
            OpenCell::Function => {
                let sum = id == "formulas.autoSum";
                let name = match params.get(if sum { "function" } else { "name" }).and_then(Json::as_str) {
                    Some(name) => name.to_ascii_uppercase(),
                    None if sum => "SUM".into(),
                    // The list of functions opens over the cell.
                    None => return self.ready_for_function().err().map(Err),
                };
                if self.function_in_open_formula(&name, sum) {
                    return Some(Ok(Json::Null));
                }
                return self.ready_for_function().err().map(Err);
            }
        };
        if !enter {
            return None;
        }
        self.enter_open_cell().err().map(Err)
    }

    /// Enters the open cell and text box before something acts on the sheet. When the text can't
    /// be entered (its cell is gone or locked, half a formula, a rule of the cell) the reason is
    /// shown, the cell stays open with every letter, and the caller does nothing. The same when
    /// entering brought back the sheet the formula was started on: what the person pointed at is
    /// no longer on the screen.
    pub fn enter_open_cell(&mut self) -> Result<(), String> {
        let sheet = |app: &Self| app.session.active().and_then(|d| Some((d.uid, d.wb.active()?.uid.get())));
        let before = sheet(self);
        self.settle_drafts()?;
        if sheet(self) == before {
            return Ok(());
        }
        self.message = Some(("GridCraft".into(), OTHER_SHEET.into()));
        Err(OTHER_SHEET.into())
    }

    /// Why the open cell's text can't be entered, before trying: entering would drop the text
    /// (its cell is gone or locked) or keep a formula that isn't finished.
    pub(super) fn cannot_enter(&self) -> Option<String> {
        let ed = self.editor.as_ref()?;
        // Another window's draft is judged there.
        if self.draft_elsewhere() {
            return None;
        }
        let d = self.session.active()?;
        let Some(sheet) = ed.sheet_in(&d.wb) else { return Some(MOVED.into()) };
        if ed.original.as_ref() == Some(&ed.text) {
            return None;
        }
        if let Some(why) = self.session.locked_cell_message(sheet, ed.cell) {
            return Some(why);
        }
        if ed.python || !ed.text.starts_with('=') {
            return None;
        }
        match formula_locale::canonical(&ed.text, ed.locale, &d.wb, sheet, ed.cell) {
            Ok(text) => gridcraft_engine::cmd::edit::formula_problem(&text),
            Err(e) => Some(clean_error(&e.to_string())),
        }
    }

    /// The function goes into the open formula at the caret, with the caret between its brackets.
    /// `false` when no formula is open.
    pub(crate) fn function_in_open_formula(&mut self, name: &str, closed: bool) -> bool {
        let Some(ed) = self.editor.as_ref().filter(|ed| ed.is_formula()) else { return false };
        let name = self
            .session
            .active()
            .map(|d| formula_locale::completion_name(name, ed.locale, &d.wb, ed.sheet).to_string())
            .unwrap_or_else(|| name.to_string());
        let Some(ed) = self.editor.as_mut() else { return false };
        ed.insert_at_caret(&format!("{name}({}", if closed { ")" } else { "" }));
        if closed {
            ed.caret -= 1;
            ed.anchor = ed.caret;
        }
        self.session.mode = if ed.can_point() { gridcraft_engine::Mode::Point } else { gridcraft_engine::Mode::Edit };
        true
    }

    /// Text that is no formula is entered before a function is chosen. The function would replace
    /// it, so it then asks for an empty cell.
    pub(super) fn ready_for_function(&mut self) -> Result<(), String> {
        if self.editor.as_ref().is_none_or(|ed| ed.is_formula()) {
            return Ok(());
        }
        self.enter_open_cell()?;
        let filled = self.session.active().is_some_and(|d| d.wb.active().is_some_and(|sh| !sh.input_text(d.selection.active).is_empty()));
        if !filled {
            return Ok(());
        }
        self.message = Some(("GridCraft".into(), NOT_EMPTY.into()));
        Err(NOT_EMPTY.into())
    }

    /// A key or a paste for the open cell's box: it gets it when it is drawn next.
    pub(super) fn send_to_open_cell(&mut self, event: egui::Event) {
        self.for_open_cell.push(event);
    }

    /// The editor of `cell` on the sheet shown is let go: something chosen for the cell replaces it.
    pub(crate) fn drop_draft_of(&mut self, cell: gridcraft_engine::core::CellRef) {
        if self.editor.as_ref().is_some_and(|ed| ed.cell == cell && self.view_key() == Some((ed.doc, ed.sheet))) {
            self.cancel_edit();
        }
    }

    /// Puts the open cell's draft aside, with what was typed ahead for it, while the host asks
    /// whether the cell may be changed. Nothing is entered or lost: it goes on with
    /// [`resume_editor`](Self::resume_editor), or ends by clearing `held_editor`.
    pub fn hold_editor(&mut self) {
        let Some(ed) = self.editor.take() else { return };
        self.session.mode = gridcraft_engine::Mode::Ready;
        self.held_editor = Some(ed);
        let ahead = std::mem::take(&mut self.typed_ahead.1);
        self.type_in_held(&ahead);
    }

    /// Letters, pastes and Backspaces typed while the draft is put aside, in their order.
    pub fn type_in_held(&mut self, events: &[egui::Event]) {
        let Some(ed) = self.held_editor.as_mut() else { return };
        events.iter().filter(|e| is_letter(e)).for_each(|e| type_letter(ed, e));
    }

    /// The draft that was put aside is open again, with the caret where typing left it.
    pub fn resume_editor(&mut self) {
        let Some(mut ed) = self.held_editor.take() else { return };
        self.for_open_cell.clear();
        (ed.request_focus, ed.sync_caret, ed.new_box) = (true, true, true);
        self.session.mode = if ed.enter_mode { gridcraft_engine::Mode::Enter } else { gridcraft_engine::Mode::Edit };
        self.editor = Some(ed);
    }

    fn paste_place(&self) -> Option<PastePlace> {
        let d = self.session.active()?;
        Some(PastePlace {
            doc: d.uid,
            sheet: d.wb.active()?.uid.get(),
            cell: self.editor.as_ref().map(|ed| (ed.sheet_uid, ed.cell)),
            selection: d.selection.ranges.clone(),
        })
    }

    /// Remembers where a paste was asked for, for an answer that comes later.
    pub(super) fn note_paste_place(&mut self) {
        self.paste_asked = self.paste_place();
    }

    /// The clipboard's text arrived after Paste was chosen. It goes in only where it was asked
    /// for: `false`, with nothing pasted, when another cell is open or selected by now.
    pub fn paste_answer(&mut self, text: String) -> bool {
        if self.paste_asked.is_none() || self.paste_asked != self.paste_place() {
            return false;
        }
        self.paste_external(text);
        self.note_paste_place();
        true
    }
}

/// Lets the open cell's box have what [`SheetApp::send_to_open_cell`] left for it, as if it was
/// pressed with the caret there. Returns the events to take back out of the input afterwards.
pub(crate) fn give_events(app: &mut SheetApp, ui: &egui::Ui, id: egui::Id) -> Vec<egui::Event> {
    // The click that chose the command still takes the focus this frame.
    if app.for_open_cell.is_empty() || app.dialog.is_some() || app.message.is_some() {
        return Vec::new();
    }
    if ui.input(|i| i.pointer.any_pressed() || i.pointer.any_released()) {
        ui.ctx().request_repaint();
        return Vec::new();
    }
    let events = std::mem::take(&mut app.for_open_cell);
    ui.ctx().memory_mut(|m| m.request_focus(id));
    ui.ctx().input_mut(|i| i.events.splice(0..0, events.iter().cloned()).for_each(drop));
    events
}

/// Takes the events of [`give_events`] out again, so nothing else acts on them.
pub(crate) fn take_back(ui: &egui::Ui, events: &[egui::Event]) {
    ui.ctx().input_mut(|i| {
        for e in events {
            if let Some(at) = i.events.iter().position(|x| x == e) {
                i.events.remove(at);
            }
        }
    });
}

/// What changes the text of a box by itself: letters, a paste, a plain Backspace.
fn is_letter(e: &egui::Event) -> bool {
    matches!(e, egui::Event::Text(_) | egui::Event::Paste(_))
        || matches!(e, egui::Event::Key { key: egui::Key::Backspace, pressed: true, modifiers, .. } if modifiers.is_none())
}

/// Types one [`is_letter`] event into a draft that isn't drawn.
fn type_letter(ed: &mut crate::editor::EditState, e: &egui::Event) {
    match e {
        egui::Event::Text(t) | egui::Event::Paste(t) => ed.insert_at_caret(t),
        _ => {
            if ed.caret == ed.anchor || ed.sync_caret {
                ed.anchor = ed.caret.saturating_sub(1);
            }
            ed.sync_caret = false;
            ed.insert_at_caret("");
        }
    }
}

/// Letters typed in the same frame as a press outside the box, before it: the box loses the focus
/// to the press before it reads them, so they go in here (a fast typist's last letters were lost).
pub(crate) fn letters_before_press(app: &mut SheetApp, ui: &egui::Ui, id: egui::Id) {
    if app.message.is_some() || app.dialog.is_some() || ui.ctx().memory(|m| m.focused()) != Some(id) {
        return;
    }
    let field = ui.ctx().read_response(id).map(|r| r.interact_rect);
    let Some(ed) = app.editor.as_mut().filter(|ed| !ed.python) else { return };
    let Some(press) = ui.input(|i| {
        i.events.iter().position(|e| matches!(e, egui::Event::PointerButton { pressed: true, pos, .. } if !field.is_some_and(|f| f.contains(*pos))))
    }) else {
        return;
    };
    let before: Vec<egui::Event> = ui.ctx().input_mut(|i| {
        let (letters, rest): (Vec<egui::Event>, Vec<egui::Event>) = i.events.drain(..press).partition(is_letter);
        i.events.splice(0..0, rest).for_each(drop);
        letters
    });
    if before.is_empty() {
        return;
    }
    for e in &before {
        type_letter(ed, e);
    }
    // The press goes where it was made: the box doesn't take the focus back.
    ed.request_focus = false;
}
