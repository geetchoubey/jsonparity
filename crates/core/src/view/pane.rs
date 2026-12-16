//! One-pane mode (SPEC §14.7): the file card "View" shows a single
//! document's pretty lines with the same row shape, `r` always `null`.
//! Stateless: rows are formatted on request with a [`Cursor`].

use super::pretty::{self, Cursor};
use super::{LineKind, write_line};
use crate::tape::Document;

/// Rows (pretty lines) of the document; 0 unless it is `Ready`.
pub fn pane_total(doc: &Document) -> u64 {
    doc.root().map_or(0, |r| u64::from(r.subtree_lines))
}

/// JSON array of rows `[start, start + count)` of a single document:
/// `{l: Line, r: null, op: null, fold: null, open: null, badge: null}` with kind
/// `same`, or `shadowed` / `ignored` inside a shadowed or ignored member.
pub fn pane_rows_json(doc: &Document, start: u64, count: u64) -> String {
    let end = start.saturating_add(count).min(pane_total(doc));
    let mut out = String::from("[");
    if start >= end {
        out.push(']');
        return out;
    }
    let mut cursor = Cursor::seek(doc, 0, 0, false, start);
    let mut text = String::new();
    for row in start..end {
        let Some(line) = cursor.next_line(doc) else {
            break;
        };
        if row > start {
            out.push(',');
        }
        text.clear();
        let cut = pretty::push_line(&mut text, doc, &line, true);
        let kind = LineKind::muted(line.muted, LineKind::Same);
        out.push_str("{\"l\":");
        write_line(&mut out, (row as u32, line.depth), &text, kind, cut);
        out.push_str(",\"r\":null,\"op\":null,\"fold\":null,\"open\":null,\"badge\":null}");
    }
    out.push(']');
    out
}
