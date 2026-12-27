//! The fonts of the screen for prints and PDFs, so that they look like the sheet on every
//! computer: the same faces, in the order the screen tries them for each letter.
use std::sync::Arc;

use egui::{FontData, FontFamily};
use gridcraft_engine::cmd::print::pdf::{DrawLetter, FaceSource, own_font};
use gridcraft_engine::cmd::print::{PrintFonts, WantedFont};

use crate::theme;

/// The fonts `ctx` has when a print is made. `draw` helps with letters none of them has.
///
/// Finding one takes the Context lock: never run a print command while an egui lock is held.
pub fn of_screen(ctx: &egui::Context, draw: Option<DrawLetter>) -> PrintFonts {
    let ctx = ctx.clone();
    PrintFonts::new(move |wanted| {
        let family = family(wanted);
        let faces: Vec<Arc<FontData>> = ctx.fonts(|f| {
            let all = f.definitions();
            let names = all.families.get(&family)?;
            Some(names.iter().filter_map(|n| all.font_data.get(n)).cloned().collect())
        })?;
        let faces: Vec<FaceSource> = faces.iter().map(|f| source(f)).collect();
        let FontFamily::Name(name) = &family else { return None };
        own_font(name, &faces, draw.clone())
    })
}

/// The family the screen draws it in: a cell's font, or the interface's own.
fn family(wanted: WantedFont<'_>) -> FontFamily {
    match (wanted.name, wanted.bold, wanted.italic) {
        (Some(name), bold, italic) => theme::cell_family(name, bold, italic),
        (None, false, false) => FontFamily::Name(theme::UI.into()),
        (None, true, false) => FontFamily::Name(theme::UI_BOLD.into()),
        // The interface has no italics; a header or footer can.
        (None, bold, true) => theme::cell_family("", bold, true),
    }
}

fn source(face: &FontData) -> FaceSource {
    let FontData { font, index, tweak } = face;
    FaceSource { data: font.clone(), index: *index, scale: tweak.scale, down: tweak.y_offset_factor }
}

#[cfg(test)]
#[path = "print_fonts_tests.rs"]
mod tests;
