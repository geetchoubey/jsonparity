//! wasm-bindgen facade over `jsonparity-core` (SPEC §17).
//!
//! Every method only converts arguments and results; the logic lives in
//! [`jsonparity_core::Session`]. Documents are `0` (A) or `1` (B); row and
//! byte counts are `u32` (saturating), matching the 4 GiB address space.
//!
//! **Out of memory (E019).** The release build uses `panic = "abort"`, so an
//! allocation failure inside the engine traps and the page restarts the
//! worker (E900, SPEC §16.3). The large, input-proportional allocations are
//! made fallibly instead: the source buffer and the node/key tables are
//! grown with `try_reserve` before each `feed`, and a failure fails that
//! document with E019 while the other document stays intact (SPEC §6.3).

use jsonparity_core::diag::Code;
use jsonparity_core::encoding::{self, Encoding};
use jsonparity_core::{Doc, DocStatus, Session, Status};
use wasm_bindgen::prelude::*;

fn doc(index: u8) -> Doc {
    Doc::from_index(index)
}

fn u32_sat(v: u64) -> u32 {
    u32::try_from(v).unwrap_or(u32::MAX)
}

/// Encoding of an input from its first (up to 4) bytes (SPEC §6.2):
/// 0 UTF-8, 1 UTF-8 with BOM, 2 UTF-16 LE, 3 UTF-16 LE with BOM,
/// 4 UTF-16 BE, 5 UTF-16 BE with BOM, 6 UTF-32 (rejected with E021).
#[wasm_bindgen]
pub fn detect_encoding(first: &[u8]) -> u8 {
    match encoding::detect(first) {
        Encoding::Utf8 => 0,
        Encoding::Utf8Bom => 1,
        Encoding::Utf16Le { bom: false } => 2,
        Encoding::Utf16Le { bom: true } => 3,
        Encoding::Utf16Be { bom: false } => 4,
        Encoding::Utf16Be { bom: true } => 5,
        Encoding::Utf32 => 6,
    }
}

/// The engine owning both documents.
#[wasm_bindgen]
#[derive(Default)]
pub struct Engine {
    s: Session,
}

#[wasm_bindgen]
impl Engine {
    #[wasm_bindgen(constructor)]
    pub fn new() -> Engine {
        Engine { s: Session::new() }
    }

    /// Starts a new input for `doc`, reserving `size_hint` bytes.
    pub fn reset(&mut self, doc_index: u8, size_hint: u32) {
        self.s.reset(doc(doc_index), size_hint as usize);
    }

    /// Feeds UTF-8 bytes; returns 0 to continue, 1 if parsing failed.
    pub fn feed(&mut self, doc_index: u8, bytes: &[u8]) -> u8 {
        u8::from(self.s.feed(doc(doc_index), bytes) == DocStatus::Failed)
    }

    /// Records a stripped byte order mark (W001) for input encoding `label`.
    pub fn note_bom(&mut self, doc_index: u8, label: &str) {
        self.s.note_bom(doc(doc_index), label);
    }

    /// Fails `doc` with E008, E019, E020, E021 or E023 (anything else → E900).
    pub fn reject(&mut self, doc_index: u8, code: &str, offset: u32) {
        let code = Code::parse(code).unwrap_or(Code::E900);
        self.s.reject(doc(doc_index), code, offset as usize);
    }

    /// JSON `{ok, diagnostics, nodes, bytes, rootHash, suggestions}`.
    pub fn finish(&mut self, doc_index: u8) -> String {
        self.s.finish(doc(doc_index))
    }

    pub fn clear(&mut self, doc_index: u8) {
        self.s.clear(doc(doc_index));
    }

    pub fn swap(&mut self) {
        self.s.swap();
    }

    /// `""` on success, else JSON diagnostics (O00x).
    pub fn set_options(&mut self, json: &str) -> String {
        self.s.set_options(json)
    }

    /// "Sort keys"; returns the new total row count (0 without a result).
    pub fn set_sort_keys(&mut self, on: bool) -> u32 {
        u32_sat(self.s.set_sort_keys(on))
    }

    pub fn roots_equal(&self) -> bool {
        self.s.roots_equal()
    }

    /// Raw root hashes (without ignore rules) are equal.
    pub fn roots_equal_raw(&self) -> bool {
        self.s.roots_equal_raw()
    }

    /// `doc`'s current root hash: 32 hex digits, or `""` if not ready.
    pub fn root_hash(&self, doc_index: u8) -> String {
        self.s
            .root_hash(doc(doc_index))
            .map_or_else(String::new, |h| format!("{h:032x}"))
    }

    /// Whether a ready document still needs re-hashing under the ignore rules.
    pub fn rehash_pending(&self) -> bool {
        self.s.rehash_pending()
    }

    /// 0 = running, 1 = done.
    pub fn rehash_step(&mut self, budget: u32) -> u8 {
        u8::from(self.s.rehash_step(budget) == Status::Done)
    }

    pub fn diff_begin(&mut self) {
        self.s.diff_begin();
    }

    /// 0 = running, 1 = done.
    pub fn diff_step(&mut self, budget: u32) -> u8 {
        u8::from(self.s.diff_step(budget) == Status::Done)
    }

    /// Work units done so far (progress).
    pub fn diff_units(&self) -> f64 {
        self.s.diff_units() as f64
    }

    pub fn summary(&self) -> String {
        self.s.summary()
    }

    pub fn ops(&self, start: u32, count: u32) -> String {
        self.s.ops(start as usize, count as usize)
    }

    pub fn total_rows(&self) -> u32 {
        u32_sat(self.s.total_rows())
    }

    pub fn rows(&mut self, start: u32, count: u32) -> String {
        self.s.rows(u64::from(start), u64::from(count))
    }

    pub fn expand(&mut self, fold: u32) -> u32 {
        u32_sat(self.s.expand(fold))
    }

    pub fn expand_all(&mut self) -> u32 {
        u32_sat(self.s.expand_all())
    }

    pub fn collapse(&mut self, fold: u32) -> u32 {
        u32_sat(self.s.collapse(fold))
    }

    pub fn collapse_unchanged(&mut self) -> u32 {
        u32_sat(self.s.collapse_unchanged())
    }

    /// Row index of op `op`, or `u32::MAX` if it has none.
    pub fn locate(&mut self, op: u32) -> u32 {
        self.s.locate(op).map_or(u32::MAX, u32_sat)
    }

    pub fn full_text(&self, doc_index: u8, node: u32, offset: u32) -> String {
        self.s.full_text(doc(doc_index), node, u64::from(offset))
    }

    pub fn format(&self, doc_index: u8) -> String {
        self.s.format(doc(doc_index))
    }

    pub fn pane_total(&self, doc_index: u8) -> u32 {
        u32_sat(self.s.pane_total(doc(doc_index)))
    }

    pub fn pane_rows(&self, doc_index: u8, start: u32, count: u32) -> String {
        self.s
            .pane_rows(doc(doc_index), u64::from(start), u64::from(count))
    }

    pub fn patch_begin(&mut self) {
        self.s.patch_begin();
    }

    /// The next chunk of patch text, `""` when finished.
    pub fn patch_step(&mut self, max_bytes: u32) -> String {
        self.s.patch_step(max_bytes)
    }

    /// Current size of the WASM linear memory in bytes (0 natively).
    pub fn memory_bytes(&self) -> u32 {
        memory_bytes()
    }
}

#[cfg(target_arch = "wasm32")]
fn memory_bytes() -> u32 {
    u32_sat(core::arch::wasm32::memory_size(0) as u64 * 65_536)
}

#[cfg(not(target_arch = "wasm32"))]
fn memory_bytes() -> u32 {
    0
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn facade_round_trip() {
        let mut e = Engine::new();
        e.reset(0, 8);
        assert_eq!(e.feed(0, b"[1,2]"), 0);
        assert!(e.finish(0).starts_with("{\"ok\":true"));
        e.reset(1, 8);
        e.feed(1, b"[1,3]");
        e.finish(1);
        e.diff_begin();
        while e.diff_step(10) == 0 {}
        assert!(e.total_rows() > 0);
        assert_eq!(e.locate(0), 2);
        assert_eq!(e.locate(99), u32::MAX);
        e.patch_begin();
        assert!(e.patch_step(1024).contains("replace"));
        assert_eq!(detect_encoding(&[0xFF, 0xFE, b'[', 0]), 3);
        assert_eq!(detect_encoding(b"[]"), 0);
    }
}
