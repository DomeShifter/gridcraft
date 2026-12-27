use super::{Json, SheetApp, json, now_ms, printing};

impl SheetApp {
    /// Web: `file.exportPdf` without a path returns the PDF as base64; hand it to the browser as a download.
    pub(super) fn deliver_pdf(&mut self, result: &Json) {
        self.say_left_out(result, "A PDF can have 2,000 pages at most, so the pages after those were left out.");
        if result.get("path").is_some() {
            return;
        }
        if let Some(dl) = &self.services.download
            && let Some(b) = result.get("base64").and_then(Json::as_str).and_then(gridcraft_engine::io::base64_decode)
        {
            let title = self.session.active().map(|d| d.display_title()).unwrap_or_else(|| "Book1".into());
            dl(&format!("{}.pdf", gridcraft_engine::io::title_stem(&title)), &b);
        }
    }

    /// Something is missing from this PDF or print: the person has to know. `pages`: what to say when
    /// it is pages past the limit.
    fn say_left_out(&mut self, result: &Json, pages: &'static str) {
        let mut words = Vec::new();
        if result.get("cut").and_then(Json::as_bool) == Some(true) {
            words.push(self.ui.language.tr(pages).to_owned());
        }
        let letters = result.get("lettersLeftOut").and_then(Json::as_u64).unwrap_or(0);
        if letters > 0 {
            let said = "There are more different Chinese, Japanese or other special characters here than one PDF or print can hold. Characters shown as an empty box: {n}.";
            words.push(self.ui.language.tr(said).replace("{n}", &letters.to_string()));
        }
        if !words.is_empty() {
            self.alert(words.join(" "));
        }
    }

    /// The host runs it later.
    pub(super) fn holds_pdf(&self, id: &str, params: &Json) -> bool {
        self.services.hold_pdf.as_ref().is_some_and(|hold| hold(self, id, params))
    }

    /// Runs a `file.print` or `file.exportPdf` that [`Services::hold_pdf`](crate::Services::hold_pdf)
    /// put off.
    pub fn run_held_pdf(&mut self, id: &str, params: Json) {
        let hold = self.services.hold_pdf.take();
        self.run_or_alert(id, params);
        self.services.hold_pdf = hold;
    }

    /// Asks for a `.pdf` path with the save picker, then re-runs `file.exportPdf` with it. Other
    /// params (range, sheets, fitToPage) are kept. A cancelled picker does nothing.
    pub(super) fn export_pdf_with_picker(&mut self, mut params: Json) {
        if !self.commit_edit(0, 0, false, false) {
            return;
        }
        let title = self.session.active().map(|d| d.display_title()).unwrap_or_else(|| "Book1".into());
        let stem = gridcraft_engine::io::title_stem(&title);
        let Some(pick) = &self.services.pick_save else { return };
        let Some(path) = pick(&format!("{stem}.pdf")) else { return };
        // The picker may suggest a workbook extension; the export writes a PDF.
        let path = std::path::Path::new(&path).with_extension("pdf").to_string_lossy().into_owned();
        match &mut params {
            Json::Object(map) => {
                map.insert("path".into(), Json::String(path));
            }
            other => *other = json!({"path": path}),
        }
        if let Err(e) = self.run("file.exportPdf", params) {
            self.alert(e);
        }
    }

    /// Builds the selected sheets' print-ready PDF and hands it to the desktop worker or the
    /// browser. Rendering errors use the usual alert; asynchronous spooler errors stay visible
    /// on the Print page. The engine command still returns PDF bytes without submitting.
    pub fn print_now(&mut self, params: Json) {
        if self.holds_pdf("file.print", &params) {
            return;
        }
        if let Err(error) = self.submit_print(params) {
            self.alert(error);
        }
    }

    pub(super) fn submit_print(&mut self, params: Json) -> Result<Json, String> {
        if self.services.print_native.is_some() && !self.printing.ready() {
            return Err("Select an available printer in File > Print before submitting.".into());
        }
        let pdf = self.run("file.print", params)?;
        let encoded = pdf.get("base64").and_then(Json::as_str).ok_or("The print command did not produce a PDF.")?;
        let bytes = gridcraft_engine::io::base64_decode(encoded).ok_or("Couldn't decode the generated PDF.")?;
        let len = bytes.len();
        if let Some(submit) = &self.services.print_native {
            self.printing.begin(submit(bytes, self.printing.settings.clone())).map_err(|_| "A print job is already being submitted.".to_owned())?;
            self.print_feedback_seen = None;
        } else if let Some(print) = &self.services.print {
            print(&bytes);
        } else {
            return Err("Printing is unavailable here; export a PDF instead.".into());
        }
        self.say_left_out(&pdf, "A print can have 2,000 pages at most, so the pages after those were left out.");
        Ok(json!({"printing": true, "bytes": len, "pending": self.services.print_native.is_some()}))
    }

    /// Terminal feedback also reaches the normal window when printing starts through control.
    /// Polls printing feedback. Called once per frame from [`Self::logic`]; the direct calls in
    /// `tests/native_print.rs` deliberately bypass the lifecycle to test this helper alone.
    pub fn poll_printing(&mut self, ctx: &egui::Context) {
        self.printing.poll(ctx);
        if self.printing.message == self.print_feedback_seen {
            return;
        }
        self.print_feedback_seen = self.printing.message.clone();
        let Some(message @ (printing::Feedback::Submitted(_) | printing::Feedback::Failed(_) | printing::Feedback::WorkerStopped)) =
            self.printing.message.clone()
        else {
            return;
        };
        let text = printing::feedback(&message, self.ui.language, |label| self.ui.language.tr(label).to_owned());
        if matches!(message, printing::Feedback::Submitted(_)) {
            self.toast = Some((text, now_ms()));
        } else {
            self.alert(text);
        }
    }
}
