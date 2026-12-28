use std::sync::{Arc, Weak};

use gridcraft_engine::DocState;
use gridcraft_engine::model::Workbook;

use super::{SheetApp, theme};
use crate::fonts;

/// The open workbooks, and the web faces there were, when their fonts were last bound.
///
/// A workbook is known by its address, not by `revision`, which a host that puts a workbook in
/// place (live editing: someone else's paste, undo) does not raise. Every change goes through
/// `Arc::make_mut` or puts a new `Arc` in place, and while the `Weak` is alive `make_mut` moves
/// the workbook to a new address and the old one can't be reused.
pub(crate) struct FontsSeen {
    workbooks: Vec<(u64, Weak<Workbook>)>,
    /// `fonts::web_generation`: a face a web host added since counts as a change too.
    generation: u64,
}

impl FontsSeen {
    fn matches(&self, docs: &[DocState]) -> bool {
        self.generation == fonts::web_generation()
            && self.workbooks.len() == docs.len()
            && self.workbooks.iter().zip(docs).all(|((uid, wb), d)| *uid == d.uid && wb.as_ptr() == Arc::as_ptr(&d.wb))
    }
}

impl SheetApp {
    /// Test-harness setup: mark a deterministic font set (see
    /// [`theme::pinned_font_definitions`]) as already installed, so the first `logic` pass neither
    /// starts the host font scan nor replaces the harness's pinned set. Production uses
    /// [`Self::setup_context`] instead.
    #[doc(hidden)]
    pub fn use_prepared_fonts(&mut self) {
        self.prepared_fonts = true;
        self.fonts_ready = true;
        self.fonts_set = true;
        self.fonts_rebind = false;
        self.fonts_bound_next = None;
        self.fonts_han = Some(theme::HanOrder::of(self.ui.language));
        self.fonts_bound = fonts::installed_among(&self.used_fonts());
        self.fonts_seen = Some(self.fonts_now());
    }

    /// The font names the open workbooks use: every style's font plus the theme's heading/body
    /// fonts. These are the families [`fonts`] binds an installed file for. Every workbook's, as
    /// each may be showing in a window of its own.
    pub fn used_fonts(&self) -> Vec<String> {
        self.session.documents().iter().flat_map(|d| Self::fonts_of(&d.wb)).collect()
    }

    /// The font names one workbook uses, open or not (a host may keep a copy of one, to print it).
    pub fn fonts_of(wb: &Workbook) -> Vec<String> {
        let mut names: Vec<String> = wb.styles.iter().map(|(_, s)| s.font.name.clone()).collect();
        names.push(wb.theme.major_font.clone());
        names.push(wb.theme.minor_font.clone());
        // Text boxes and shapes name their own typefaces.
        names.extend(wb.sheets.iter().flat_map(|sh| sh.shapes.iter().filter_map(|s| s.format.font.clone())));
        names
    }

    /// What [`Self::used_fonts`] is about to be read from.
    fn fonts_now(&self) -> FontsSeen {
        FontsSeen {
            workbooks: self.session.documents().iter().map(|d| (d.uid, Arc::downgrade(&d.wb))).collect(),
            generation: fonts::web_generation(),
        }
    }

    /// Installs the text-width closure and the fonts of prints once, on the first frame.
    pub(super) fn ensure_text_width(&mut self, ctx: &egui::Context) {
        if self.services.own_print_fonts && !self.session.print_fonts.is_own() {
            self.session.print_fonts = crate::print_fonts::of_screen(ctx, self.services.draw_letter.clone());
        }
        if self.session.text_width.is_some() {
            return;
        }
        let ctx = ctx.clone();
        self.session.text_width = Some(std::sync::Arc::new(move |text, font, exact| theme::cell_text_width(&ctx, text, font, exact)));
    }

    /// Applies the font gates: a language Han-order change, startup/prepared fonts and workbook
    /// font binding. Startup and a language change skip one frame's paint (`fonts_ready`); a
    /// workbook-font rebind paints in the active set and binds its new families a frame later.
    pub(super) fn apply_font_state(&mut self, ctx: &egui::Context) {
        // A pending synthetic step owns the next real `ui` pass: `ui` returns at the font gate
        // before it handles input, so a font change requested now would consume the step without
        // applying it. Delay the change one frame; the hidden-paint request keeps it coming.
        let defer_font_change = self.synthetic_pending || !self.synthetic.is_empty();
        if !defer_font_change && self.fonts_han.is_some_and(|han| han != theme::HanOrder::of(self.ui.language)) {
            self.fonts_ready = false;
            self.fonts_set = false;
        }
        if !self.fonts_ready {
            self.start_font_setup(ctx);
        } else if self.fonts_rebind {
            // A font-set change made last frame is active now: its families may be named.
            self.fonts_rebind = false;
            if let Some(bound) = self.fonts_bound_next.take() {
                fonts::set_bound(bound);
            }
        } else if !defer_font_change && !self.prepared_fonts && fonts::scan_done() {
            self.rebind_workbook_fonts(ctx);
        }
    }

    /// Applies the pending font set. New fonts apply from the next frame on: paint nothing until
    /// then. Startup always proceeds: without it a queued step would be re-offered forever.
    fn start_font_setup(&mut self, ctx: &egui::Context) {
        if self.fonts_set {
            self.fonts_ready = true;
            return;
        }
        if self.prepared_fonts {
            ctx.set_fonts(theme::pinned_font_definitions());
            theme::apply(ctx, self.ui.dark);
        } else {
            SheetApp::setup_context_for_language(ctx, self.ui.dark, self.ui.language);
        }
        self.fonts_set = true;
        // The rebuilt set has no workbook fonts yet: bind them again once it is active.
        self.fonts_bound.clear();
        self.fonts_seen = None;
        // A rebind still waiting is superseded by this whole new set (it recorded its own bound).
        self.fonts_rebind = false;
        self.fonts_bound_next = None;
        self.fonts_han = Some(theme::HanOrder::of(self.ui.language));
        ctx.request_repaint();
    }

    /// Binds the workbook's installed fonts once the background scan has finished. Adding fonts
    /// re-applies the font set, which egui activates at the next pass: this frame still paints in
    /// the active set (its bound families stay as they were), and the new families count as bound
    /// from the next frame (`apply_font_state`). Only when an open workbook changed.
    pub(super) fn rebind_workbook_fonts(&mut self, ctx: &egui::Context) {
        if self.fonts_seen.as_ref().is_some_and(|seen| seen.matches(self.session.documents())) {
            return;
        }
        let used = self.used_fonts();
        self.fonts_seen = Some(self.fonts_now());
        let generation = fonts::web_generation();
        // Compare the families there are faces for, not the raw list: every new style (a font
        // size change) repeats a name there, and rebuilding the font set skips a frame (a flash).
        let bindable = fonts::installed_among(&used);
        if bindable == self.fonts_bound && generation == self.fonts_web_seen {
            return;
        }
        self.fonts_web_seen = generation;
        // Building the set records its families as bound; keep the active set's until it's live.
        let active = fonts::bound_families();
        let defs = theme::font_definitions_with(self.ui.language, &used);
        self.fonts_bound_next = Some(fonts::bound_families());
        fonts::set_bound(active);
        ctx.set_fonts(defs);
        self.fonts_bound = bindable;
        self.fonts_rebind = true;
        ctx.request_repaint();
    }
}
