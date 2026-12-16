//! The tape: a document's flat, pre-order node list (SPEC §7.7).

use crate::diag::{Diagnostic, LineIndex};
use crate::hash;
use crate::tokenizer::ParseState;

/// Kind of a node.
#[repr(u8)]
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Kind {
    Object = 0,
    Array = 1,
    String = 2,
    Number = 3,
    True = 4,
    False = 5,
    Null = 6,
}

impl Kind {
    pub fn as_str(self) -> &'static str {
        match self {
            Kind::Object => "object",
            Kind::Array => "array",
            Kind::String => "string",
            Kind::Number => "number",
            Kind::True | Kind::False => "boolean",
            Kind::Null => "null",
        }
    }

    pub fn is_container(self) -> bool {
        matches!(self, Kind::Object | Kind::Array)
    }
}

/// Node flags.
pub mod flags {
    /// An earlier duplicate member, excluded from hashing and diffing (SPEC §7.6).
    pub const SHADOWED: u8 = 1;
    /// The raw string contains at least one `\`.
    pub const HAS_ESCAPES: u8 = 2;
    /// The member's key contains at least one `\`.
    pub const KEY_HAS_ESCAPES: u8 = 4;
    /// A member removed from comparison by an ignore rule (SPEC §8.5).
    pub const IGNORED: u8 = 8;
}

/// Marker for "no key" in [`Node::key`].
pub const NO_KEY: u32 = u32::MAX;

/// One JSON value. 48 bytes (44 used), align 8.
#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Node {
    /// 128-bit semantic hash, `[lo, hi]` (SPEC §8).
    pub hash: [u64; 2],
    /// Byte offset of the value's first byte in `src`.
    pub span_start: u32,
    /// Byte length of the value's raw text (containers: `{`…`}`).
    pub span_len: u32,
    /// Number of nodes in this subtree, including itself.
    pub subtree_len: u32,
    /// Lines this subtree takes in the pretty view (SPEC §14.2).
    pub subtree_lines: u32,
    /// Index into the key table if this node is an object member, else [`NO_KEY`].
    pub key: u32,
    /// Non-shadowed children (members or items); 0 for scalars.
    pub child_count: u32,
    pub kind: Kind,
    /// See [`flags`].
    pub flags: u8,
    _pad: [u8; 6],
}

const _: () = assert!(std::mem::size_of::<Node>() == 48);
const _: () = assert!(std::mem::align_of::<Node>() == 8);

impl Node {
    pub(crate) fn new(
        kind: Kind,
        span_start: u32,
        span_len: u32,
        hash: u128,
        key: u32,
        flags: u8,
    ) -> Node {
        Node {
            hash: hash::split(hash),
            span_start,
            span_len,
            subtree_len: 1,
            subtree_lines: 1,
            key,
            child_count: 0,
            kind,
            flags,
            _pad: [0; 6],
        }
    }

    /// The node's hash as a `u128`.
    #[inline]
    pub fn hash128(&self) -> u128 {
        hash::join(self.hash)
    }

    #[inline]
    pub fn is_shadowed(&self) -> bool {
        self.flags & flags::SHADOWED != 0
    }

    #[inline]
    pub fn is_ignored(&self) -> bool {
        self.flags & flags::IGNORED != 0
    }

    /// Byte range of the raw text in `src`.
    #[inline]
    pub fn span(&self) -> std::ops::Range<usize> {
        let start = self.span_start as usize;
        start..start + self.span_len as usize
    }
}

/// An object member's key. 16 bytes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct KeyEntry {
    /// Offset of the opening quote of the key.
    pub span_start: u32,
    /// Length including quotes.
    pub span_len: u32,
    /// Low 64 bits of the key's string hash.
    pub hash64: u64,
}

const _: () = assert!(std::mem::size_of::<KeyEntry>() == 16);

impl KeyEntry {
    /// Byte range of the key text between the quotes.
    #[inline]
    pub fn inner(&self) -> std::ops::Range<usize> {
        let start = self.span_start as usize + 1;
        start..start + self.span_len as usize - 2
    }
}

/// Lifecycle of a document.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DocStatus {
    Empty,
    Parsing,
    Ready,
    Failed,
}

/// One parsed (or in-progress) document.
#[derive(Debug)]
pub struct Document {
    pub src: Vec<u8>,
    pub nodes: Vec<Node>,
    pub keys: Vec<KeyEntry>,
    pub diagnostics: Vec<Diagnostic>,
    pub status: DocStatus,
    pub(crate) state: ParseState,
    pub(crate) lines: LineIndex,
    /// The ignore-rules version the hashes reflect; 0 means raw (SPEC §8.5).
    pub(crate) ignore_epoch: u64,
    /// Members flagged [`flags::IGNORED`], in document order.
    pub(crate) ignored: Vec<u32>,
    /// Containers whose hash differs from the raw one, in post-order.
    pub(crate) modified: Vec<u32>,
    /// The root hash without ignore rules, set when parsing succeeds.
    pub(crate) raw_root: [u64; 2],
}

impl Default for Document {
    fn default() -> Self {
        Document::new()
    }
}

impl Document {
    pub fn new() -> Document {
        Document {
            src: Vec::new(),
            nodes: Vec::new(),
            keys: Vec::new(),
            diagnostics: Vec::new(),
            status: DocStatus::Empty,
            state: ParseState::new(),
            lines: LineIndex::default(),
            ignore_epoch: 0,
            ignored: Vec::new(),
            modified: Vec::new(),
            raw_root: [0; 2],
        }
    }

    /// A new document with buffers reserved for an input of `size_hint` bytes:
    /// the source, and node and key tables for a dense document (a node per
    /// 16 bytes, a key per 16), so typical inputs never regrow them. Growing
    /// a large table copies it within one feed step, which would delay
    /// cancelling a stale parse (SPEC §20). Reservation failures are ignored
    /// here; `feed` reports them.
    pub fn with_capacity(size_hint: usize) -> Document {
        let mut doc = Document::new();
        let _ = doc.src.try_reserve_exact(size_hint);
        let _ = doc.nodes.try_reserve(size_hint / 16);
        let _ = doc.keys.try_reserve(size_hint / 16);
        doc
    }

    /// Parses a complete input in one call.
    pub fn parse(bytes: &[u8]) -> Document {
        let mut doc = Document::with_capacity(bytes.len());
        doc.feed(bytes);
        doc.finish();
        doc
    }

    /// The root node, once parsing succeeded.
    pub fn root(&self) -> Option<&Node> {
        match self.status {
            DocStatus::Ready => self.nodes.first(),
            _ => None,
        }
    }

    /// The root hash, once parsing succeeded.
    pub fn root_hash(&self) -> Option<u128> {
        self.root().map(Node::hash128)
    }

    /// The root hash without ignore rules, once parsing succeeded.
    pub fn raw_root_hash(&self) -> Option<u128> {
        self.root().map(|_| hash::join(self.raw_root))
    }

    /// The members removed by ignore rules, in document order.
    pub fn ignored_nodes(&self) -> &[u32] {
        &self.ignored
    }

    /// The first error diagnostic, if any.
    pub fn error(&self) -> Option<&Diagnostic> {
        self.diagnostics
            .iter()
            .find(|d| d.severity == crate::diag::Severity::Error)
    }

    /// Raw source text of a node.
    pub fn raw(&self, node: &Node) -> &[u8] {
        &self.src[node.span()]
    }

    /// Raw key text (between the quotes) of a key entry.
    pub fn key_raw(&self, key: &KeyEntry) -> &[u8] {
        &self.src[key.inner()]
    }

    /// Decoded (WTF-8) text of key-table entry `key`. Borrows the source when
    /// the key has no escapes.
    pub fn key_decoded(&self, key: u32) -> std::borrow::Cow<'_, [u8]> {
        let raw = self.key_raw(&self.keys[key as usize]);
        if raw.contains(&b'\\') {
            std::borrow::Cow::Owned(crate::strings::decode(raw))
        } else {
            std::borrow::Cow::Borrowed(raw)
        }
    }

    /// Children of the container at `index`, in document order, including
    /// shadowed members.
    pub fn children(&self, index: usize) -> Children<'_> {
        child_indices(&self.nodes, index)
    }

    /// The shadowed nodes (SPEC §7.6), in document order. Recorded while
    /// parsing, so this never scans the node table.
    pub fn shadowed_nodes(&self) -> Vec<u32> {
        let mut nodes = self.state.shadowed.clone();
        nodes.sort_unstable();
        nodes.dedup();
        nodes
    }

    /// Non-shadowed children of the container at `index`, in document order.
    pub fn live_children(&self, index: usize) -> impl Iterator<Item = usize> + '_ {
        self.children(index)
            .filter(|&c| !self.nodes[c].is_shadowed())
    }

    /// Children that take part in comparison: neither shadowed nor ignored
    /// (SPEC §8.5), in document order.
    pub fn compared_children(&self, index: usize) -> impl Iterator<Item = usize> + '_ {
        self.children(index)
            .filter(|&c| self.nodes[c].flags & (flags::SHADOWED | flags::IGNORED) == 0)
    }
}

/// Children of the container at `index` in `nodes` (also used while the tape
/// is still being built).
pub(crate) fn child_indices(nodes: &[Node], index: usize) -> Children<'_> {
    Children {
        nodes,
        next: index + 1,
        end: index + nodes[index].subtree_len as usize,
    }
}

/// Iterator over the node indices of a container's children.
pub struct Children<'a> {
    nodes: &'a [Node],
    next: usize,
    end: usize,
}

impl Iterator for Children<'_> {
    type Item = usize;

    fn next(&mut self) -> Option<usize> {
        if self.next >= self.end {
            return None;
        }
        let current = self.next;
        self.next += self.nodes[current].subtree_len as usize;
        Some(current)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn shadowed_nodes_match_the_flags() {
        // Duplicates found inner-first and outer-later, a key repeated three
        // times, and duplicates across chunk boundaries.
        let text =
            br#"{"a":{"x":1,"y":[{"k":1,"k":2,"k":3}],"x":2},"b":0,"a":{"z":{"q":1,"q":2}},"b":1}"#;
        for split in [1, 7, text.len()] {
            let mut doc = Document::new();
            for chunk in text.chunks(split) {
                doc.feed(chunk);
            }
            doc.finish();
            let scanned: Vec<u32> = (0..doc.nodes.len() as u32)
                .filter(|&i| doc.nodes[i as usize].is_shadowed())
                .collect();
            assert_eq!(scanned.len(), 6);
            assert_eq!(doc.shadowed_nodes(), scanned);
        }
    }

    #[test]
    fn node_is_48_bytes() {
        assert_eq!(std::mem::size_of::<Node>(), 48);
        assert_eq!(std::mem::align_of::<Node>(), 8);
        assert_eq!(std::mem::size_of::<KeyEntry>(), 16);
    }
}
