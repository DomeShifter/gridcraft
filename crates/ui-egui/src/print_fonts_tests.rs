//! A PDF in the screen's fonts is as wide as the screen, and the preview shows it.
#![allow(clippy::unwrap_used, reason = "tests")]
use egui::{FontId, Shape, pos2};
use gridcraft_engine::cmd::print::pdf::{Font, text_width};
use gridcraft_engine::cmd::print::{PrintJob, pdf::Step};
use gridcraft_engine::{Session, model};
use serde_json::json;

use crate::{Services, SheetApp, theme};

/// The app's own setup, so that the sheet's font roles are there.
fn with_fonts() -> (egui::Context, SheetApp) {
    let ctx = egui::Context::default();
    ctx.set_fonts(theme::pinned_font_definitions());
    let mut out = ctx.run_ui(Default::default(), |_| {});
    out.textures_delta.clear();
    let mut app = SheetApp::new(Session::new(), Services { own_print_fonts: true, ..Default::default() });
    app.session.new_workbook();
    app.session.print_fonts = super::of_screen(&ctx, None);
    (ctx, app)
}

#[test]
fn a_line_is_as_wide_in_the_pdf_as_on_screen() {
    let (ctx, mut app) = with_fonts();
    let lines = ["Dvořák", "Łódź ő ș ğ", "Ελλάδα", "Привет", "AVATAR To, fi", "a\u{1F600}b \u{2713} \u{2260}", "\u{378}"];
    let rows: Vec<Vec<&str>> = lines.iter().map(|l| vec![*l, *l]).collect();
    app.session.execute("range.setValues", json!({"range": "A1", "values": rows})).unwrap();
    app.session.execute("home.bold", json!({"range": "B1:B7"})).unwrap();
    app.session.execute("home.columnWidth", json!({"range": "A1:B1", "width": 400})).unwrap();
    let mut job = PrintJob::from_params(&app.session, &json!({}), "file.print").unwrap();
    let page = job.page(&app.session.doc().unwrap().wb, 0).unwrap();
    let texts: Vec<(&str, Font)> =
        page.steps().iter().filter_map(|s| if let Step::Text { text, font, .. } = s { Some((text.as_str(), *font)) } else { None }).collect();
    assert_eq!(texts.len(), 14);
    let mut families = std::collections::BTreeSet::new();
    for (text, font) in texts {
        let Font::Own(own) = font else { panic!("{text} is in {font:?}") };
        families.insert(own.name());
        let id = FontId::new(500.0, egui::FontFamily::Name(own.name().into()));
        let screen = ctx.fonts_mut(|f| f.layout_no_wrap(text.to_string(), id, egui::Color32::BLACK)).size().x;
        let paper = text_width(font, 500.0, text);
        assert!((screen - paper).abs() < 0.01 * screen, "{text} in {}: {screen} on screen, {paper} on paper", own.name());
    }
    let cell = |bold| model::Font { bold, ..Default::default() };
    let family = |f: model::Font| theme::cell_family(&f.name, f.bold, f.italic).to_string();
    assert_eq!(families, [family(cell(false)), family(cell(true))].into());
}

#[test]
fn the_preview_sets_a_line_as_the_pdf_does() {
    let (ctx, mut app) = with_fonts();
    app.session.execute("cell.set", json!({"cell": "A1", "input": "Dvořák"})).unwrap();
    let mut job = PrintJob::from_params(&app.session, &json!({}), "file.print").unwrap();
    let mut view = crate::print_preview::PagePreview::new(job.page(&app.session.doc().unwrap().wb, 0).unwrap());
    let at = egui::Rect::from_min_size(pos2(10.0, 10.0), view.size());
    let mut out = ctx.run_ui(Default::default(), |ui| view.paint(&ui.painter().with_clip_rect(egui::Rect::EVERYTHING), at));
    out.textures_delta.clear();
    let line = out.shapes.iter().find_map(|s| if let Shape::Text(t) = &s.shape { (t.galley.text() == "Dvořák").then_some(t) } else { None });
    let family = &line.unwrap().galley.job.sections[0].format.font_id.family;
    assert_eq!(*family, theme::cell_family(&model::Font::default().name, false, false));
}

/// The person is told, whoever asked for the PDF, and a held one is run later.
#[test]
fn left_out_pages_are_said_and_a_held_print_runs_later() {
    use std::cell::{Cell, RefCell};
    use std::rc::Rc;
    let (got, hold) = (Rc::new(RefCell::new(Vec::new())), Rc::new(Cell::new(true)));
    let (mut app, asked) = (with_fonts().1, Rc::new(RefCell::new(Vec::new())));
    let (g, p, h, a) = (got.clone(), got.clone(), hold.clone(), asked.clone());
    app.services.download = Some(Box::new(move |_, bytes| g.borrow_mut().push(bytes.len())));
    app.services.print = Some(Box::new(move |bytes| p.borrow_mut().push(bytes.len())));
    app.services.hold_pdf = Some(Box::new(move |_, id, _| {
        a.borrow_mut().push(id.to_string());
        h.get()
    }));
    app.session.execute("cell.set", json!({"cell": "A1", "input": "x"})).unwrap();
    for id in ["file.exportPdf", "file.print"] {
        app.run_or_alert(id, json!({}));
        assert!(got.borrow().is_empty(), "{id} waits");
        app.run_held_pdf(id, json!({}));
        assert_eq!(got.borrow_mut().drain(..).count(), 1, "{id} ran");
        assert!(app.message.is_none(), "nothing is missing");
    }
    assert_eq!(*asked.borrow(), ["file.exportPdf", "file.print"]);
    hold.set(false);
    app.session.execute("cell.set", json!({"cell": "A200000", "input": "end"})).unwrap();
    for id in ["file.exportPdf", "file.print"] {
        app.run_or_alert(id, json!({}));
        assert!(app.message.take().is_some_and(|m| m.1.contains("2,000 pages")), "{id}");
    }
}

/// Letters the PDF has no room for are said too, with how many they are.
#[test]
fn left_out_letters_are_said() {
    use gridcraft_engine::cmd::print::pdf::{DrawLetter, LetterPicture};
    let (ctx, mut app) = with_fonts();
    let draw: DrawLetter = std::sync::Arc::new(|letter, _| {
        let mut n = letter.chars().next()? as u32;
        // Nothing to pack: a megabyte each.
        let noise = std::iter::repeat_with(|| {
            n ^= n << 13;
            n ^= n >> 17;
            n ^= n << 5;
            n as u8
        });
        let rgba = noise.take(4 * 512 * 512).collect();
        Some(LetterPicture { width: 512, height: 512, rgba, colour: true, em: 512.0, left: 0.0, top: 512.0, advance: 512.0 })
    });
    app.session.print_fonts = super::of_screen(&ctx, Some(draw));
    app.services.download = Some(Box::new(|_, _| {}));
    app.services.print = Some(Box::new(|_| {}));
    let said = |app: &mut SheetApp, count: u32| {
        let rows: Vec<Vec<String>> = (0..count).map(|n| vec![char::from_u32(0x4E00 + n).unwrap().to_string()]).collect();
        app.session.execute("range.setValues", json!({"range": "A1", "values": rows})).unwrap();
        ["file.exportPdf", "file.print"].map(|id| {
            app.run_or_alert(id, json!({}));
            app.message.take().map(|m| m.1)
        })
    };
    assert_eq!(said(&mut app, 3), [None, None]);
    for words in said(&mut app, 40) {
        let words = words.unwrap();
        let count: u32 = words.trim_end_matches('.').rsplit(' ').next().unwrap().parse().unwrap();
        assert!(words.contains("shown as an empty box") && (5..15).contains(&count), "{words}");
    }
}
