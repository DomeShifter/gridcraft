//! Data imported from other workbooks by IMPORTRANGE (StarSheets 0112).
//!
//! A formula never fetches anything itself: every copy of a workbook that is edited together must
//! work out the same values. The host application fetches the source range (and checks who may
//! read it), then gives every copy the same snapshot with the `imports.set` command. The
//! snapshots live here, in the workbook, and IMPORTRANGE only shows them.
//!
//! An import is known by its key: the two texts the formula gives, trimmed (what file, what
//! range). A key with no entry here is *waiting*: the formula shows `#REF!` until the host
//! delivers a snapshot or an error for it.

use std::sync::Arc;

use gridcraft_core::{Array, CellRef, RangeRef, Value};
use serde::{Deserialize, Serialize};

/// Most cells one import may hold.
pub const IMPORT_MAX_CELLS: usize = 50_000;
/// Most imports one workbook may hold.
pub const IMPORT_MAX_COUNT: usize = 50;
/// Longest source text (a link or a file id) and longest range text of a key.
pub const IMPORT_MAX_KEY_TEXT: usize = 2_048;

/// What an IMPORTRANGE formula asks for: the source file as the formula names it (a link or an
/// id; the host works out which file that is) and the range text (`Sheet1!A1:C10`).
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub struct ImportKey {
    pub source: String,
    pub range: String,
}

impl ImportKey {
    /// The key for IMPORTRANGE's two arguments, or `None` when they can never name an import: an
    /// empty or over-long source, or a range that is neither `A1`, `A1:B2`, `A:C`, `2:5` or `A2:C`
    /// (with or without a sheet name before a `!`) nor the name of a named range (`cityPop`).
    pub fn new(source: &str, range: &str) -> Option<ImportKey> {
        let (source, range) = (source.trim(), range.trim());
        if source.is_empty() || source.len() > IMPORT_MAX_KEY_TEXT || range.len() > IMPORT_MAX_KEY_TEXT || !range_text_ok(range) {
            return None;
        }
        Some(ImportKey { source: source.to_string(), range: range.to_string() })
    }
}

/// Whether `text` is a range a source workbook could have: an optional sheet name (quoted or
/// not) and `!`, then a cell, a block, whole columns or rows, or a block open at the bottom or
/// the right (`A2:C`, `A2:5`), as Google Sheets accepts.
fn range_text_ok(text: &str) -> bool {
    if defined_name_ok(text) {
        return true;
    }
    let cells = match text.rsplit_once('!') {
        Some((sheet, cells)) => {
            let name = sheet.trim();
            let name = name.strip_prefix('\'').and_then(|n| n.strip_suffix('\'')).unwrap_or(name);
            if name.trim().is_empty() {
                return false;
            }
            cells
        }
        None => text,
    };
    if RangeRef::parse(cells).is_some() {
        return true;
    }
    let Some((a, b)) = cells.trim().split_once(':') else { return false };
    let b = b.strip_prefix('$').unwrap_or(b);
    let open_end =
        !b.is_empty() && ((b.len() <= 3 && b.bytes().all(|c| c.is_ascii_alphabetic())) || (b.len() <= 7 && b.bytes().all(|c| c.is_ascii_digit())));
    CellRef::parse(a).is_some() && open_end
}

/// Whether `text` has the shape of a named range (StarSheets card 72): a letter or `_` first, then
/// letters, digits, `_` or `.`, and not a cell or range (`A1` and `AB12` stay ranges). Whether
/// the source really has that name is for the host to find out.
fn defined_name_ok(text: &str) -> bool {
    let mut chars = text.chars();
    let Some(first) = chars.next() else { return false };
    (first.is_alphabetic() || first == '_')
        && chars.all(|c| c.is_alphanumeric() || c == '_' || c == '.')
        && RangeRef::parse(text).is_none()
        && CellRef::parse(text).is_none()
}

/// Why the host could not deliver an import. The formula shows `#REF!` for each; the application
/// explains which it is.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum ImportError {
    /// Nobody has allowed this workbook to read the source yet.
    NeedsAccess,
    /// The source file doesn't exist, or may not be read (one answer for both, on purpose).
    NotFound,
    /// The source has no such sheet or range.
    BadRange,
    /// The range holds more than [`IMPORT_MAX_CELLS`] cells.
    TooLarge,
    /// The source imports, directly or through other files, from this workbook.
    Circular,
}

impl ImportError {
    pub const ALL: [ImportError; 5] =
        [ImportError::NeedsAccess, ImportError::NotFound, ImportError::BadRange, ImportError::TooLarge, ImportError::Circular];

    /// The name commands use.
    pub fn name(self) -> &'static str {
        match self {
            ImportError::NeedsAccess => "needsAccess",
            ImportError::NotFound => "notFound",
            ImportError::BadRange => "badRange",
            ImportError::TooLarge => "tooLarge",
            ImportError::Circular => "circular",
        }
    }

    pub fn parse(name: &str) -> Option<ImportError> {
        ImportError::ALL.into_iter().find(|e| e.name() == name)
    }
}

/// What the host delivered for a key.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum ImportState {
    /// The source range's values when the host last read them. Shared: a copy of the workbook
    /// (every edit's undo step) doesn't copy them.
    Snapshot(Arc<Array>),
    Error(ImportError),
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Import {
    #[serde(flatten)]
    pub key: ImportKey,
    pub state: ImportState,
}

/// A workbook's imports, in key order (so two copies given the same commands in any order hold
/// the same list). Shared between copies of the workbook.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(transparent)]
pub struct Imports(Arc<Vec<Import>>);

impl Imports {
    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }
    pub fn len(&self) -> usize {
        self.0.len()
    }
    pub fn iter(&self) -> impl Iterator<Item = &Import> {
        self.0.iter()
    }
    pub fn get(&self, key: &ImportKey) -> Option<&ImportState> {
        self.0.binary_search_by(|i| i.key.cmp(key)).ok().map(|i| &self.0[i].state)
    }

    /// The value IMPORTRANGE shows for `key`: the snapshot, or `#REF!` while the import is
    /// waiting, failed, or (in a file made by hand) is larger than an import may be.
    pub fn value(&self, key: &ImportKey) -> Value {
        match self.get(key) {
            Some(ImportState::Snapshot(a)) if a.data.len() <= IMPORT_MAX_CELLS => match a.data.as_slice() {
                [one] => one.clone(),
                _ => Value::Array(a.clone()),
            },
            _ => Value::Error(gridcraft_core::CellError::Ref),
        }
    }

    /// Stores `state` for `key` (`None`: forgets the key, which is then waiting again). `Err` with
    /// the reason when a limit refuses it; `Ok(false)` when nothing changed.
    pub fn set(&mut self, key: ImportKey, state: Option<ImportState>) -> Result<bool, String> {
        if let Some(ImportState::Snapshot(a)) = &state
            && a.data.len() > IMPORT_MAX_CELLS
        {
            return Err(format!("an import holds at most {IMPORT_MAX_CELLS} cells; this one has {}", a.data.len()));
        }
        let found = self.0.binary_search_by(|i| i.key.cmp(&key));
        match (found, state) {
            (Ok(i), Some(state)) if self.0[i].state == state => Ok(false),
            (Ok(i), Some(state)) => {
                Arc::make_mut(&mut self.0)[i].state = state;
                Ok(true)
            }
            (Ok(i), None) => {
                Arc::make_mut(&mut self.0).remove(i);
                Ok(true)
            }
            (Err(_), None) => Ok(false),
            (Err(_), Some(_)) if self.0.len() >= IMPORT_MAX_COUNT => Err(format!("a workbook holds at most {IMPORT_MAX_COUNT} imports")),
            (Err(i), Some(state)) => {
                Arc::make_mut(&mut self.0).insert(i, Import { key, state });
                Ok(true)
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keys_are_trimmed_and_bad_ranges_have_none() {
        let k = ImportKey::new("  file-1 ", " Sheet1!A1:C10 ").unwrap();
        assert_eq!((k.source.as_str(), k.range.as_str()), ("file-1", "Sheet1!A1:C10"));
        for ok in ["A1", "A1:B2", "$A$1:$B$2", "A:C", "2:5", "A2:C", "A2:9", "Sheet1!A1", "'My Sheet'!A:C", "Data!A2:C"] {
            assert!(ImportKey::new("f", ok).is_some(), "{ok}");
        }
        for name in ["cityPop", "Sheet1", "_total", "sales.2026", "Ümsatz"] {
            assert!(ImportKey::new("f", name).is_some(), "a named range: {name}");
        }
        for bad in ["", "1abc", ".x", "city pop", "Sheet1!", "!A1", "''!A1", "A1:", "A1:B2:C3", "hello world", "Sheet1!nothing", "A1:?"] {
            assert!(ImportKey::new("f", bad).is_none(), "{bad}");
        }
        assert!(ImportKey::new(" ", "A1").is_none());
        assert!(ImportKey::new(&"x".repeat(IMPORT_MAX_KEY_TEXT + 1), "A1").is_none());
    }

    #[test]
    fn the_store_keeps_key_order_and_its_limits() {
        let grid = |n: usize| ImportState::Snapshot(Arc::new(Array::new(n, 1, vec![Value::number(1.0); n]).unwrap()));
        let key = |s: &str| ImportKey::new(s, "A1:A9").unwrap();
        let mut st = Imports::default();
        assert_eq!(st.set(key("b"), Some(grid(2))), Ok(true));
        assert_eq!(st.set(key("a"), Some(ImportState::Error(ImportError::NotFound))), Ok(true));
        assert_eq!(st.set(key("b"), Some(grid(2))), Ok(false), "the same snapshot again changes nothing");
        assert_eq!(st.iter().map(|i| i.key.source.as_str()).collect::<Vec<_>>(), ["a", "b"]);
        assert_eq!(st.value(&key("a")), Value::Error(gridcraft_core::CellError::Ref));
        assert_eq!(st.value(&key("c")), Value::Error(gridcraft_core::CellError::Ref), "waiting");
        assert!(matches!(st.value(&key("b")), Value::Array(_)));
        assert!(st.set(key("b"), Some(grid(IMPORT_MAX_CELLS))).is_ok());
        assert!(st.set(key("b"), Some(grid(IMPORT_MAX_CELLS + 1))).is_err());
        assert_eq!(st.set(key("a"), None), Ok(true));
        assert_eq!(st.set(key("a"), None), Ok(false));
        for i in 0..IMPORT_MAX_COUNT - 1 {
            st.set(key(&format!("n{i}")), Some(grid(1))).unwrap();
        }
        assert_eq!(st.len(), IMPORT_MAX_COUNT);
        assert!(st.set(key("one more"), Some(grid(1))).is_err());
        assert!(st.set(key("b"), Some(grid(3))).is_ok(), "a full store still takes a new snapshot for a key it has");
        let json = serde_json::to_string(&st).unwrap();
        assert_eq!(serde_json::from_str::<Imports>(&json).unwrap(), st);
    }

    #[test]
    fn every_error_has_a_name_that_reads_back() {
        for e in ImportError::ALL {
            assert_eq!(ImportError::parse(e.name()), Some(e));
            assert_eq!(serde_json::to_string(&e).unwrap(), format!("\"{}\"", e.name()));
        }
        assert_eq!(ImportError::parse("nope"), None);
    }
}
