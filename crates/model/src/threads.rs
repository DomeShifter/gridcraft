//! Which comment thread is which (StarSheets card 580). A thread has an identity of its own
//! ([`Comment::id`]), whoever began it, whenever, and wherever its cell goes: the `id` an .xlsx
//! file holds for it. It is worked out from what the thread is when it first appears, so everybody
//! who runs the same command gives the same one, and is kept from then on.

use std::collections::HashMap;

use gridcraft_core::CellRef;

use crate::{Comment, Workbook};

/// Whether `id` can stand in a file as a thread's: a GUID in braces.
pub fn is_thread_id(id: &str) -> bool {
    let b = id.as_bytes();
    b.len() == 38
        && b.iter().enumerate().all(|(i, c)| match i {
            0 => *c == b'{',
            37 => *c == b'}',
            9 | 14 | 19 | 24 => *c == b'-',
            _ => c.is_ascii_digit() || (b'A'..=b'F').contains(c),
        })
}

/// Gives every thread without an id, or with one that another thread has too, an id of its own.
/// Of two with the same one (a copy), the thread that is where `home` says keeps it, else the
/// first.
pub fn name_threads(wb: &mut Workbook, home: &HashMap<String, (usize, CellRef)>) {
    let mut held: HashMap<String, (usize, CellRef)> = HashMap::new();
    let mut threads = Vec::new();
    for (i, sh) in wb.sheets.iter().enumerate() {
        for (at, c) in sh.comments.iter().filter(|(_, c)| c.threaded) {
            let here = (i, *at);
            threads.push(here);
            if is_thread_id(&c.id) {
                let keeps = held.entry(c.id.clone()).or_insert(here);
                if home.get(&c.id) == Some(&here) {
                    *keeps = here;
                }
            }
        }
    }
    for here in threads {
        let Some(c) = wb.sheets.get(here.0).and_then(|sh| sh.comments.get(&here.1)) else { continue };
        if held.get(&c.id) == Some(&here) {
            continue;
        }
        let Some(id) = (0u32..).map(|n| made(c, n)).find(|id| !held.contains_key(id)) else { continue };
        if let Some(c) = wb.sheet_mut(here.0).and_then(|sh| sh.comments.get_mut(&here.1)) {
            c.id.clone_from(&id);
        }
        held.insert(id, here);
    }
}

/// What stands in the threads `of`, for telling whether somebody wrote in one of them since. Not
/// their dates: a file writes those another way.
pub fn threads_mark<'a>(of: impl IntoIterator<Item = &'a Comment>) -> String {
    let mut h = Hash::new(0);
    for c in of {
        h.text(&c.id);
        h.words(c);
    }
    format!("{:016x}", h.0)
}

/// The `n`th id that thread `c` could get. Its cell is no part of it: rows may have moved in one
/// person's copy of the workbook and not yet in another's.
fn made(c: &Comment, n: u32) -> String {
    let half = |salt: u8| {
        let mut h = Hash::new(salt);
        h.bytes(&n.to_le_bytes());
        h.text(&c.id);
        h.words(c);
        c.dates.iter().for_each(|d| h.text(d));
        h.0
    };
    let (a, b) = (half(1), half(2));
    format!("{{{:08X}-{:04X}-4{:03X}-9{:03X}-{:012X}}}", a >> 32, (a >> 16) & 0xFFFF, a & 0xFFF, (b >> 48) & 0xFFF, b & 0xFFFF_FFFF_FFFF)
}

/// FNV-1a: the same on every machine.
struct Hash(u64);

impl Hash {
    fn new(salt: u8) -> Hash {
        let mut h = Hash(0xcbf2_9ce4_8422_2325);
        h.bytes(&[salt]);
        h
    }
    fn bytes(&mut self, b: &[u8]) {
        for x in b {
            self.0 = (self.0 ^ u64::from(*x)).wrapping_mul(0x0100_0000_01b3);
        }
    }
    fn text(&mut self, s: &str) {
        self.bytes(&(s.len() as u64).to_le_bytes());
        self.bytes(s.as_bytes());
    }
    fn words(&mut self, c: &Comment) {
        self.text(&c.author);
        self.text(&c.text);
        self.bytes(&(c.replies.len() as u64).to_le_bytes());
        for (who, text) in &c.replies {
            self.text(who);
            self.text(text);
        }
    }
}
