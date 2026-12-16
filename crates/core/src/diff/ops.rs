//! Ops (SPEC §12): kinds, the compact in-memory form and the JSON wire form.

use crate::diag;
use crate::json;
use crate::path::PathArena;
use crate::tape::Document;
use std::fmt::Write as _;

/// The UI receives at most this many ops (SPEC §12.3). The engine keeps all
/// of them (patch export and the row model need the full list).
pub const UI_OP_LIMIT: usize = 100_000;

/// Previews are cut to this many characters (SPEC §12.2).
pub const PREVIEW_CHARS: usize = 200;

/// Op kinds (SPEC §12.1).
#[repr(u8)]
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum OpKind {
    Add = 0,
    Remove = 1,
    Change = 2,
    Replace = 3,
    Move = 4,
}

impl OpKind {
    pub const ALL: [OpKind; 5] = [
        OpKind::Add,
        OpKind::Remove,
        OpKind::Change,
        OpKind::Replace,
        OpKind::Move,
    ];

    pub fn as_str(self) -> &'static str {
        match self {
            OpKind::Add => "add",
            OpKind::Remove => "remove",
            OpKind::Change => "change",
            OpKind::Replace => "replace",
            OpKind::Move => "move",
        }
    }
}

/// One side of an op: the node in that side's tape and its path id in that
/// side's arena.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct OpSide {
    pub node: u32,
    pub path: u32,
}

/// One reported difference. `a` is absent for `add`, `b` for `remove`;
/// `from`/`to` are set for `move` only.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Op {
    pub kind: OpKind,
    pub a: Option<OpSide>,
    pub b: Option<OpSide>,
    pub from: Option<u32>,
    pub to: Option<u32>,
}

/// Op counts per kind.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Counts(pub [u64; 5]);

impl Counts {
    pub fn get(&self, kind: OpKind) -> u64 {
        self.0[kind as usize]
    }

    pub fn total(&self) -> u64 {
        self.0.iter().sum()
    }

    pub(crate) fn bump(&mut self, kind: OpKind) {
        self.0[kind as usize] += 1;
    }
}

/// Both documents and both path arenas, as needed to serialize ops.
pub(crate) struct Sides<'a> {
    pub a: &'a Document,
    pub b: &'a Document,
    pub paths_a: &'a PathArena,
    pub paths_b: &'a PathArena,
}

fn write_side(
    out: &mut String,
    side: Option<OpSide>,
    doc: &Document,
    arena: &PathArena,
    row: Option<u64>,
) {
    let Some(side) = side else {
        out.push_str("null");
        return;
    };
    out.push_str("{\"ptr\":");
    json::push_string(out, &arena.pointer(side.path, doc));
    out.push_str(",\"path\":");
    json::push_string(out, &arena.display(side.path, doc));
    let _ = write!(out, ",\"node\":{},\"row\":", side.node);
    json::push_opt_u64(out, row);
    out.push('}');
}

fn kind_name(side: Option<OpSide>, doc: &Document) -> Option<&'static [u8]> {
    side.map(|s| doc.nodes[s.node as usize].kind.as_str().as_bytes())
}

fn preview(side: Option<OpSide>, doc: &Document) -> Option<Vec<u8>> {
    side.map(|s| {
        let raw = doc.raw(&doc.nodes[s.node as usize]);
        // A character takes at most 4 bytes, so the first `PREVIEW_CHARS + 1`
        // characters lie within this prefix; a character cut at its end is
        // never shown. This keeps previews of huge containers O(1).
        let head = &raw[..raw.len().min((PREVIEW_CHARS + 1) * 4)];
        diag::truncate_display(head, PREVIEW_CHARS).into_bytes()
    })
}

fn size(side: Option<OpSide>, doc: &Document) -> Option<u64> {
    side.map(|s| u64::from(doc.nodes[s.node as usize].subtree_len))
}

/// Appends op number `i` in the wire format (SPEC §12.2), with its results
/// view `row` (the same on both sides) when known.
pub(crate) fn write_op(out: &mut String, i: usize, op: &Op, s: &Sides<'_>, row: Option<u64>) {
    let _ = write!(out, "{{\"i\":{i},\"kind\":\"{}\",\"a\":", op.kind.as_str());
    write_side(out, op.a, s.a, s.paths_a, row);
    out.push_str(",\"b\":");
    write_side(out, op.b, s.b, s.paths_b, row);
    out.push_str(",\"from\":");
    json::push_opt_u64(out, op.from.map(u64::from));
    out.push_str(",\"to\":");
    json::push_opt_u64(out, op.to.map(u64::from));
    out.push_str(",\"kindA\":");
    json::push_opt_string(out, kind_name(op.a, s.a));
    out.push_str(",\"kindB\":");
    json::push_opt_string(out, kind_name(op.b, s.b));
    out.push_str(",\"preview\":{\"a\":");
    json::push_opt_string(out, preview(op.a, s.a).as_deref());
    out.push_str(",\"b\":");
    json::push_opt_string(out, preview(op.b, s.b).as_deref());
    out.push_str("},\"size\":{\"a\":");
    json::push_opt_u64(out, size(op.a, s.a));
    out.push_str(",\"b\":");
    json::push_opt_u64(out, size(op.b, s.b));
    out.push_str("}}");
}
