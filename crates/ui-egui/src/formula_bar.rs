//! The formula bar (Name Box, ✕ ✓ fx, the PY badge, formula field) and the shared cell editor
//! widget. In Python mode the field is the code editor.

use egui::{FontId, Key, Rect, Sense, Stroke, StrokeKind, TextEdit, pos2, vec2};
use serde_json::json;

use crate::SheetApp;
use crate::code_editor::{self, FieldOptions, Lang};
use crate::editor::formula_refs;
use crate::icons::{self, Icon};
use crate::theme::{self, Tokens};

/// Lines the formula bar (and the in-cell editor) grows to before it scrolls.
pub const MAX_LINES: usize = 5;
/// The most lines a drag of the bar's bottom edge can give it (the window caps it at half its
/// height first).
pub const MAX_DRAG_LINES: usize = 100;
/// How far the bar's bottom edge reaches up into the bar as a resize handle (its bottom margin).
const HANDLE: f32 = 4.0;
/// What an expanded bar leaves below it: the status bar (26) and sheet tabs (32), and the
/// worksheet's column headings and two rows, so the grid never disappears in a short window.
const KEEP_BELOW: f32 = 26.0 + 32.0 + crate::grid::COL_HEADER_H + 2.0 * gridcraft_engine::model::DEFAULT_ROW_HEIGHT;
/// The bar's height at one line.
const ONE_LINE: f32 = 30.0;
/// What the bar adds around the field's rows: the panel's margins (3 + 3), the field's (3 + 3)
/// and two pixels for the rounding to the pixel grid.
const PAD: f32 = 14.0;

/// The bar's height for one line of a font whose rows are `row_h` tall: Excel's 30 px, unless
/// the rows need more (the Windows UI font's row is 17.28 px). Every line counted must fit in
/// the field, whatever the font; `n` lines take `one_line(row_h) + (n - 1) * row_h`.
pub fn one_line(row_h: f32) -> f32 {
    ONE_LINE.max(row_h + PAD)
}
/// How long the bar takes to grow or shrink to a new line count.
const EASE_SECONDS: f32 = 0.12;

/// Where the formula bar put its parts last frame (for tests).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct BarLayout {
    pub name_box: Rect,
    /// ✕ ✓ fx.
    pub buttons: Rect,
    pub field: Rect,
    pub height: f32,
    /// Laid-out lines of the content (wrapped to the field), and how many show without scrolling.
    pub lines: usize,
    pub visible_lines: usize,
    /// The caret while editing in the bar.
    pub caret: Option<Rect>,
    /// The bottom edge that resizes the bar.
    pub handle: Rect,
}

impl Default for BarLayout {
    fn default() -> Self {
        BarLayout {
            name_box: Rect::NOTHING,
            buttons: Rect::NOTHING,
            field: Rect::NOTHING,
            height: 0.0,
            lines: 1,
            visible_lines: 1,
            caret: None,
            handle: Rect::NOTHING,
        }
    }
}

impl BarLayout {
    /// Returns the stable widget id used for the formula-bar layout state.
    pub fn id() -> egui::Id {
        egui::Id::unique("formula_bar.layout")
    }

    /// Last frame's layout.
    pub fn get(ctx: &egui::Context) -> BarLayout {
        ctx.data(|d| d.get_temp(Self::id())).unwrap_or_default()
    }
}

/// What the editor widget laid out: its line count and caret.
#[derive(Clone, Copy, Debug, Default)]
pub struct EditorInfo {
    pub lines: usize,
    pub caret: Option<Rect>,
}

/// Draws the formula bar: line-count-driven height, Name Box, cancel/enter/Fx buttons, the editable field, muted read-only spill text and the expansion chevron.
pub fn show(app: &mut SheetApp, ui: &mut egui::Ui) {
    let t = Tokens::get(ui.ctx());
    let font = theme::ui_font(13.0);
    let row_h = ui.ctx().fonts_mut(|f| f.row_height(&font));
    let last = BarLayout::get(ui.ctx());
    // Height follows the content's line count (last frame's), 1 to MAX_LINES; expanded (the
    // chevron), it is the height the bottom edge was dragged to. It eases only when that target
    // changes.
    let most = max_lines(ui.ctx().content_rect().height(), ui.available_rect_before_wrap().height(), row_h);
    // Sheets: one line until the chevron expands it; long text runs on past the edge.
    let sheets_one_line = Tokens::get(ui.ctx()).sheets_formula_bar;
    let lines = if app.ui.formula_bar_expanded {
        app.ui.formula_bar_lines.clamp(1, most)
    } else if sheets_one_line {
        1
    } else {
        last.lines.clamp(1, MAX_LINES)
    };
    let target = one_line(row_h) + (lines - 1) as f32 * row_h;
    let h = ui.ctx().animate_value_with_time(egui::Id::unique("formula_bar.height"), target, EASE_SECONDS);
    let mut layout = BarLayout { height: h, ..Default::default() };
    let panel = egui::Panel::top("formula_bar")
        .exact_size(h)
        .frame(egui::Frame::NONE.fill(t.window).inner_margin(egui::Margin { left: 8, right: 8, top: 3, bottom: 3 }))
        .show(ui, |ui| {
            // Top-aligned: the Name Box and buttons stay on the first line as the field grows.
            ui.with_layout(egui::Layout::left_to_right(egui::Align::Min), |ui| {
                ui.spacing_mut().item_spacing.x = 4.0;
                layout.name_box = name_box(app, ui, &t);
                ui.add_space(4.0);
                let editing = app.editor.is_some();
                let c = if editing { t.text } else { t.text_disabled };
                let mut buttons = Rect::NOTHING;
                if t.sheets_formula_bar {
                    // A thin divider between the Name Box and fx, as in Sheets.
                    let (r, _) = ui.allocate_exact_size(vec2(1.0, 24.0), Sense::hover());
                    ui.painter().vline(r.center().x, egui::Rangef::new(r.top() + 3.0, r.bottom() - 3.0), Stroke::new(1.0, t.gridline));
                    ui.add_space(4.0);
                } else {
                    let cancel = crate::widgets::icon_button(ui, Icon::Close, c, "Cancel", vec2(22.0, 24.0));
                    if cancel.clicked() && editing {
                        app.cancel_edit();
                    }
                    if crate::widgets::icon_button(ui, Icon::Check, c, "Enter", vec2(22.0, 24.0)).clicked() && editing {
                        app.commit_edit(0, 0, false, false);
                    }
                    buttons = cancel.rect;
                }
                let fx = if t.sheets_formula_bar {
                    crate::widgets::icon_button_sized(ui, Icon::Fx, t.text_dim, "Insert Function", vec2(32.0, 24.0), 22.0)
                } else {
                    crate::widgets::icon_button(ui, Icon::Fx, t.text, "Insert Function", vec2(26.0, 24.0))
                };
                if fx.clicked() {
                    app.open_dialog("insertFunction", json!({}));
                }
                layout.buttons = buttons.union(fx.rect);
                if let Some(badge) = python_badge(app, ui, &t) {
                    layout.buttons = layout.buttons.union(badge);
                }
                ui.add_space(4.0);
                // The formula field fills the rest, as tall as the bar.
                let avail = ui.available_width() - 24.0;
                let field = Rect::from_min_size(ui.cursor().min, vec2(avail, ui.available_height()));
                if !t.sheets_formula_bar {
                    ui.painter().rect_filled(field, 4.0, t.input_bg);
                    ui.painter().rect_stroke(field, 4.0, Stroke::new(1.0, t.input_border), StrokeKind::Inside);
                }
                let inner = field.shrink2(vec2(6.0, 3.0));
                let mut child = ui.new_child(egui::UiBuilder::new().max_rect(inner));
                let id = egui::Id::unique("gridcraft.formula_bar");
                // A spill child shows its anchor's formula muted and read-only.
                let read_only = active_spill_anchor(app).is_some();
                let info = if app.editor.is_some() {
                    editor_widget(app, &mut child, id, font.clone(), true, inner.width(), inner.height())
                } else {
                    // Show the active cell's content (a Python cell's code in the code editor's
                    // colours); clicking starts editing in the bar.
                    let text = active_input(app);
                    let color = if read_only { t.text_disabled } else { t.text };
                    let galley = if active_python(app).is_some() && !read_only {
                        let job = code_editor::layout_job(&text, Lang::Python, &code_editor::font(), color, &t.syntax, inner.width());
                        child.fonts_mut(|f| f.layout_job(job))
                    } else {
                        let order = app.session.active().and_then(|doc| cell_reading_order(app, doc.wb.active_sheet(), doc.selection.active));
                        let direction = crate::text_direction::cell_direction(order, &text);
                        let wrap = if t.sheets_formula_bar && !app.ui.formula_bar_expanded { f32::INFINITY } else { inner.width() };
                        // A formula shows in the same colours as while editing it (Sheets-style hosts).
                        if t.sheets_formula_bar && !read_only && text.trim_start().starts_with('=') {
                            let mut job = formula_job(&text, &crate::editor::formula_refs(&text), &font, color, &t, false);
                            job.direction = direction;
                            job.wrap.max_width = wrap;
                            child.painter().layout_job(job)
                        } else {
                            child.painter().layout_job(egui::text::LayoutJob { direction, ..egui::text::LayoutJob::simple(text, font.clone(), color, wrap) })
                        }
                    };
                    let lines = galley.rows.len();
                    // Each cell's view starts at its top: the offset is kept per cell, not per bar.
                    let shown = app.session.active().map(|d| (d.uid, d.wb.active_sheet(), d.selection.active.row, d.selection.active.col));
                    egui::ScrollArea::vertical().id_salt(id.with(("view", shown))).max_height(inner.height()).auto_shrink([false, true]).show(
                        &mut child,
                        |ui| {
                            if t.sheets_formula_bar {
                                // Sheets: a press in the bar starts editing there, with the caret
                                // where it was pressed; the text isn't selectable while not
                                // editing (a selection there made Ctrl+C copy the whole cell).
                                let shown = galley.clone();
                                let r = ui.add(egui::Label::new(galley).selectable(false).sense(Sense::click_and_drag()));
                                if (r.is_pointer_button_down_on() || r.clicked()) && !read_only {
                                    let caret = r.interact_pointer_pos().map(|p| shown.cursor_from_pos(p - r.rect.min).index);
                                    app.begin_edit(None, true);
                                    if let (Some(c), Some(ed)) = (caret, app.editor.as_mut()) {
                                        ed.caret = usize::from(c).min(ed.text.chars().count());
                                    }
                                }
                            } else if ui.add(egui::Label::new(galley).sense(Sense::click())).clicked() && !read_only {
                                app.begin_edit(None, true);
                            }
                        },
                    );
                    if !read_only && ui.interact(field, id.with("click"), Sense::click()).clicked() {
                        app.begin_edit(None, true);
                    }
                    EditorInfo { lines, caret: None }
                };
                layout.field = field;
                layout.lines = info.lines.max(1);
                layout.visible_lines = ((inner.height() / row_h).floor() as usize).max(1);
                layout.caret = info.caret;
                ui.allocate_space(vec2(avail, field.height()));
                let chevron = if app.ui.formula_bar_expanded { Icon::ChevronUp } else { Icon::Chevron };
                if crate::widgets::icon_button(ui, chevron, t.text_dim, "Expand formula bar", vec2(20.0, 24.0)).clicked() {
                    app.ui.formula_bar_expanded = !app.ui.formula_bar_expanded;
                }
            });
        });
    layout.handle = resize_handle(app, ui, panel.response.rect, row_h, most);
    ui.ctx().data_mut(|d| d.insert_temp(BarLayout::id(), layout));
}

/// The most lines the bar takes in a window `window_h` tall with `room` left under the ribbon:
/// half the window, as in Excel (never fewer than the chevron's [`MAX_LINES`]), and no more than
/// leaves [`KEEP_BELOW`] for the status bar, sheet tabs and a few rows of the grid.
fn max_lines(window_h: f32, room: f32, row_h: f32) -> usize {
    let lines_in = |h: f32| {
        let fit = ((h - one_line(row_h)) / row_h).floor();
        if fit.is_finite() && fit > 0.0 { fit as usize + 1 } else { 1 }
    };
    lines_in(window_h * 0.5).clamp(MAX_LINES, MAX_DRAG_LINES).min(lines_in(room - KEEP_BELOW))
}

/// The lines a bar whose top is at `top` shows with its bottom edge dragged to `y`, in whole lines.
fn dragged_lines(y: f32, top: f32, row_h: f32, most: usize) -> usize {
    let extra = ((y - top - one_line(row_h)) / row_h).round();
    if extra.is_finite() && extra > 0.0 { (extra as usize + 1).min(most) } else { 1 }
}

/// The bar's bottom edge: dragging it sets the bar's height in whole lines, as in Excel. The bar
/// follows the pointer; the release runs `view.expandFormulaBar` with the lines, so one drag is
/// one step (one line collapses the bar).
fn resize_handle(app: &mut SheetApp, ui: &mut egui::Ui, bar: Rect, row_h: f32, most: usize) -> Rect {
    let handle = Rect::from_x_y_ranges(bar.x_range(), (bar.bottom() - HANDLE)..=bar.bottom());
    let resp = ui.interact(handle, egui::Id::unique("formula_bar.resize"), Sense::drag());
    let name = app.ui.language.tr("Resize formula bar");
    resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, name));
    if resp.hovered() || resp.dragged() {
        ui.ctx().set_cursor_icon(egui::CursorIcon::ResizeVertical);
    }
    // The state before the drag: the preview changes it, the release puts it back for the command.
    let before = resp.id.with("before");
    if resp.drag_started() {
        let state = (app.ui.formula_bar_expanded, app.ui.formula_bar_lines);
        ui.ctx().data_mut(|d| d.insert_temp(before, state));
    }
    if let Some(p) = resp.interact_pointer_pos().filter(|_| resp.dragged() || resp.drag_stopped()) {
        let lines = dragged_lines(p.y, bar.top(), row_h, most);
        if resp.drag_stopped() {
            if let Some((expanded, kept)) = ui.ctx().data_mut(|d| d.remove_temp::<(bool, usize)>(before)) {
                (app.ui.formula_bar_expanded, app.ui.formula_bar_lines) = (expanded, kept);
            }
            app.run_or_alert("view.expandFormulaBar", json!({"lines": lines}));
        } else {
            app.ui.formula_bar_expanded = lines > 1;
            if lines > 1 {
                app.ui.formula_bar_lines = lines;
            }
            ui.ctx().request_repaint();
        }
    }
    handle
}

/// Resolve ownership on every frame; never cache a spill range in presentation state.
pub(crate) fn active_spill_anchor(app: &SheetApp) -> Option<gridcraft_engine::core::CellRef> {
    let d = app.session.active()?;
    let sh = d.wb.active()?;
    let at = sh.merge_at(d.selection.active).map(|m| m.start).unwrap_or(d.selection.active);
    sh.spill_anchor(at)
}

fn cell_reading_order(app: &SheetApp, sheet_index: usize, cell: gridcraft_engine::core::CellRef) -> Option<gridcraft_engine::model::ReadingOrder> {
    let doc = app.session.active()?;
    let sheet = doc.wb.sheet(sheet_index)?;
    let cell = sheet.merge_at(cell).map_or(cell, |range| range.start);
    let base = doc.wb.styles.get(sheet.style_id(cell)).align.reading_order;
    let a_rule_sets_reading_order = sheet
        .cond_formats
        .iter()
        .any(|cf| cf.ranges.iter().any(|r| r.contains(cell)) && cf.rule.style().is_some_and(|style| style.align.reading_order.is_some()));
    if !a_rule_sets_reading_order {
        return base;
    }
    gridcraft_engine::cf::CfCache::default()
        .look(&doc.wb, sheet_index, cell)
        .and_then(|look| look.style)
        .and_then(|style| style.align.reading_order)
        .or(base)
}

/// The active cell's Python cell (itself, or the anchor whose result spills over it): its sheet,
/// cell and code.
pub(crate) fn active_python(app: &SheetApp) -> Option<(usize, gridcraft_engine::core::CellRef, std::sync::Arc<gridcraft_engine::model::PyCode>)> {
    let d = app.session.active()?;
    let sh = d.wb.active()?;
    let a = sh.merge_at(d.selection.active).map(|m| m.start).unwrap_or(d.selection.active);
    let at = sh.spill_anchor(a).unwrap_or(a);
    sh.cell(at).and_then(|c| c.py.clone()).map(|py| (d.wb.active_sheet(), at, py))
}

fn active_input(app: &SheetApp) -> String {
    let Some(d) = app.session.active() else { return String::new() };
    let Some(sh) = d.wb.active() else { return String::new() };
    let a = sh.merge_at(d.selection.active).map(|m| m.start).unwrap_or(d.selection.active);
    if let Some(picture) = sh.cell_pictures.get(&a) {
        return if picture.alt.is_empty() { "Picture in cell".into() } else { format!("Picture: {}", picture.alt) };
    }
    // Python code is shown as it is: it isn't a formula to translate or a value to format. Like
    // a formula, it stays out of view in a Hidden cell on a protected sheet.
    if let Some((_, at, py)) = active_python(app) {
        if gridcraft_engine::display::formula_hidden(&d.wb, sh, at) {
            return String::new();
        }
        return py.code.clone();
    }
    if let Some(anchor) = sh.spill_anchor(a) {
        if gridcraft_engine::display::formula_hidden(&d.wb, sh, anchor) {
            return String::new();
        }
        return sh
            .cell(anchor)
            .map(|c| crate::formula_locale::display(&c.input_text(), app.ui.language.formula_locale(), &d.wb, d.wb.active_sheet()))
            .unwrap_or_default();
    }
    if let Some(c) = sh.cell(a) {
        // A Hidden cell on a protected sheet shows neither its formula nor its Python code.
        if (c.formula.is_some() || c.py.is_some()) && d.wb.styles.get(c.style).protection.hidden && sh.is_protected() {
            return String::new();
        }
        return if let Some(f) = &c.formula {
            let shown = crate::formula_locale::display(&c.input_text(), app.ui.language.formula_locale(), &d.wb, d.wb.active_sheet());
            // A legacy array formula shows in braces (`{=A1:A2*2}`), as `Cell::bar_text` does.
            // In Sheets mode it shows as ARRAYFORMULA(…), the way Google Sheets writes it.
            if f.array.is_some() && app.ui.sheets_keys {
                sheets_array_wrap(&shown)
            } else if f.array.is_some() {
                format!("{{{shown}}}")
            } else {
                shown
            }
        } else {
            gridcraft_engine::display::edit_text(&d.wb, sh, a)
        };
    }
    String::new()
}

/// `=X` as Google Sheets' `=ARRAYFORMULA(X)` (left as it is when it already is one, or isn't a formula).
pub fn sheets_array_wrap(text: &str) -> String {
    match text.strip_prefix('=') {
        Some(body) if !body.trim_start().to_ascii_uppercase().starts_with("ARRAYFORMULA(") => format!("=ARRAYFORMULA({body})"),
        _ => text.to_string(),
    }
}

/// Ctrl+Alt+Shift+P, and Cmd+Option+Shift+P on macOS: Python mode on or off.
pub fn is_python_shortcut(ev: &egui::Event) -> bool {
    matches!(ev, egui::Event::Key { key: Key::P, pressed: true, modifiers: m, .. } if m.shift && m.alt && (m.ctrl || m.command || m.mac_cmd))
}

/// Takes Ctrl+Alt+Shift+P out of this pass's input; whether it was there.
fn take_python_shortcut(i: &mut egui::InputState) -> bool {
    let found = i.events.iter().any(is_python_shortcut);
    if found {
        i.events.retain(|e| !is_python_shortcut(e));
    }
    found
}

/// What a key in Python mode does, besides editing the code.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum PythonKey {
    /// Ctrl+Enter (Cmd+Enter on macOS): put the code in the cell.
    Commit,
    /// Esc: cancel the edit.
    Cancel,
    /// Ctrl+Alt+Shift+P: leave Python mode.
    Leave,
}

fn python_key(ev: &egui::Event) -> Option<PythonKey> {
    match ev {
        egui::Event::Key { key: Key::Enter, pressed: true, modifiers: m, .. } if (m.ctrl || m.command || m.mac_cmd) && !m.alt => {
            Some(PythonKey::Commit)
        }
        egui::Event::Key { key: Key::Escape, pressed: true, .. } => Some(PythonKey::Cancel),
        _ if is_python_shortcut(ev) => Some(PythonKey::Leave),
        _ => None,
    }
}

/// The PY badge beside fx: shown in Python mode and on a selected Python cell. Clicking it
/// switches Python mode, as Ctrl+Alt+Shift+P does. Returns its rect when shown.
fn python_badge(app: &mut SheetApp, ui: &mut egui::Ui, t: &Tokens) -> Option<Rect> {
    let show = match &app.editor {
        Some(ed) => ed.python,
        None => active_python(app).is_some(),
    };
    if !show {
        return None;
    }
    let text = ui.painter().layout_no_wrap("PY".into(), theme::ui_bold(11.0), t.on_badge);
    let (rect, resp) = ui.allocate_exact_size(vec2(text.size().x + 12.0, 24.0), Sense::click());
    let pill = Rect::from_center_size(rect.center(), vec2(rect.width(), 18.0));
    ui.painter().rect_filled(pill, 4.0, t.badge_py);
    ui.painter().galley(pill.center() - text.size() / 2.0, text, t.on_badge);
    let label = app.ui.language.tr("Python Mode").to_string();
    resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, &label));
    let resp = resp.on_hover_text(format!("{label} (Ctrl+Alt+Shift+P)"));
    if resp.clicked() {
        app.toggle_python_mode();
    }
    Some(rect)
}

/// Draws the Name Box and its name dropdown; Enter jumps to a reference or known name (or defines a new name) and is consumed so the grid does not move down.
fn name_box(app: &mut SheetApp, ui: &mut egui::Ui, t: &Tokens) -> Rect {
    let id = egui::Id::unique("gridcraft.name_box");
    let shown = app.name_box_text();
    let mut text = app.name_box.clone().unwrap_or(shown.clone());
    let rect = Rect::from_min_size(ui.cursor().min, vec2(118.0, 24.0));
    if !t.sheets_formula_bar {
        ui.painter().rect_filled(rect, 4.0, t.input_bg);
        ui.painter().rect_stroke(rect, 4.0, Stroke::new(1.0, t.input_border), StrokeKind::Inside);
    }
    let mut child = ui.new_child(egui::UiBuilder::new().max_rect(Rect::from_min_size(rect.min + vec2(6.0, 3.0), vec2(96.0, 18.0))));
    // The box has no visible label of its own: screen readers and the strict accessibility check
    // need a name (egui 0.37 makes unnamed text inputs a test failure).
    let accessible_name = app.ui.language.tr("Name Box").to_string();
    let resp = child
        .add(TextEdit::singleline(&mut text).id(id).frame(egui::Frame::NONE).font(theme::ui_font(13.0)).desired_width(96.0))
        .accessible_name(accessible_name);
    if resp.gained_focus() {
        app.name_box = Some(shown.clone());
    }
    if resp.changed() {
        app.name_box = Some(text.clone());
    }
    if resp.lost_focus() {
        if ui.input(|i| i.key_pressed(Key::Enter)) {
            // The Enter that commits the Name Box is used up here. Left in the frame's input, the
            // grid (drawn after the formula bar, and focused again now the box let go) would read
            // it as its own Enter and move the active cell one row down from the jump target (#247).
            ui.input_mut(|i| i.events.retain(|e| !matches!(e, egui::Event::Key { key: Key::Enter, .. })));
            let target = text.trim().to_string();
            if !target.is_empty() && target != shown {
                // A new name for the selection, or a place to go.
                let is_ref = gridcraft_engine::core::RangeRef::parse(target.split('!').next_back().unwrap_or("")).is_some();
                let known = app.session.active().is_some_and(|d| d.wb.name(&target, d.wb.active_sheet()).is_some() || d.wb.table(&target).is_some());
                let r = if is_ref || known {
                    app.run("edit.goTo", json!({"reference": target}))
                } else {
                    app.run("formulas.defineName", json!({"name": target}))
                };
                if let Err(e) = r {
                    app.message = Some(("GridCraft".into(), crate::clean_error(&e)));
                }
                app.grid.ensure_visible = true;
            }
        }
        app.name_box = None;
    }
    ui.allocate_space(vec2(118.0, 24.0));
    // Dropdown of names. Names starting with "_" are a host's or Excel's own bookkeeping
    // (StarSheets keeps protected ranges as `_sc_protect<n>`): not shown, as in Sheets.
    let names: Vec<(String, String)> = app
        .session
        .active()
        .map(|d| {
            d.wb.names
                .iter()
                .filter(|n| !n.hidden && !n.name.starts_with('_'))
                .map(|n| (n.name.clone(), n.formula.trim_start_matches('=').replace('$', "")))
                .collect()
        })
        .unwrap_or_default();
    let mb = Rect::from_min_size(pos2(rect.right() - 16.0, rect.top() + 4.0), vec2(14.0, 16.0));
    icons::paint(ui.painter(), mb, Icon::Chevron, t.text_dim);
    let r = ui.interact(mb, id.with("drop"), Sense::click());
    let look = app.ui.menu_look;
    egui::Popup::menu(&r).show(|ui| {
        // A host's menu look (StarSheets): Sheets' rows (name, its range on the right), then
        // "Manage named ranges".
        if let Some(l) = look {
            let width = (l.style)(ui);
            if names.is_empty() {
                ui.add_enabled(false, (l.row)("No named ranges", ""));
            }
            for (n, range) in names {
                if ui.add_sized([width, 32.0], (l.row)(&n, &range)).clicked() {
                    let _ = app.run("edit.goTo", json!({"reference": n}));
                    app.grid.ensure_visible = true;
                    ui.close();
                }
            }
            (l.sep)(ui);
            if ui.add_sized([width, 32.0], (l.row)("Manage named ranges", "")).clicked() {
                app.open_dialog("nameManager", json!({}));
                ui.close();
            }
            return;
        }
        if names.is_empty() {
            ui.label(egui::RichText::new("No names defined").italics());
        }
        for (n, _) in names {
            if ui.button(&n).clicked() {
                let _ = app.run("edit.goTo", json!({"reference": n}));
                app.grid.ensure_visible = true;
            }
        }
    });
    rect
}

/// Backspace and Delete take back the AutoComplete proposal (Excel's selected rest), not a typed character.
fn dismiss_completion(i: &mut egui::InputState, completion: &mut Option<String>) {
    if completion.is_some() && (i.consume_key(egui::Modifiers::NONE, Key::Backspace) || i.consume_key(egui::Modifiers::NONE, Key::Delete)) {
        *completion = None;
    }
}

/// Column AutoComplete proposes only after typing: deleting characters (Backspace, Delete) brings no proposal back, as in Excel.
fn entry_shrank(chars_before: usize, text: &str) -> bool {
    text.chars().count() < chars_before
}

/// The editor's text field, the same in the cell and in the formula bar. Enter is the editor's
/// own key (it commits, and Alt+Enter breaks the line), so the field itself does nothing with it:
/// a message box over the editor takes Enter to close, and the field must not add a line then.
fn show_edit<'t>(
    edit: TextEdit<'t>,
    ui: &mut egui::Ui,
    id: egui::Id,
    font: FontId,
    width: f32,
    layouter: &'t mut dyn FnMut(&egui::Ui, &dyn egui::TextBuffer, f32) -> std::sync::Arc<egui::Galley>,
) -> egui::text_edit::TextEditOutput {
    edit.id(id)
        .frame(egui::Frame::NONE)
        .font(font)
        .desired_width(width)
        .desired_rows(1)
        .layouter(layouter)
        .lock_focus(true)
        .return_key(None)
        .event_filter(egui::EventFilter { tab: true, horizontal_arrows: true, vertical_arrows: true, escape: true })
        .show(ui)
}

/// The text editor used in the cell and in the formula bar (they share `app.editor`). It shows
/// `max_height` of text and scrolls beyond that, keeping the caret in view.
/// Where the in-cell editor (grid/editor.rs) leaves the edited cell's font colour.
pub(crate) const CELL_INK: &str = "gridcraft.cell_editor.ink";
/// (on screen, frame) of the in-cell editor, kept by grid/editor.rs (StarSheets 0137).
pub(crate) const CELL_EDITOR_SHOWN: &str = "gridcraft.cell_editor.shown";

pub fn editor_widget(app: &mut SheetApp, ui: &mut egui::Ui, id: egui::Id, font: FontId, multiline: bool, width: f32, max_height: f32) -> EditorInfo {
    use crate::app::open_cell;
    let bar = egui::Id::unique("gridcraft.formula_bar");
    let shown = app.view_key();
    let Some(ed) = app.editor.as_mut() else { return EditorInfo::default() };
    if std::mem::take(&mut ed.new_box) {
        for id in [bar, egui::Id::unique("gridcraft.cell_editor")] {
            if let Some(mut state) = TextEdit::load_state(ui.ctx(), id) {
                state.clear_undoer();
                state.store(ui.ctx(), id);
            }
        }
    }
    // The box being typed in; the bar while the edited sheet isn't the one shown.
    let typed_in = ed.python || ed.from_formula_bar == (id == bar) || (id == bar && shown != Some((ed.doc, ed.sheet)));
    open_cell::letters_before_press(app, ui, id);
    let given = if typed_in { open_cell::give_events(app, ui, id) } else { Vec::new() };
    let info = editor_field(app, ui, id, font, multiline, width, max_height);
    open_cell::take_back(ui, &given);
    info
}

fn editor_field(app: &mut SheetApp, ui: &mut egui::Ui, id: egui::Id, font: FontId, multiline: bool, width: f32, max_height: f32) -> EditorInfo {
    if app.editor.as_ref().is_some_and(|e| e.python) {
        // Python mode edits in the formula bar only.
        if id != egui::Id::unique("gridcraft.formula_bar") {
            return EditorInfo::default();
        }
        return python_editor(app, ui, id, width, max_height);
    }
    let Some(mut ed) = app.editor.take() else { return EditorInfo::default() };
    let mine = ed.from_formula_bar == (id == egui::Id::unique("gridcraft.formula_bar"));
    // Keys the editor handles itself (before the TextEdit sees them), only where it has focus.
    let focused = ui.ctx().memory(|m| m.focused());
    let has_focus = focused == Some(id) || (mine && (ed.request_focus || focused.is_none()));
    let EditorKeyOutcome { action, arrow, cancel, to_python } = editor_shortcuts(app, ui, id, &mut ed, mine, has_focus);
    // The text widget.
    let refs = formula_refs(&ed.text);
    let t = Tokens::get(ui.ctx());
    let on_sheet = id == egui::Id::unique("gridcraft.cell_editor");
    let cell_text_color = if on_sheet { t.cell_text } else { t.text };
    // Plain text in the cell keeps the cell's font colour (grid/editor.rs leaves it here).
    let cell_ink = if on_sheet {
        ui.ctx().data(|d| d.get_temp::<Option<egui::Color32>>(egui::Id::unique(CELL_INK))).flatten().unwrap_or(cell_text_color)
    } else {
        cell_text_color
    };
    let font2 = font.clone();
    let reading_order = cell_reading_order(app, ed.sheet, ed.cell);
    let mut layouter = move |ui: &egui::Ui, buf: &dyn egui::TextBuffer, wrap_width: f32| {
        let s = buf.as_str();
        // Plain text with a host spell check: unknown words underlined in red (not the last
        // word while it's still being typed).
        if !s.trim_start().starts_with('=')
            && let Some(known) = crate::spelling::get()
        {
            let mut job = egui::text::LayoutJob {
                direction: crate::text_direction::cell_direction(reading_order, s),
                keep_trailing_whitespace: true,
                ..Default::default()
            };
            let pieces = crate::spelling::pieces(s);
            let last = pieces.len().saturating_sub(1);
            for (i, (piece, word)) in pieces.into_iter().enumerate() {
                let mut f = egui::TextFormat::simple(font2.clone(), cell_ink);
                let typing = i == last;
                if word && !typing && piece.chars().count() > 1 && !known(piece) {
                    f.underline = egui::Stroke::new(1.5, egui::Color32::from_rgb(0xD9, 0x30, 0x25));
                }
                job.append(piece, 0.0, f);
            }
            job.wrap.max_width = if multiline { wrap_width } else { f32::INFINITY };
            return ui.fonts_mut(|f| f.layout_job(job));
        }
        let ink = if s.trim_start().starts_with('=') { cell_text_color } else { cell_ink };
        let mut job = formula_job(s, &refs, &font2, ink, &t, on_sheet);
        job.direction = crate::text_direction::cell_direction(reading_order, s);
        job.wrap.max_width = if multiline { wrap_width } else { f32::INFINITY };
        ui.fonts_mut(|f| f.layout_job(job))
    };
    let chars_before = ed.text.chars().count();
    // A dialog opened over the edit (Paste Name) takes the keyboard until it closes, and the
    // editor takes it back afterwards.
    let dialog_open = app.dialog.is_some();
    if dialog_open && mine {
        ed.request_focus = true;
        ed.keep_selection = true;
    }
    let synced = mine && !dialog_open && (ed.request_focus || ed.sync_caret);
    let edit = if multiline || ed.text.contains('\n') { TextEdit::multiline(&mut ed.text) } else { TextEdit::singleline(&mut ed.text) };
    let edit = edit.interactive(!dialog_open);
    let caret_index = ed.caret;
    // The in-cell editor grows with its text and never scrolls, so the field keeps its whole width
    // for the text (a scroll area would take the bar's width off it and wrap the text narrower
    // than the cell does). The formula bar shows its lines and scrolls past them.
    let mut output = if on_sheet {
        show_edit(edit, ui, id, font, width, &mut layouter)
    } else {
        egui::ScrollArea::vertical()
            .id_salt(id.with("scroll"))
            .max_height(max_height.max(1.0))
            .auto_shrink([false, true])
            .show(ui, |ui| {
                let output = show_edit(edit, ui, id, font, width, &mut layouter);
                // A caret moved by our own keys (Alt+Enter, F4, point mode) isn't the TextEdit's
                // doing, so it doesn't scroll to it itself.
                if synced {
                    let caret = output.galley.pos_from_cursor(egui::text::CCursor::new(caret_index)).translate(output.galley_pos.to_vec2());
                    ui.scroll_to_rect(caret.expand(2.0), None);
                }
                output
            })
            .inner
    };
    // Both editors are text inputs without a visible label next to them: name the one being shown.
    let accessible_name = (if on_sheet { app.ui.language.tr("Cell Editor") } else { app.ui.language.tr("Formula Bar") }).to_string();
    let resp = output.response.response.clone().accessible_name(accessible_name);
    if synced {
        if ed.request_focus {
            resp.request_focus();
        }
        ed.request_focus = false;
        // Closing a dialog that changed nothing (Cancel) gives the selection back as it was.
        let range = if ed.keep_selection && !ed.sync_caret {
            egui::text::CCursorRange::two(egui::text::CCursor::new(ed.anchor), egui::text::CCursor::new(ed.caret))
        } else {
            ed.anchor = ed.caret;
            egui::text::CCursorRange::one(egui::text::CCursor::new(ed.caret))
        };
        ed.sync_caret = false;
        ed.keep_selection = false;
        output.state.cursor.set_char_range(Some(range));
        output.state.store(ui.ctx(), id);
    } else if resp.clicked() || resp.gained_focus() {
        // Clicking into the other editor moves editing there.
        ed.from_formula_bar = id == egui::Id::unique("gridcraft.formula_bar");
        ed.enter_mode = false;
        app.session.mode = gridcraft_engine::Mode::Edit;
    }
    // Only the editor being typed in moves the caret: both editors show the same text now, and
    // the other one's own (stale) cursor must not move it back (StarSheets 0137).
    if !synced
        && !dialog_open
        && (mine || resp.has_focus())
        && let Some(r) = output.cursor_range
    {
        ed.caret = r.primary.index.into();
        ed.anchor = r.secondary.index.into();
    }
    if resp.changed() {
        ed.completion = None;
        // Python code is never completed from the column's text values.
        if app.ui.autocomplete
            && !ed.is_formula()
            && !ed.python
            && !entry_shrank(chars_before, &ed.text)
            && ed.caret == ed.text.chars().count()
            && let Some(sh) = app.session.active().and_then(|d| d.wb.sheet(ed.sheet))
        {
            ed.completion = crate::editor::column_completion(sh, ed.cell, &ed.text);
        }
        ed.point = None;
        ed.point_anchor = None;
        // Typing ends the pointing: the next arrow starts again from the edited cell, as in Excel.
        ed.point_cell = None;
        let names: Vec<String> = function_names()
            .iter()
            .map(|name| {
                app.session.active().map(|d| crate::formula_locale::completion_name(name, ed.locale, &d.wb, ed.sheet)).unwrap_or(name).to_string()
            })
            .collect();
        // Turned off (StarSheets 0143): no list, so Tab and Enter act as on plain text.
        ed.update_autocomplete(if app.ui.formula_suggest { &names } else { &[] });
        // Named ranges the edited sheet can see (workbook-wide or its own), as suggestions too.
        let defined: Vec<(String, String)> = app
            .session
            .active()
            .filter(|_| app.ui.formula_suggest)
            .map(|d| {
                d.wb.names.iter().filter(|n| !n.hidden && n.scope.is_none_or(|s| s == ed.sheet)).map(|n| (n.name.clone(), n.formula.clone())).collect()
            })
            .unwrap_or_default();
        ed.add_name_suggestions(&defined);
        app.session.mode = if ed.can_point() {
            gridcraft_engine::Mode::Point
        } else if ed.enter_mode {
            gridcraft_engine::Mode::Enter
        } else {
            gridcraft_engine::Mode::Edit
        };
    }
    // The argument hint and autocomplete go with the cell, as in Sheets, wherever the text is
    // typed: under the formula bar only while the edited cell is off screen (StarSheets 0137).
    let cell_shown = ui.ctx().data(|d| d.get_temp::<(bool, u64)>(egui::Id::unique(CELL_EDITOR_SHOWN))).is_some_and(|(shown, frame)| {
        shown && ui.ctx().cumulative_frame_nr().saturating_sub(frame) <= 1
    });
    let host = if on_sheet { true } else { mine && !cell_shown };
    show_editor_suggestions(ui, EditorSuggestion { app, id, resp: &resp, ed: &mut ed, galley: &output.galley, tokens: &t, mine: host });
    let lines = output.galley.rows.len().max(1);
    let caret = Some(output.galley.pos_from_cursor(egui::text::CCursor::new(ed.caret)).translate(output.galley_pos.to_vec2()));
    if to_python && !app.draft_in_spill(&ed) {
        ed.enter_python();
        app.editor = Some(ed);
        app.session.mode = gridcraft_engine::Mode::Edit;
        return EditorInfo { lines, caret };
    }
    app.editor = Some(ed);
    if cancel {
        app.cancel_edit();
    } else if let Some((dr, dc, array, fill)) = action {
        if arrow {
            app.commit_edit_arrow(dr, dc);
        } else {
            app.commit_edit(dr, dc, array, fill);
        }
    }
    EditorInfo { lines, caret }
}

type EditorAction = (i64, i64, bool, bool);

struct EditorKeyOutcome {
    action: Option<EditorAction>,
    arrow: bool,
    cancel: bool,
    /// Ctrl+Alt+Shift+P, or `=PY` then Tab: the edit turns into Python code.
    to_python: bool,
}

fn editor_shortcuts(
    app: &mut SheetApp,
    ui: &mut egui::Ui,
    id: egui::Id,
    ed: &mut crate::editor::EditState,
    mine: bool,
    has_focus: bool,
) -> EditorKeyOutcome {
    let mut outcome = EditorKeyOutcome { action: None, arrow: false, cancel: false, to_python: false };
    // A message or dialog owns Enter and Escape until it closes.
    if !has_focus || !mine || app.message.is_some() || app.dialog.is_some() {
        return outcome;
    }
    // Ctrl+Alt+Shift+P turns the edit into Python code.
    outcome.to_python = ui.input_mut(take_python_shortcut);
    let (action, cancel, py_trigger) = editor_confirm_keys(ui, ed);
    outcome.action = action;
    outcome.cancel = cancel;
    outcome.to_python |= py_trigger;
    let (action, arrow) = editor_arrow_keys(app, ui, ed, outcome.action);
    outcome.action = action;
    outcome.arrow = arrow;
    editor_other_shortcuts(app, ui, id, ed);
    outcome
}

/// Enter, Tab, Esc and their variants: the move to make, whether the edit is cancelled, and
/// whether `=PY` then Tab starts Python mode.
fn editor_confirm_keys(ui: &mut egui::Ui, ed: &mut crate::editor::EditState) -> (Option<EditorAction>, bool, bool) {
    let (enter, tab, esc, alt_enter, cmd_enter, ctrl_shift_enter, shift) = ui.input_mut(|i| {
        let m = i.modifiers;
        let alt_enter = i.consume_key(egui::Modifiers::ALT, Key::Enter) || i.consume_key(egui::Modifiers::CTRL | egui::Modifiers::ALT, Key::Enter);
        let ctrl_shift_enter = i.consume_key(egui::Modifiers::CTRL | egui::Modifiers::SHIFT, Key::Enter);
        let cmd_enter = i.consume_key(egui::Modifiers::COMMAND, Key::Enter);
        let enter = i.consume_key(egui::Modifiers::NONE, Key::Enter) || i.consume_key(egui::Modifiers::SHIFT, Key::Enter);
        let tab = i.consume_key(egui::Modifiers::NONE, Key::Tab) || i.consume_key(egui::Modifiers::SHIFT, Key::Tab);
        let esc = i.consume_key(egui::Modifiers::NONE, Key::Escape);
        dismiss_completion(i, &mut ed.completion);
        (enter, tab, esc, alt_enter, cmd_enter, ctrl_shift_enter, m.shift)
    });
    // Sheets: Ctrl+Enter (Cmd+Enter on macOS) breaks the line like Alt+Enter; in Excel it fills
    // the selection with the entry.
    let sheets = Tokens::get(ui.ctx()).sheets_formula_bar;
    let (alt_enter, cmd_enter) = if sheets { (alt_enter || cmd_enter, false) } else { (alt_enter, cmd_enter) };
    if alt_enter {
        let b = ed.text.char_indices().nth(ed.caret).map(|(i, _)| i).unwrap_or(ed.text.len());
        ed.text.insert(b, '\n');
        ed.caret += 1;
        ed.caret_to_end = false;
        ed.sync_caret = true;
    }
    // `=PY` then Tab starts Python mode, as in Excel.
    let py_trigger = tab && !shift && ed.is_py_trigger();
    let mut action = if py_trigger {
        None
    } else if !ed.autocomplete.is_empty() && (tab || (enter && !shift && Tokens::get(ui.ctx()).sheets_formula_bar)) {
        // Sheets: Enter takes the highlighted suggestion too ("=lef" → "=LEFT(") and editing
        // goes on; a second Enter then commits.
        ed.accept_autocomplete();
        ed.request_focus = true;
        None
    } else if enter {
        Some((if shift { -1 } else { 1 }, 0, false, false))
    } else if tab {
        Some((0, if shift { -1 } else { 1 }, false, false))
    } else {
        None
    };
    if cmd_enter {
        action = Some((0, 0, false, true));
    }
    if ctrl_shift_enter {
        action = Some((0, 0, true, false));
    }
    let cancel = if !esc {
        false
    } else if !ed.autocomplete.is_empty() {
        ed.autocomplete.clear();
        false
    } else if ed.completion.is_some() {
        ed.completion = None;
        false
    } else {
        true
    };
    (action, cancel, py_trigger)
}

fn editor_arrow_keys(
    app: &mut SheetApp,
    ui: &mut egui::Ui,
    ed: &mut crate::editor::EditState,
    mut action: Option<EditorAction>,
) -> (Option<EditorAction>, bool) {
    // The modifiers come with the key event: an arrow pressed and released within one frame (a
    // control client's or an automation tool's keystroke) has already lost them from `i.modifiers`.
    let arrow = ui.input(|i| {
        i.events.iter().find_map(|e| match e {
            egui::Event::Key { key: key @ (Key::ArrowUp | Key::ArrowDown | Key::ArrowLeft | Key::ArrowRight), pressed: true, modifiers, .. } => {
                Some((*key, *modifiers))
            }
            _ => None,
        })
    });
    let (up, down, left, right) = (
        arrow.is_some_and(|(k, _)| k == Key::ArrowUp),
        arrow.is_some_and(|(k, _)| k == Key::ArrowDown),
        arrow.is_some_and(|(k, _)| k == Key::ArrowLeft),
        arrow.is_some_and(|(k, _)| k == Key::ArrowRight),
    );
    let (shift, jump) = arrow.map_or((false, false), |(_, m)| (m.shift, m.command));
    if (up || down) && !ed.autocomplete.is_empty() {
        ui.input_mut(|i| {
            i.consume_key(egui::Modifiers::NONE, Key::ArrowUp);
            i.consume_key(egui::Modifiers::NONE, Key::ArrowDown);
        });
        let n = ed.autocomplete.len();
        ed.ac_index = if down { (ed.ac_index + 1) % n } else { (ed.ac_index + n - 1) % n };
        return (action, false);
    }
    if !ed.enter_mode || (!up && !down && !left && !right) || ed.from_formula_bar {
        return (action, false);
    }
    let (dr, dc) = if up {
        (-1, 0)
    } else if down {
        (1, 0)
    } else if left {
        (0, -1)
    } else {
        (0, 1)
    };
    let rtl = app.session.active().and_then(|d| d.wb.active()).is_some_and(|s| s.right_to_left);
    let dc = if rtl { -dc } else { dc };
    if ed.can_point() {
        // Ctrl+arrow (⌘arrow) jumps the pointed cell to the edge of its data, Ctrl+Shift+arrow
        // extends the pointed range there, as the same keys do on the selection.
        ui.input_mut(|i| {
            for key in [Key::ArrowUp, Key::ArrowDown, Key::ArrowLeft, Key::ArrowRight] {
                for modifiers in
                    [egui::Modifiers::NONE, egui::Modifiers::SHIFT, egui::Modifiers::COMMAND, egui::Modifiers::COMMAND | egui::Modifiers::SHIFT]
                {
                    i.consume_key(modifiers, key);
                }
            }
        });
        crate::grid::point_move(app, ed, dr, dc, shift, jump);
        (action, false)
    } else {
        action = Some((dr, dc, false, false));
        (action, true)
    }
}

fn editor_other_shortcuts(app: &mut SheetApp, ui: &mut egui::Ui, id: egui::Id, ed: &mut crate::editor::EditState) {
    if ui.input_mut(|i| i.consume_key(egui::Modifiers::NONE, Key::F4)) {
        cycle_anchor(ed);
    }
    if ui.input_mut(|i| i.consume_key(egui::Modifiers::NONE, Key::F3)) {
        app.open_dialog("pasteName", json!({"shortcut": true}));
    }
    if ui.input_mut(|i| i.consume_key(egui::Modifiers::CTRL | egui::Modifiers::SHIFT, Key::A)) {
        let (text, caret) = (ed.text.clone(), ed.caret);
        if ed.insert_argument_names(app.ui.language)
            && let Some(mut state) = egui::TextEdit::load_state(ui.ctx(), id)
        {
            // Record the pre-shortcut text so one Undo removes the inserted argument names.
            let mut undoer = state.undoer();
            let cursor = state.cursor.char_range().unwrap_or(egui::text::CCursorRange::one(egui::text::CCursor::new(caret)));
            undoer.add_undo(&(cursor, text));
            state.set_undoer(undoer);
            state.store(ui.ctx(), id);
        }
    }
    if ui.input_mut(|i| i.consume_key(egui::Modifiers::CTRL | egui::Modifiers::SHIFT, Key::U)) {
        app.run_or_alert("view.expandFormulaBar", json!({}));
    }
}

/// The formula bar in Python mode: the code editor (monospace, Python colours). Its keys are
/// applied in input order with the typing: Enter starts a new line with the indentation, Tab and
/// Shift+Tab indent, Ctrl+Enter (Cmd+Enter on macOS) commits through `python.set`, Esc cancels and
/// Ctrl+Alt+Shift+P leaves Python mode.
fn python_editor(app: &mut SheetApp, ui: &mut egui::Ui, id: egui::Id, width: f32, max_height: f32) -> EditorInfo {
    let Some(mut ed) = app.editor.take() else { return EditorInfo::default() };
    // A message box (the code was refused) or a dialog over the edit has the keyboard; the
    // editor takes it back when it closes.
    let blocked = app.message.is_some() || app.dialog.is_some();
    let mut caret = None;
    if blocked {
        ed.request_focus = true;
    } else {
        // Focus left on nothing (a click on the sheet's chrome, a closed message box whose modal
        // layer held it one more pass) comes back to the code.
        if std::mem::take(&mut ed.request_focus) || ui.memory(|m| m.focused()).is_none() {
            ui.memory_mut(|m| m.request_focus(id));
        }
        if std::mem::take(&mut ed.sync_caret) {
            caret = Some(ed.caret);
        }
    }
    let name = app.ui.language.tr("Formula Bar").to_string();
    let stop = |ev: &egui::Event| python_key(ev).is_some();
    let options = FieldOptions {
        width,
        max_height,
        interactive: !blocked,
        stop: &stop,
        keep_escape: true,
        caret,
        name: &name,
        ..FieldOptions::new(Lang::Python)
    };
    let out = code_editor::code_field(ui, id, &mut ed.text, &options);
    if !blocked && caret.is_none() {
        (ed.caret, ed.anchor) = out.selection;
    }
    let info = EditorInfo { lines: out.lines, caret: out.caret };
    app.editor = Some(ed);
    match out.stop.as_ref().and_then(python_key) {
        Some(PythonKey::Commit) => {
            app.commit_python_edit();
        }
        Some(PythonKey::Cancel) => app.cancel_edit(),
        Some(PythonKey::Leave) => app.toggle_python_mode(),
        None => {}
    }
    info
}

fn cycle_anchor(ed: &mut crate::editor::EditState) {
    let caret_b = ed.text.char_indices().nth(ed.caret).map(|(i, _)| i).unwrap_or(ed.text.len());
    for (a, b, ..) in formula_refs(&ed.text) {
        if a <= caret_b && caret_b <= b {
            let Some(r) = ed.text.get(a..b) else { return };
            let cycled: String = r
                .split(':')
                .map(|part| {
                    let p = part.split('!').next_back().unwrap_or(part);
                    let prefix = &part[..part.len() - p.len()];
                    let bare = p.replace('$', "");
                    let letters: String = bare.chars().take_while(|c| c.is_ascii_alphabetic()).collect();
                    let digits = &bare[letters.len()..];
                    let state = (p.starts_with('$'), p[letters.len().min(p.len())..].contains('$') || p.trim_start_matches('$').contains('$'));
                    let next = match state {
                        (false, false) => format!("${letters}${digits}"),
                        (true, true) => format!("{letters}${digits}"),
                        (false, true) => format!("${letters}{digits}"),
                        (true, false) => format!("{letters}{digits}"),
                    };
                    format!("{prefix}{next}")
                })
                .collect::<Vec<_>>()
                .join(":");
            let (Some(x), Some(y)) = (ed.text.get(..a), ed.text.get(b..)) else { return };
            ed.text = format!("{x}{cycled}{y}");
            ed.caret = ed.text.get(..a + cycled.len()).map(|s| s.chars().count()).unwrap_or(ed.caret);
            ed.caret_to_end = false;
            ed.request_focus = true;
            ed.sync_caret = true;
            return;
        }
    }
}

fn function_names() -> Vec<String> {
    static NAMES: std::sync::OnceLock<Vec<String>> = std::sync::OnceLock::new();
    NAMES
        .get_or_init(|| gridcraft_engine::cmd::formulas::function_list().iter().filter_map(|f| f["name"].as_str().map(str::to_string)).collect())
        .clone()
}

fn function_info(name: &str) -> Option<serde_json::Value> {
    static LIST: std::sync::OnceLock<Vec<serde_json::Value>> = std::sync::OnceLock::new();
    LIST.get_or_init(gridcraft_engine::cmd::formulas::function_list)
        .iter()
        .find(|f| f["name"].as_str().is_some_and(|n| n.eq_ignore_ascii_case(name)))
        .cloned()
}

pub fn function_signature(name: &str) -> Option<String> {
    function_info(name).and_then(|f| f["signature"].as_str().map(str::to_string))
}

pub fn function_description(name: &str) -> Option<String> {
    function_info(name).and_then(|f| f["description"].as_str().map(str::to_string))
}

#[cfg(test)]
mod spill_tests {
    use super::*;
    use gridcraft_engine::Session;

    fn app() -> SheetApp {
        let mut s = Session::new();
        s.new_workbook();
        SheetApp::new(s, Default::default())
    }

    fn set(app: &mut SheetApp, cell: &str, input: &str) {
        app.run("cell.set", json!({"cell": cell, "input": input})).unwrap();
    }

    fn select(app: &mut SheetApp, cell: &str) {
        app.cancel_edit();
        app.run("selection.set", json!({"cell": cell})).unwrap();
    }

    fn check(app: &mut SheetApp, cell: &str, text: &str, read_only: bool) {
        select(app, cell);
        assert_eq!(active_input(app), text);
        assert_eq!(active_spill_anchor(app).is_some(), read_only);
        app.begin_edit(None, true);
        assert_eq!(app.editor.is_none(), read_only);
        app.cancel_edit();
        if read_only {
            app.begin_edit(Some("=SUM(1,2)".into()), true);
            assert!(app.editor.is_none());
        }
    }

    #[test]
    fn selection_restores_editing_and_keeps_spill_formulas_only_at_anchor() {
        let mut app = app();
        set(&mut app, "A1", "=SEQUENCE(5,1,10,10)");
        set(&mut app, "D1", "=SUM(1,2)");
        set(&mut app, "D2", "hello");
        for cell in ["A2", "A3", "A4", "A5"] {
            check(&mut app, cell, "=SEQUENCE(5,1,10,10)", true);
        }
        check(&mut app, "A1", "=SEQUENCE(5,1,10,10)", false);
        check(&mut app, "D1", "=SUM(1,2)", false);
        check(&mut app, "D2", "hello", false);
        check(&mut app, "E1", "", false);
        let sh = app.session.active().unwrap().wb.active().unwrap();
        assert!(sh.cell(gridcraft_engine::core::CellRef::parse("A2").unwrap()).and_then(|c| c.formula.as_ref()).is_none());
        // Intentional grid replacement retains the existing entry behavior.
        select(&mut app, "A2");
        app.begin_edit(Some("replacement".into()), false);
        assert!(app.editor.is_some());
    }

    #[test]
    fn spill_ownership_follows_recalculation_and_obstructions() {
        let mut app = app();
        set(&mut app, "D1", "2");
        set(&mut app, "A1", "=SEQUENCE(D1,2)");
        check(&mut app, "B2", "=SEQUENCE(D1,2)", true);
        set(&mut app, "D1", "4");
        check(&mut app, "B4", "=SEQUENCE(D1,2)", true);
        set(&mut app, "D1", "1");
        check(&mut app, "B4", "", false);
        check(&mut app, "B1", "=SEQUENCE(D1,2)", true);
        set(&mut app, "A1", "");
        check(&mut app, "B1", "", false);
        set(&mut app, "B2", "blocked");
        set(&mut app, "A1", "=SEQUENCE(3,2)");
        check(&mut app, "A2", "", false);
        check(&mut app, "B2", "blocked", false);
        set(&mut app, "B2", "");
        check(&mut app, "B2", "=SEQUENCE(3,2)", true);
    }

    #[test]
    fn formatted_children_and_other_dynamic_array_functions() {
        let mut app = app();
        app.run("home.bold", json!({"range": "A2"})).unwrap();
        set(&mut app, "D1", "3");
        set(&mut app, "D2", "1");
        set(&mut app, "D3", "3");
        for formula in ["=SORT(D1:D3)", "=UNIQUE(D1:D3)", "=FILTER(D1:D3,D1:D3>0)"] {
            set(&mut app, "A1", formula);
            check(&mut app, "A2", formula, true);
        }
        app.run("home.insertSheet", json!({"name": "Other"})).unwrap();
        set(&mut app, "A1", "=SORT(Sheet1!D1:D3)");
        check(&mut app, "A2", "=SORT(Sheet1!D1:D3)", true);
        app.run("sheet.activate", json!({"sheet": "Sheet1"})).unwrap();
        check(&mut app, "A2", "=FILTER(D1:D3,D1:D3>0)", true);
    }

    #[test]
    fn a_hidden_python_cell_on_a_protected_sheet_shows_no_code() {
        let mut app = app();
        app.run("python.set", json!({"cell": "A1", "code": "secret = 1\nsecret"})).unwrap();
        app.run("python.set", json!({"cell": "B1", "code": "'shown'"})).unwrap();
        set(&mut app, "C1", "=1+1");
        app.run("home.formatCells", json!({"range": "A1:C1", "style": {"protection": {"locked": true, "hidden": true}}})).unwrap();
        app.run("home.formatCells", json!({"range": "B1", "style": {"protection": {"locked": true, "hidden": false}}})).unwrap();
        select(&mut app, "A1");
        assert_eq!(active_input(&app), "secret = 1\nsecret", "an unprotected sheet hides nothing");
        app.run("review.protectSheet", json!({})).unwrap();
        for (cell, text) in [("A1", ""), ("B1", "'shown'"), ("C1", "")] {
            select(&mut app, cell);
            assert_eq!(active_input(&app), text, "{cell}");
        }
    }
    #[test]
    /// A disabled spill formula paints disabled and does not edit; clicking an active formula starts formula-bar editing in both light and dark themes, with accessibility checks.
    fn formula_bar_click_and_theme_presentation() {
        use egui_kittest::kittest::Queryable as _;
        for dark in [false, true] {
            let mut app = app();
            set(&mut app, "A1", "=SEQUENCE(3)");
            select(&mut app, "A2");
            let mut fonts_ready = false;
            let mut h = egui_kittest::Harness::builder().with_size(vec2(900.0, 100.0)).build_ui_state(
                move |ui, app: &mut SheetApp| {
                    if !fonts_ready {
                        ui.ctx().set_fonts(theme::font_definitions());
                        fonts_ready = true;
                        return;
                    }
                    ui.ctx().set_visuals(if dark { egui::Visuals::dark() } else { egui::Visuals::light() });
                    show(app, ui);
                },
                app,
            );
            h.run_steps(3);
            // `run_steps` does not enforce the 0.37 strict policy; run it explicitly so the
            // formula bar's accessible names are actually tested.
            h.check_accessibility();
            let disabled = Tokens::get(&h.ctx).text_disabled;
            assert!(h.output().shapes.iter().any(|s| matches!(&s.shape, egui::Shape::Text(t)
                if t.galley.job.text == "=SEQUENCE(3)" && t.galley.job.sections.iter().all(|section| section.format.color == disabled))));
            h.get_by_label("=SEQUENCE(3)").click();
            h.run_steps(3);
            assert!(h.state().editor.is_none());
            select(h.state_mut(), "A1");
            h.run_steps(3);
            h.get_by_label("=SEQUENCE(3)").click();
            h.run_steps(3);
            h.check_accessibility();
            assert!(h.state().editor.as_ref().is_some_and(|e| e.from_formula_bar));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn press(key: Key) -> egui::RawInput {
        let mut raw = egui::RawInput::default();
        raw.events.push(egui::Event::Key { key, physical_key: None, pressed: true, repeat: false, modifiers: egui::Modifiers::NONE });
        raw
    }

    #[test]
    fn backspace_and_delete_dismiss_completion() {
        let ctx = egui::Context::default();
        for key in [Key::Backspace, Key::Delete] {
            let mut completion = Some("SomeText".to_string());
            let mut out = ctx.run_ui(press(key), |ui| ui.input_mut(|i| dismiss_completion(i, &mut completion)));
            out.textures_delta.clear(); // nothing consumes the atlas in a headless test
            assert_eq!(completion, None, "{key:?} must drop the proposal");
        }
        let mut completion = Some("SomeText".to_string());
        let mut out = ctx.run_ui(press(Key::A), |ui| ui.input_mut(|i| dismiss_completion(i, &mut completion)));
        out.textures_delta.clear();
        assert!(completion.is_some());
    }

    #[test]
    fn only_typing_proposes_completion() {
        assert!(!entry_shrank(4, "SomeT"));
        // Backspacing "Some" to "Som" must not bring "SomeText" back.
        assert!(entry_shrank(4, "Som"));
        assert!(!entry_shrank(4, "Same"));
    }

    #[test]
    fn one_line_fits_a_row_of_any_font() {
        // macOS and Linux UI fonts: rows of 15 to 16 px keep Excel's 30 px bar.
        assert_eq!(one_line(15.6), 30.0);
        assert_eq!(one_line(16.0), 30.0);
        // The Windows UI font's 17.28 px rows need more: the panel's and the field's margins take
        // 12 px, and rounding to the pixel grid up to another one, so 30 px held only four rows
        // of five (a tester's finding). Every counted line must fit in what is left.
        for row_h in [17.0_f32, 17.28, 18.0, 20.0] {
            for lines in 1..=MAX_LINES {
                let bar = one_line(row_h) + (lines - 1) as f32 * row_h;
                let inner = bar - 13.0;
                assert!((inner / row_h).floor() as usize >= lines, "{lines} lines of {row_h} px in a {bar} px bar");
            }
        }
    }
}

struct EditorSuggestion<'a> {
    app: &'a SheetApp,
    id: egui::Id,
    resp: &'a egui::Response,
    ed: &'a mut crate::editor::EditState,
    galley: &'a egui::Galley,
    tokens: &'a Tokens,
    mine: bool,
}

/// Text strings in a formula editor.
const STRING_COLOR: egui::Color32 = egui::Color32::from_rgb(0x18, 0x80, 0x38);
/// Error values typed in a formula (`#N/A`).
const ERROR_COLOR: egui::Color32 = egui::Color32::from_rgb(0xC5, 0x22, 0x1F);

/// A formula coloured the same way everywhere it is shown, editing or not, in the cell or the
/// formula bar (StarSheets, to-do 2 row 15), like a code editor: each reference in its own
/// colour, text strings green, numbers, function names and TRUE/FALSE in the theme's syntax
/// colours, error values red, operators and separators dimmed, the rest in `base`.
pub(crate) fn formula_job(s: &str, refs: &[(usize, usize, gridcraft_engine::core::RangeRef, Option<String>, usize)], font: &FontId, base: egui::Color32, t: &Tokens, on_sheet: bool) -> egui::text::LayoutJob {
    let mut job = egui::text::LayoutJob { keep_trailing_whitespace: true, ..Default::default() };
    let strings = string_spans(s);
    let mut spans: Vec<(usize, usize, egui::Color32)> = refs
        .iter()
        .filter(|r| r.1 <= s.len() && !strings.iter().any(|&(a, b)| r.0 >= a && r.0 < b))
        .map(|r| (r.0, r.1, t.ref_color(r.4, on_sheet)))
        .collect();
    spans.extend(strings.iter().map(|&(a, b)| (a, b, STRING_COLOR)));
    // The rest, token by token, where nothing above applies.
    let taken = |i: usize, spans: &[(usize, usize, egui::Color32)]| spans.iter().any(|&(a, b, _)| i >= a && i < b);
    let b = s.as_bytes();
    let mut extra = Vec::new();
    let mut i = 0;
    while i < b.len() {
        if taken(i, &spans) {
            i += 1;
            continue;
        }
        let c = b[i];
        let prev_word = i > 0 && (b[i - 1].is_ascii_alphanumeric() || matches!(b[i - 1], b'_' | b'$' | b'.'));
        if (c.is_ascii_digit() || (c == b'.' && b.get(i + 1).is_some_and(u8::is_ascii_digit))) && !prev_word {
            let start = i;
            while i < b.len() && (b[i].is_ascii_digit() || b[i] == b'.') {
                i += 1;
            }
            if i < b.len() && (b[i] == b'e' || b[i] == b'E') && b.get(i + 1).is_some_and(|x| x.is_ascii_digit() || matches!(x, b'+' | b'-')) {
                i += 2;
                while i < b.len() && b[i].is_ascii_digit() {
                    i += 1;
                }
            }
            if i < b.len() && b[i] == b'%' {
                i += 1;
            }
            extra.push((start, i, t.syntax.number));
        } else if c.is_ascii_alphabetic() || c == b'_' {
            let start = i;
            while i < b.len() && !taken(i, &spans) && (b[i].is_ascii_alphanumeric() || matches!(b[i], b'_' | b'.')) {
                i += 1;
            }
            let word = &s[start..i];
            let next = s[i..].trim_start().chars().next();
            if next == Some('(') {
                extra.push((start, i, t.syntax.builtin));
            } else if word.eq_ignore_ascii_case("TRUE") || word.eq_ignore_ascii_case("FALSE") {
                extra.push((start, i, t.syntax.keyword));
            }
        } else if c == b'#' {
            let start = i;
            let rest = s[i..].to_ascii_uppercase();
            let known = ["#N/A", "#REF!", "#VALUE!", "#DIV/0!", "#NAME?", "#NUM!", "#NULL!", "#SPILL!", "#CALC!", "#GETTING_DATA"];
            match known.iter().find(|k| rest.starts_with(*k)) {
                Some(k) => {
                    i += k.len();
                    extra.push((start, i, ERROR_COLOR));
                }
                None => i += 1,
            }
        } else if matches!(c, b'+' | b'-' | b'*' | b'/' | b'^' | b'&' | b'=' | b'<' | b'>' | b'%' | b',' | b';' | b':') {
            extra.push((i, i + 1, t.text_dim));
            i += 1;
        } else {
            i += 1;
        }
    }
    spans.extend(extra);
    spans.sort_by_key(|x| (x.0, x.1));
    let mut pos = 0usize;
    for (a, b, colour) in spans {
        if a < pos || !s.is_char_boundary(a) || !s.is_char_boundary(b) {
            continue;
        }
        job.append(s.get(pos..a).unwrap_or(""), 0.0, egui::TextFormat::simple(font.clone(), base));
        job.append(s.get(a..b).unwrap_or(""), 0.0, egui::TextFormat::simple(font.clone(), colour));
        pos = b;
    }
    job.append(s.get(pos..).unwrap_or(""), 0.0, egui::TextFormat::simple(font.clone(), base));
    job
}

/// Byte ranges of the text strings in a formula, quotation marks included (a doubled "" inside a
/// string is part of it; a string not closed yet runs to the end).
fn string_spans(s: &str) -> Vec<(usize, usize)> {
    let b = s.as_bytes();
    let mut out = Vec::new();
    let mut i = 0;
    while i < b.len() {
        if b[i] == b'"' {
            let start = i;
            i += 1;
            loop {
                match b.get(i) {
                    None => break,
                    Some(b'"') if b.get(i + 1) == Some(&b'"') => i += 2,
                    Some(b'"') => {
                        i += 1;
                        break;
                    }
                    Some(_) => i += 1,
                }
            }
            out.push((start, i.min(b.len())));
        } else {
            i += 1;
        }
    }
    out
}

fn show_editor_suggestions(ui: &mut egui::Ui, suggestion: EditorSuggestion<'_>) {
    let EditorSuggestion { app, id, resp, ed, galley, tokens: t, mine } = suggestion;
    // Column AutoComplete: the rest of the suggested entry, shown selected after the caret.
    if let Some(full) = &ed.completion
        && let Some(rest) = crate::editor::completion_rest(full, &ed.text)
    {
        let pos = resp.rect.left_top() + egui::vec2(galley.rect.width(), 0.0);
        let g = ui.painter().layout_no_wrap(
            rest.to_string(),
            galley.job.sections.first().map(|s| s.format.font_id.clone()).unwrap_or_default(),
            t.on_accent,
        );
        let r = egui::Rect::from_min_size(pos, g.size());
        ui.painter().rect_filled(r, 0.0, t.accent);
        ui.painter().galley(pos, g, t.on_accent);
    }
    // Autocomplete list and argument hint under the editor. Decide visibility from the area the
    // editor was allotted, not from its response: egui 0.37 gives every text field a
    // `spacing.interact_size.y` floor, so a one-line cell editor's response can reach below a short
    // cell and touch the visible quadrant even while the cell itself is hidden under a frozen row.
    // The argument hint only when the host doesn't draw its own (StarSheets 0166).
    let hint = app.ui.function_hint && ed.current_function().is_some();
    if mine && ui.max_rect().intersect(ui.clip_rect()).is_positive() && (!ed.autocomplete.is_empty() || hint) {
        let below = resp.rect.left_bottom() + vec2(0.0, 4.0);
        let language = app.ui.language;
        // Areas have their own clip rect: keep cell helpers inside the worksheet.
        let bounds = if id == egui::Id::unique("gridcraft.formula_bar") { ui.ctx().content_rect() } else { ui.clip_rect() };
        // Never over the text being typed: when the list (its size last frame) doesn't fit below,
        // it opens above the editor instead of being pushed up over it.
        let height = ui.ctx().memory(|m| m.area_rect(id.with("ac"))).map_or(0.0, |r| r.height());
        let (at, pivot) = if below.y + height > bounds.bottom() && resp.rect.top() - 4.0 - height >= bounds.top() {
            (resp.rect.left_top() - vec2(0.0, 4.0), egui::Align2::LEFT_BOTTOM)
        } else {
            (below, egui::Align2::LEFT_TOP)
        };
        egui::Area::new(id.with("ac")).fixed_pos(at).pivot(pivot).constrain_to(bounds).order(egui::Order::Tooltip).show(ui.ctx(), |ui| {
            egui::Frame::popup(ui.style()).inner_margin(4.0).show(ui, |ui| {
                if !ed.autocomplete.is_empty() {
                    let mut pick = None;
                    for (i, n) in ed.autocomplete.iter().enumerate() {
                        let sel = i == ed.ac_index;
                        // ƒ for a function, ▦ for a named range.
                        let mark = if ed.suggested_name_refers_to(n).is_some() { "▦" } else { "ƒ" };
                        let r = ui.add(
                            egui::Button::selectable(sel, egui::RichText::new(format!("{mark}  {n}")).font(theme::ui_font(12.5)))
                                .min_size(vec2(220.0, 20.0)),
                        );
                        if r.clicked() {
                            pick = Some(i);
                        }
                        if sel && let Some(desc) = crate::formula_locale::description(n, ed.locale, language) {
                            r.on_hover_text(desc);
                        }
                    }
                    let picked = ed.autocomplete.get(ed.ac_index);
                    let refers = picked.and_then(|n| ed.suggested_name_refers_to(n)).map(|f| format!("Named range: {f}"));
                    if let Some(desc) = refers.or_else(|| picked.and_then(|n| crate::formula_locale::description(n, ed.locale, language))) {
                        ui.separator();
                        ui.add(egui::Label::new(egui::RichText::new(desc).small()).wrap());
                    }
                    if let Some(i) = pick {
                        ed.ac_index = i;
                        ed.accept_autocomplete();
                        ed.request_focus = true;
                    }
                } else if let Some((name, arg)) = ed.current_function()
                    && let Some(sig) = crate::formula_locale::signature(&name, ed.locale, language)
                {
                    ui.horizontal_wrapped(|ui| {
                        ui.spacing_mut().item_spacing.x = 0.0;
                        let (head, rest) = sig.split_once('(').unwrap_or((&sig, ""));
                        ui.label(egui::RichText::new(format!("{head}(")).font(theme::ui_font(12.0)));
                        let inner = rest.trim_end_matches(')');
                        let parts: Vec<&str> = inner.split(&format!("{} ", ed.locale.list_separator())).collect();
                        for (i, part) in parts.iter().enumerate() {
                            let is_cur = i == arg.min(parts.len().saturating_sub(1)) || (part.contains("...") && arg >= i);
                            let txt = egui::RichText::new(*part).font(if is_cur { theme::ui_bold(12.0) } else { theme::ui_font(12.0) });
                            ui.label(txt);
                            if i + 1 < parts.len() {
                                ui.label(egui::RichText::new(format!("{} ", ed.locale.list_separator())).font(theme::ui_font(12.0)));
                            }
                        }
                        ui.label(egui::RichText::new(")").font(theme::ui_font(12.0)));
                    });
                    // The description too, so values an argument takes (DATEDIF's units, #363) show
                    // while it's typed; wrapped to the hint's width.
                    if let Some(desc) = crate::formula_locale::description(&name, ed.locale, language) {
                        ui.set_max_width(ui.min_rect().width().max(220.0));
                        ui.separator();
                        ui.add(egui::Label::new(egui::RichText::new(desc).small()).wrap());
                    }
                }
            });
        });
    }
}

#[cfg(test)]
mod string_span_tests {
    #[test]
    fn strings_in_formulas() {
        assert_eq!(super::string_spans(r#"=IF(A1="Apple",1,"x""y")"#), vec![(7, 14), (17, 23)]);
        assert_eq!(super::string_spans(r#"="open"#), vec![(1, 6)]);
    }
}
