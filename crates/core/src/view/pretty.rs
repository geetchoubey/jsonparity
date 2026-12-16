//! The pretty-printer (SPEC §14.1): lines generated from the tape, never
//! from the original layout. A [`Cursor`] walks the lines of one subtree
//! from any line index using `subtree_lines` (§14.2), so a range of lines is
//! produced without formatting what comes before it.

use crate::json;
use crate::tape::{Document, Kind, NO_KEY};
use std::fmt::Write as _;

/// Display strings (and keys) longer than this many characters are cut
/// with `… (+N chars)` (SPEC §14.1).
pub const DISPLAY_CHARS: usize = 2_000;

/// [`full_text`] returns pieces of at most this many bytes.
pub const PIECE_BYTES: usize = 1 << 20;

/// [`format`] is offered for documents up to this size (SPEC §16.1).
pub const FORMAT_MAX_BYTES: usize = 5 << 20;

/// Which line of a node.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Part {
    /// The opening line of a non-empty container.
    Open,
    /// The closing line of a non-empty container.
    Close,
    /// The only line of a scalar or an empty container.
    Leaf,
}

/// One pretty line of a node, before formatting.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct LineRef {
    pub(crate) node: u32,
    pub(crate) part: Part,
    pub(crate) depth: u32,
    /// A `,` follows (non-final child in document order).
    pub(crate) comma: bool,
    /// The node or one of its ancestors is a shadowed or ignored member.
    pub(crate) muted: Muted,
}

/// Why a line is shown muted: inside a shadowed member (SPEC §7.6) or an
/// ignored one (§8.5). The outermost such member decides.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Muted {
    None,
    Shadowed,
    Ignored,
}

impl Muted {
    /// The state of `node` under an ancestor state `outer`.
    fn of(outer: Muted, node: &crate::tape::Node) -> Muted {
        match outer {
            Muted::None if node.is_shadowed() => Muted::Shadowed,
            Muted::None if node.is_ignored() => Muted::Ignored,
            _ => outer,
        }
    }
}

/// Formats `n` with `,` thousands separators.
pub(crate) fn group_digits(n: u64) -> String {
    let digits = n.to_string();
    let mut out = String::with_capacity(digits.len() + digits.len() / 3);
    for (i, c) in digits.chars().enumerate() {
        if i > 0 && (digits.len() - i).is_multiple_of(3) {
            out.push(',');
        }
        out.push(c);
    }
    out
}

/// Code points in UTF-8 `bytes`.
fn char_count(bytes: &[u8]) -> usize {
    bytes.iter().filter(|&&b| b & 0xC0 != 0x80).count()
}

/// Appends source text, cut after [`DISPLAY_CHARS`] characters with
/// `… (+N chars)` when `truncate` is set. Returns whether it was cut.
fn push_display(out: &mut String, raw: &[u8], truncate: bool) -> bool {
    if truncate && raw.len() > DISPLAY_CHARS {
        let cut = raw
            .iter()
            .enumerate()
            .filter(|&(_, &b)| b & 0xC0 != 0x80)
            .nth(DISPLAY_CHARS)
            .map(|(i, _)| i);
        if let Some(cut) = cut {
            out.push_str(&String::from_utf8_lossy(&raw[..cut]));
            let rest = char_count(&raw[cut..]) as u64;
            let _ = write!(out, "… (+{} chars)", group_digits(rest));
            return true;
        }
    }
    out.push_str(&String::from_utf8_lossy(raw));
    false
}

/// Appends `"key": ` (raw key text) when `node` is an object member.
pub(crate) fn push_key(out: &mut String, doc: &Document, node: u32, truncate: bool) {
    let n = &doc.nodes[node as usize];
    if n.key == NO_KEY {
        return;
    }
    let k = &doc.keys[n.key as usize];
    let start = k.span_start as usize;
    let _ = push_display(out, &doc.src[start..start + k.span_len as usize], truncate);
    out.push_str(": ");
}

fn brackets(kind: Kind) -> (&'static str, &'static str) {
    if kind == Kind::Object {
        ("{", "}")
    } else {
        ("[", "]")
    }
}

/// Appends the text of `line` without indentation. With `truncate`, long
/// strings and keys are cut (SPEC §14.1). Returns the node when its value
/// was cut (the page fetches the rest with [`full_text`]).
pub(crate) fn push_line(
    out: &mut String,
    doc: &Document,
    line: &LineRef,
    truncate: bool,
) -> Option<u32> {
    let n = &doc.nodes[line.node as usize];
    if line.part != Part::Close {
        push_key(out, doc, line.node, truncate);
    }
    let (open, close) = brackets(n.kind);
    let mut cut = false;
    match line.part {
        Part::Open => out.push_str(open),
        Part::Close => out.push_str(close),
        Part::Leaf if n.kind.is_container() => {
            out.push_str(open);
            out.push_str(close);
        }
        Part::Leaf => cut = push_display(out, doc.raw(n), truncate),
    }
    if line.comma && line.part != Part::Open {
        out.push(',');
    }
    cut.then_some(line.node)
}

/// Appends a folded container's line: `"key": { … 1,240 unchanged lines },`.
pub(crate) fn push_fold_line(out: &mut String, doc: &Document, node: u32, comma: bool) {
    push_key(out, doc, node, true);
    out.push_str(&fold_marker(
        doc.nodes[node as usize].kind,
        u64::from(doc.nodes[node as usize].subtree_lines),
    ));
    if comma {
        out.push(',');
    }
}

/// `{ … 1,240 unchanged lines }` (or with `[ ]`).
pub(crate) fn fold_marker(kind: Kind, lines: u64) -> String {
    let (open, close) = brackets(kind);
    let unit = if lines == 1 { "line" } else { "lines" };
    format!("{open} … {} unchanged {unit} {close}", group_digits(lines))
}

#[derive(Clone, Copy, Debug)]
struct Frame {
    node: u32,
    /// Next child to visit.
    next: u32,
    /// End of the container's subtree.
    end: u32,
    depth: u32,
    comma: bool,
    muted: Muted,
}

/// Walks the pretty lines of one subtree in order, starting anywhere.
#[derive(Debug)]
pub(crate) struct Cursor {
    stack: Vec<Frame>,
    pending: Option<LineRef>,
}

fn enter(doc: &Document, node: u32, depth: u32, comma: bool, muted: Muted) -> LineRef {
    let n = &doc.nodes[node as usize];
    let part = if n.subtree_len > 1 {
        Part::Open
    } else {
        Part::Leaf
    };
    LineRef {
        node,
        part,
        depth,
        comma,
        muted: Muted::of(muted, n),
    }
}

impl Cursor {
    /// A cursor at line `k` of the subtree at `root`, whose first line has
    /// indentation `depth` and is followed by a comma if `comma`.
    pub(crate) fn seek(doc: &Document, root: u32, depth: u32, comma: bool, k: u64) -> Cursor {
        let nodes = &doc.nodes;
        let mut stack = Vec::new();
        let mut at = enter(doc, root, depth, comma, Muted::None);
        let mut k = k;
        loop {
            let n = &nodes[at.node as usize];
            if at.part == Part::Leaf || k == 0 {
                break;
            }
            if k + 1 >= u64::from(n.subtree_lines) {
                at.part = Part::Close;
                break;
            }
            k -= 1;
            let end = at.node + n.subtree_len;
            let mut c = at.node + 1;
            while k >= u64::from(nodes[c as usize].subtree_lines) {
                k -= u64::from(nodes[c as usize].subtree_lines);
                c += nodes[c as usize].subtree_len;
            }
            let next = c + nodes[c as usize].subtree_len;
            stack.push(Frame {
                node: at.node,
                next,
                end,
                depth: at.depth,
                comma: at.comma,
                muted: at.muted,
            });
            at = enter(doc, c, at.depth + 1, next < end, at.muted);
        }
        Cursor {
            stack,
            pending: Some(at),
        }
    }

    fn advance(&mut self, doc: &Document) -> Option<LineRef> {
        let f = self.stack.last_mut()?;
        if f.next < f.end {
            let c = f.next;
            f.next += doc.nodes[c as usize].subtree_len;
            let (depth, comma, muted) = (f.depth + 1, f.next < f.end, f.muted);
            return Some(enter(doc, c, depth, comma, muted));
        }
        let f = self.stack.pop()?;
        Some(LineRef {
            node: f.node,
            part: Part::Close,
            depth: f.depth,
            comma: f.comma,
            muted: f.muted,
        })
    }

    /// The next line, or `None` past the subtree's last line.
    pub(crate) fn next_line(&mut self, doc: &Document) -> Option<LineRef> {
        let line = self.pending.take()?;
        if line.part == Part::Open {
            let n = &doc.nodes[line.node as usize];
            self.stack.push(Frame {
                node: line.node,
                next: line.node + 1,
                end: line.node + n.subtree_len,
                depth: line.depth,
                comma: line.comma,
                muted: line.muted,
            });
        }
        self.pending = self.advance(doc);
        Some(line)
    }
}

/// The whole document pretty-printed (SPEC §14.1) with 2-space indentation
/// and full (uncut) strings, one `\n` after every line. Shadowed members
/// are included, so re-parsing gives the same hash. Empty for a document
/// that isn't `Ready`. Offered for documents up to [`FORMAT_MAX_BYTES`].
pub fn format(doc: &Document) -> String {
    if doc.root().is_none() {
        return String::new();
    }
    let mut out = String::with_capacity(doc.src.len() + doc.src.len() / 2);
    let mut cursor = Cursor::seek(doc, 0, 0, false, 0);
    while let Some(line) = cursor.next_line(doc) {
        for _ in 0..line.depth {
            out.push_str("  ");
        }
        push_line(&mut out, doc, &line, false);
        out.push('\n');
    }
    out
}

/// One piece of a node's raw source text (SPEC §14.1): JSON
/// `{"text", "offset", "next", "total"}`. `offset` and `total` count bytes
/// of the raw text; the piece holds up to [`PIECE_BYTES`] bytes starting at
/// `offset` (moved forward to a character boundary) and `next` is the
/// offset of the following piece, or `null` after the last one. An unknown
/// node gives `null`.
pub fn full_text(doc: &Document, node: u32, offset: u64) -> String {
    let Some(n) = doc.nodes.get(node as usize) else {
        return "null".into();
    };
    let raw = doc.raw(n);
    let boundary = |mut i: usize| {
        while i < raw.len() && raw[i] & 0xC0 == 0x80 {
            i += 1;
        }
        i
    };
    let start = boundary(usize::try_from(offset).unwrap_or(usize::MAX).min(raw.len()));
    let mut end = start.saturating_add(PIECE_BYTES).min(raw.len());
    // Back off to a character boundary (a piece is never empty unless the
    // text is exhausted).
    while end > start && end < raw.len() && raw[end] & 0xC0 == 0x80 {
        end -= 1;
    }
    let mut out = String::with_capacity(end - start + 64);
    out.push_str("{\"text\":");
    json::push_string(&mut out, &raw[start..end]);
    let next = (end < raw.len()).then_some(end as u64);
    let _ = write!(out, ",\"offset\":{start},\"next\":");
    json::push_opt_u64(&mut out, next);
    let _ = write!(out, ",\"total\":{}}}", raw.len());
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn digits_are_grouped() {
        assert_eq!(group_digits(0), "0");
        assert_eq!(group_digits(999), "999");
        assert_eq!(group_digits(1_240), "1,240");
        assert_eq!(group_digits(12_345_678), "12,345,678");
    }

    #[test]
    fn cursor_seeks_every_line() {
        let doc = Document::parse(br#"{"a":[1,{"b":null},[]],"c":{},"d":"x"}"#);
        let all: Vec<LineRef> = {
            let mut c = Cursor::seek(&doc, 0, 0, false, 0);
            std::iter::from_fn(|| c.next_line(&doc)).collect()
        };
        assert_eq!(all.len() as u32, doc.nodes[0].subtree_lines);
        for k in 0..all.len() {
            let mut c = Cursor::seek(&doc, 0, 0, false, k as u64);
            let rest: Vec<LineRef> = std::iter::from_fn(|| c.next_line(&doc)).collect();
            assert_eq!(rest, all[k..], "seek {k}");
        }
    }

    #[test]
    fn long_strings_are_cut() {
        let long = "é".repeat(DISPLAY_CHARS + 5);
        let mut out = String::new();
        assert!(push_display(&mut out, long.as_bytes(), true));
        assert!(out.ends_with("… (+5 chars)"), "{}", &out[out.len() - 20..]);
        assert_eq!(
            out.chars().count(),
            DISPLAY_CHARS + "… (+5 chars)".chars().count()
        );
        let mut full = String::new();
        assert!(!push_display(&mut full, long.as_bytes(), false));
        assert_eq!(full, long);
    }
}
