//! The fonts a print is set in: the host's own, as on its screen, or the standard fonts every PDF
//! reader has.
use std::collections::HashMap;
use std::sync::{Arc, Mutex, PoisonError};

use super::Font;

/// Which font a piece of a page wants.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct WantedFont<'a> {
    /// A cell's or a text box's font; `None`: the screen's own lettering, which charts, headings,
    /// headers and footers have.
    pub name: Option<&'a str>,
    pub bold: bool,
    pub italic: bool,
}

type Find = dyn Fn(WantedFont<'_>) -> Option<Font> + Send + Sync;

/// Fonts already found, by name and then by weight and slant.
type Found = HashMap<Option<String>, HashMap<(bool, bool), Font>>;

/// Where a print gets its fonts. The default knows none: a print has the standard fonts.
#[derive(Clone, Default)]
pub struct PrintFonts {
    find: Option<Arc<Find>>,
    found: Arc<Mutex<Found>>,
}

impl std::fmt::Debug for PrintFonts {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("PrintFonts").field("own", &self.is_own()).finish()
    }
}

impl PrintFonts {
    /// `find` gives a font made with [`gridcraft_pdf::own_font`]; for `None` a standard one is used.
    pub fn new(find: impl Fn(WantedFont<'_>) -> Option<Font> + Send + Sync + 'static) -> PrintFonts {
        PrintFonts { find: Some(Arc::new(find)), found: Arc::default() }
    }

    /// The same source, asked anew: the fonts there are may have changed since the last print.
    pub(super) fn fresh(&self) -> PrintFonts {
        self.found.lock().unwrap_or_else(PoisonError::into_inner).clear();
        self.clone()
    }

    /// The fonts the last print or preview was set in: their names, bold, italic.
    pub fn used(&self) -> Vec<(String, bool, bool)> {
        let found = self.found.lock().unwrap_or_else(PoisonError::into_inner);
        found
            .iter()
            .filter_map(|(name, styles)| Some((name.as_ref()?, styles)))
            .flat_map(|(n, s)| s.keys().map(|(b, i)| (n.clone(), *b, *i)))
            .collect()
    }

    /// The host gives its own fonts.
    pub fn is_own(&self) -> bool {
        self.find.is_some()
    }

    /// The font of a cell or a text box.
    pub(super) fn named(&self, name: &str, bold: bool, italic: bool) -> Font {
        self.get(Some(name), bold, italic)
    }

    /// The font of charts, headings, headers and footers.
    pub(super) fn plain(&self, bold: bool, italic: bool) -> Font {
        self.get(None, bold, italic)
    }

    fn get(&self, name: Option<&str>, bold: bool, italic: bool) -> Font {
        let standard = || Font::styled(Font::family_for(name.unwrap_or_default()), bold, italic);
        let Some(find) = &self.find else { return standard() };
        let key = name.map(str::to_string);
        let mut found = self.found.lock().unwrap_or_else(PoisonError::into_inner);
        *found.entry(key).or_default().entry((bold, italic)).or_insert_with(|| find(WantedFont { name, bold, italic }).unwrap_or_else(standard))
    }
}
