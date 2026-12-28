use super::{SheetApp, control};

/// See [`SheetApp::hold_click`].
pub(crate) struct HeldClick {
    viewport: egui::ViewportId,
    /// The pass that got the keys before it, and how many events those were.
    pass: u64,
    after: usize,
    events: Vec<egui::Event>,
}

impl SheetApp {
    /// Keys and a click that reach a busy page in one frame count in the order they were made. A
    /// button, a tab or a cell acts on its click before the open cell's box reads the keys: the
    /// letters were lost, or began an edit in the cell clicked on (StarSheets card 674). So with a
    /// cell open, or the cells having the keyboard, the press and all that came after it wait for
    /// the next frame. So do keys after the release: the frame of a click reads none.
    fn hold_click(&mut self, ctx: &egui::Context, raw: &mut egui::RawInput) {
        use egui::Event;
        let pass = ctx.cumulative_pass_nr();
        let replayed = self.held_click.is_some();
        if let Some(held) = self.held_click.take_if(|h| h.viewport == raw.viewport_id) {
            // eframe gives the same input again when no pass took it: the keys still stand first.
            let at = if held.pass == pass { held.after.min(raw.events.len()) } else { 0 };
            raw.events.splice(at..at, held.events);
        }
        // Keys the last pass left for this one stand before all of these.
        let ahead = !self.typed_ahead.1.is_empty() && self.typed_ahead.0 + 1 == pass;
        if self.held_click.is_some() || !(ahead || replayed || self.editor.is_some() || self.grid.has_keys) {
            return;
        }
        let is_key = |e: &Event| matches!(e, Event::Text(_) | Event::Paste(_) | Event::Ime(_) | Event::Key { pressed: true, .. });
        let (mut keys, mut released) = (ahead, false);
        let Some(after) = raw.events.iter().position(|e| match e {
            Event::PointerButton { pressed: true, .. } => keys,
            Event::PointerButton { pressed: false, .. } => {
                released = true;
                false
            }
            e => {
                let key = is_key(e);
                keys |= key;
                key && released
            }
        }) else {
            return;
        };
        let events = raw.events.split_off(after);
        self.held_click = Some(HeldClick { viewport: raw.viewport_id, pass, after, events });
        self.grid.scroll_waits = true;
        ctx.request_repaint();
    }

    /// The host calls it before anything else reads the input. Holds a click back that keys stand before, records capture geometry from the fresh raw frame, then offers exactly one pending synthetic batch and tracks whether it was applied.
    pub fn raw_input_hook(&mut self, ctx: &egui::Context, raw: &mut egui::RawInput) {
        self.hold_click(ctx, raw);
        // Capture geometry from this frame's real input before any synthetic event is added. This
        // runs on every native frame, including hidden/minimized logic-only ticks, so a resize,
        // DPI/zoom change, Wayland frame without `inner_rect`, or minimize/restore is recorded
        // even though egui's last UI pass still describes the old layout.
        let geometry = control::CaptureGeometry::from_raw_input(raw, ctx);
        control::note_capture_geometry(self, geometry);
        self.capture_geometry_from_raw = true;
        // One unapplied gesture step at a time. eframe retains an unconsumed `RawInput` for the
        // next pass and for a hidden logic-only tick, so the batch is offered once and survives
        // until a `ui` pass applies it (which pops it). Press and release stay distinct batches.
        //
        // A completed egui pass may have consumed the injected events without applying them: the
        // font gate returns before input handling, but `begin_pass` has already taken the events.
        // `cumulative_pass_nr` only advances when a pass ends, so a newer value with the batch
        // still pending means exactly that, and the step is offered again for the next real pass.
        if self.synthetic_pending {
            let consumed_by_an_unapplied_pass = self.synthetic_injected_at_pass.is_some_and(|pass| ctx.cumulative_pass_nr() > pass);
            if !consumed_by_an_unapplied_pass {
                return;
            }
        }
        if let Some(batch) = self.synthetic.front() {
            raw.events.extend(batch.iter().cloned());
            self.synthetic_pending = true;
            self.synthetic_injected_at_pass = Some(ctx.cumulative_pass_nr());
        }
    }
}
