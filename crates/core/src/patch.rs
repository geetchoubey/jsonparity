//! JSON Patch export (RFC 6902, SPEC §13) as a resumable job over the diff
//! result.
//!
//! [`PatchJob::begin`] starts the export of a finished [`DiffJob`];
//! [`PatchJob::step`] returns the next chunk of the patch text (at most about
//! `max_bytes` bytes, never cut inside a UTF-8 character) and `""` once the
//! whole patch has been returned. Concatenating the chunks gives one JSON
//! array of patch operations. The export is independent of the UI op cap
//! (SPEC §12.3): it walks both documents again, following the diff's
//! decisions, rather than the op list.
//!
//! **Walk.** Objects re-match members by key (cheap and deterministic, the
//! same matcher as the diff) and emit removes and nested changes in A's
//! member order, then adds in B's order. Arrays use the pairing the diff
//! recorded ([`ArrayRecord`]) and are simulated per SPEC §13: removes in
//! descending A position, nested changes in ascending current position,
//! moves towards the paired items' B order, then adds in ascending B
//! position. Current positions during the move phase come from a Fenwick
//! tree over the paired items' A ranks, so an array of n items costs
//! O(n log n). Items zipped with a different kind (diff `replace`) are
//! treated as pairs whose nested change is a `replace`.
//!
//! **Work per step.** A step runs until about `max_bytes` of output is
//! queued, so its output is bounded but its work is not capped by a unit
//! budget (the `""`-when-finished contract of SPEC §17 leaves no room for an
//! empty in-progress chunk). The walk only descends into pairs whose hashes
//! differ (`enter`, `object_step` and `next_nested` all skip hash-equal
//! pairs, and common array prefixes/suffixes are never visited), so the work
//! between two ops is at most a scan over the members or middle items of the
//! containers on a differing path: the same scans the diff itself made.
//!
//! **Values** are copied from B's raw source text. A container in B with
//! shadowed duplicate keys is copied as written; JSON parsers (like
//! `JSON.parse`) keep the last occurrence, which is the effective document
//! the diff compared (SPEC §7.6, §13).

use crate::diff::object::match_members;
use crate::diff::{ArrayRecord, DiffJob, Docs, Status, same_kind, within_tolerance};
use crate::json;
use crate::tape::{Document, Kind};
use std::collections::VecDeque;

const NONE: u32 = u32::MAX;

/// Smallest chunk limit honoured, so a chunk always fits one character.
const MIN_CHUNK: usize = 4;

/// Output waiting to be returned: owned text, or a byte range of B's source.
#[derive(Debug)]
enum Part {
    Text(String),
    Raw(usize, usize),
}

impl Part {
    fn len(&self) -> usize {
        match self {
            Part::Text(s) => s.len(),
            Part::Raw(start, end) => end - start,
        }
    }
}

/// A Fenwick (binary indexed) tree of counts.
#[derive(Debug)]
struct Fenwick(Vec<u32>);

impl Fenwick {
    /// `n` slots, each holding 1.
    fn ones(n: usize) -> Fenwick {
        let mut tree = vec![0u32; n + 1];
        for i in 1..=n {
            tree[i] += 1;
            let parent = i + i.isolate_lowest_one();
            if parent <= n {
                tree[parent] += tree[i];
            }
        }
        Fenwick(tree)
    }

    /// Sum of slots `[0, i)`.
    fn prefix(&self, mut i: usize) -> u32 {
        let mut sum = 0;
        while i > 0 {
            sum += self.0[i];
            i &= i - 1;
        }
        sum
    }

    /// Clears slot `i` (which holds 1).
    fn clear(&mut self, i: usize) {
        let mut k = i + 1;
        while k < self.0.len() {
            self.0[k] -= 1;
            k += k.isolate_lowest_one();
        }
    }
}

/// An object whose members are being visited.
#[derive(Debug)]
struct ObjectFrame {
    /// Length of this object's pointer in the path buffer.
    len: usize,
    ma: Vec<u32>,
    mb: Vec<u32>,
    /// Per A member: position of the B member with the same key, or `NONE`.
    matches: Vec<u32>,
    matched: Vec<bool>,
    /// Over `ma`, then over `mb`.
    cursor: usize,
}

/// The phase of the array simulation (SPEC §13 steps 1–4).
#[derive(Debug)]
enum ArrayPhase {
    /// Next middle A index to consider is `i - 1` (descending).
    Removes {
        i: usize,
    },
    /// Next middle A index `i`; `removed` A items lie before it.
    Nested {
        i: usize,
        removed: u32,
    },
    /// Next middle B index `j`; `t` paired items are already in place.
    Moves {
        j: usize,
        t: u32,
        rank: Vec<u32>,
        unsettled: Fenwick,
    },
    Adds {
        j: usize,
    },
}

/// An array being simulated. Only the middle part (between the common prefix
/// and suffix) changes; middle position `k` is array position `p + k`.
#[derive(Debug)]
struct ArrayFrame {
    len: usize,
    /// The array's A node: the key of its [`ArrayRecord`].
    node: u32,
    p: u32,
    items_a: Vec<u32>,
    items_b: Vec<u32>,
    phase: ArrayPhase,
}

#[derive(Debug)]
enum Frame {
    Object(ObjectFrame),
    Array(ArrayFrame),
}

/// What a frame asks the driver to do next.
enum Next {
    /// Keep going (an op may have been queued).
    Continue,
    /// Descend into the pair `(a, b)` at this frame's pointer plus `seg`.
    Descend { a: u32, b: u32, seg: Vec<u8> },
    /// The frame is finished.
    Pop,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Phase {
    Running,
    Closed,
    Done,
}

/// A resumable JSON Patch export (SPEC §13).
#[derive(Debug)]
pub struct PatchJob {
    stack: Vec<Frame>,
    /// RFC 6901 pointer of the innermost frame being visited, as WTF-8
    /// with `~` escapes; frames remember their own prefix length.
    path: Vec<u8>,
    queue: VecDeque<Part>,
    queued: usize,
    ops: u64,
    phase: Phase,
}

impl Default for PatchJob {
    fn default() -> Self {
        PatchJob::new()
    }
}

/// Patch-pointer form of a decoded key (`~` → `~0`, `/` → `~1`).
fn key_segment(key: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(key.len());
    for &b in key {
        match b {
            b'~' => out.extend_from_slice(b"~0"),
            b'/' => out.extend_from_slice(b"~1"),
            _ => out.push(b),
        }
    }
    out
}

fn member_key(doc: &Document, member: u32) -> Vec<u8> {
    key_segment(&doc.key_decoded(doc.nodes[member as usize].key))
}

fn index_segment(i: u32) -> Vec<u8> {
    i.to_string().into_bytes()
}

/// Largest `cut <= end` in `bytes` that starts a UTF-8 character (or `end`).
fn char_floor(bytes: &[u8], mut cut: usize, start: usize) -> usize {
    while cut > start && cut < bytes.len() && bytes[cut] & 0xC0 == 0x80 {
        cut -= 1;
    }
    cut
}

impl PatchJob {
    pub fn new() -> PatchJob {
        PatchJob {
            stack: Vec::new(),
            path: Vec::new(),
            queue: VecDeque::new(),
            queued: 0,
            ops: 0,
            phase: Phase::Done,
        }
    }

    /// Starts (or restarts) the export of `diff`, which must have run to
    /// completion over `a` and `b`. An unfinished diff or a document that
    /// isn't ready exports an empty patch.
    pub fn begin(&mut self, diff: &DiffJob, a: &Document, b: &Document) {
        *self = PatchJob::new();
        self.phase = Phase::Running;
        self.push_text("[".into());
        let ready = a.root().is_some() && b.root().is_some();
        if ready && diff.status() == Status::Done && !diff.summary().identical {
            self.enter(diff, Docs { a, b }, 0, 0);
        }
    }

    /// Whether every chunk has been returned.
    pub fn is_done(&self) -> bool {
        self.phase == Phase::Done
    }

    /// Patch operations generated so far.
    pub fn op_count(&self) -> u64 {
        self.ops
    }

    /// The next chunk of patch text, about `max_bytes` long (it can be
    /// shorter, and is never cut inside a character), or `""` when the patch
    /// is complete. Pass the same diff and documents as to `begin`.
    pub fn step(&mut self, diff: &DiffJob, a: &Document, b: &Document, max_bytes: u32) -> String {
        let limit = (max_bytes as usize).max(MIN_CHUNK);
        let docs = Docs { a, b };
        while self.queued < limit && self.phase == Phase::Running {
            self.advance(diff, docs);
        }
        let chunk = self.drain(&b.src, limit);
        if self.queue.is_empty() && self.phase == Phase::Closed {
            self.phase = Phase::Done;
        }
        // Text parts are UTF-8 and raw parts are slices of a ready document
        // (valid UTF-8, RFC 8259) cut at character boundaries.
        String::from_utf8(chunk).unwrap_or_else(|e| String::from_utf8_lossy(e.as_bytes()).into())
    }

    // ----- output -------------------------------------------------------------------

    fn push_text(&mut self, s: String) {
        self.queued += s.len();
        self.queue.push_back(Part::Text(s));
    }

    fn push_raw(&mut self, doc: &Document, node: u32) {
        let span = doc.nodes[node as usize].span();
        self.queued += span.len();
        self.queue.push_back(Part::Raw(span.start, span.end));
    }

    /// Takes up to `limit` bytes from the queue.
    fn drain(&mut self, src: &[u8], limit: usize) -> Vec<u8> {
        let mut out = Vec::with_capacity(limit.min(self.queued));
        while let Some(part) = self.queue.pop_front() {
            let room = limit - out.len();
            if part.len() <= room {
                self.queued -= part.len();
                Self::append(&mut out, src, &part, part.len());
                continue;
            }
            let rest = self.split_front(&mut out, src, part, room);
            self.queue.push_front(rest);
            break;
        }
        out
    }

    fn append(out: &mut Vec<u8>, src: &[u8], part: &Part, n: usize) {
        match part {
            Part::Text(s) => out.extend_from_slice(&s.as_bytes()[..n]),
            Part::Raw(start, _) => out.extend_from_slice(&src[*start..*start + n]),
        }
    }

    /// Moves the first `room` bytes of `part` (rounded down to a character
    /// boundary) into `out`; returns what is left of it.
    fn split_front(&mut self, out: &mut Vec<u8>, src: &[u8], part: Part, room: usize) -> Part {
        match part {
            Part::Text(s) => {
                let mut cut = room;
                while !s.is_char_boundary(cut) {
                    cut -= 1;
                }
                out.extend_from_slice(&s.as_bytes()[..cut]);
                self.queued -= cut;
                Part::Text(s[cut..].to_string())
            }
            Part::Raw(start, end) => {
                let cut = char_floor(src, start + room, start);
                out.extend_from_slice(&src[start..cut]);
                self.queued -= cut - start;
                Part::Raw(cut, end)
            }
        }
    }

    /// Queues the opening of one patch op: separator, `op`, optional `from`
    /// and `path` (the current pointer plus `seg`).
    fn op_head(&mut self, op: &str, from: Option<&[u8]>, len: usize, seg: Option<&[u8]>) {
        let mut s = String::from(if self.ops == 0 { "\n" } else { ",\n" });
        self.ops += 1;
        s.push_str("{\"op\":\"");
        s.push_str(op);
        s.push('"');
        if let Some(from) = from {
            s.push_str(",\"from\":");
            json::push_string(&mut s, from);
        }
        s.push_str(",\"path\":\"");
        json::escape_into(&mut s, &self.path[..len]);
        if let Some(seg) = seg {
            s.push('/');
            json::escape_into(&mut s, seg);
        }
        s.push('"');
        self.push_text(s);
    }

    fn emit_remove(&mut self, len: usize, seg: &[u8]) {
        self.op_head("remove", None, len, Some(seg));
        self.push_text("}".into());
    }

    /// `add` or `replace` with B node `node`'s raw text as the value.
    fn emit_value(&mut self, op: &str, len: usize, seg: Option<&[u8]>, b: &Document, node: u32) {
        self.op_head(op, None, len, seg);
        self.push_text(",\"value\":".into());
        self.push_raw(b, node);
        self.push_text("}".into());
    }

    fn emit_move(&mut self, len: usize, from: u32, to: u32) {
        let mut pointer = self.path[..len].to_vec();
        pointer.push(b'/');
        pointer.extend_from_slice(&index_segment(from));
        self.op_head("move", Some(&pointer), len, Some(&index_segment(to)));
        self.push_text("}".into());
    }

    // ----- walk ---------------------------------------------------------------------

    fn advance(&mut self, diff: &DiffJob, d: Docs<'_>) {
        let Some(top) = self.stack.last_mut() else {
            let close = if self.ops == 0 { "]" } else { "\n]" };
            self.push_text(close.into());
            self.phase = Phase::Closed;
            return;
        };
        let (next, len) = match top {
            Frame::Object(f) => {
                let len = f.len;
                (self.object_step(d, len), len)
            }
            Frame::Array(f) => {
                let len = f.len;
                (self.array_step(diff, d, len), len)
            }
        };
        match next {
            Next::Continue => {}
            Next::Pop => {
                self.stack.pop();
            }
            Next::Descend { a, b, seg } => {
                self.path.truncate(len);
                self.path.push(b'/');
                self.path.extend_from_slice(&seg);
                self.enter(diff, d, a, b);
            }
        }
    }

    /// Visits the pair `(a, b)` at the current pointer (SPEC §10.3).
    fn enter(&mut self, diff: &DiffJob, d: Docs<'_>, a: u32, b: u32) {
        let (x, y) = (&d.a.nodes[a as usize], &d.b.nodes[b as usize]);
        if x.hash == y.hash {
            return;
        }
        let len = self.path.len();
        if !same_kind(x.kind, y.kind) {
            self.emit_value("replace", len, None, d.b, b);
            return;
        }
        match x.kind {
            Kind::Object => self.push_object(d, a, b, len),
            Kind::Array => self.push_array(diff, d, a, b, len),
            Kind::Number if numbers_equivalent(diff, d, a, b) => {}
            _ => self.emit_value("replace", len, None, d.b, b),
        }
    }

    fn push_object(&mut self, d: Docs<'_>, a: u32, b: u32, len: usize) {
        let ma: Vec<u32> =
            d.a.compared_children(a as usize)
                .map(|c| c as u32)
                .collect();
        let mb: Vec<u32> =
            d.b.compared_children(b as usize)
                .map(|c| c as u32)
                .collect();
        let matches = match_members(d, &ma, &mb);
        let mut matched = vec![false; mb.len()];
        for &pos in matches.iter().filter(|&&pos| pos != NONE) {
            matched[pos as usize] = true;
        }
        self.stack.push(Frame::Object(ObjectFrame {
            len,
            ma,
            mb,
            matches,
            matched,
            cursor: 0,
        }));
    }

    fn push_array(&mut self, diff: &DiffJob, d: Docs<'_>, a: u32, b: u32, len: usize) {
        let Some(rec) = diff.array_record(a) else {
            // Not visited by the diff (cannot happen after a finished diff):
            // replacing the whole array is still correct.
            self.emit_value("replace", len, None, d.b, b);
            return;
        };
        let p = rec.p as usize;
        let take = |doc: &Document, node: u32, n: usize| -> Vec<u32> {
            doc.children(node as usize)
                .skip(p)
                .take(n)
                .map(|c| c as u32)
                .collect()
        };
        let items_a = take(d.a, a, rec.pair_a.len());
        let items_b = take(d.b, b, rec.pair_b.len());
        self.stack.push(Frame::Array(ArrayFrame {
            len,
            node: a,
            p: rec.p,
            phase: ArrayPhase::Removes { i: items_a.len() },
            items_a,
            items_b,
        }));
    }

    fn object_step(&mut self, d: Docs<'_>, len: usize) -> Next {
        let Some(Frame::Object(f)) = self.stack.last_mut() else {
            return Next::Pop;
        };
        let k = f.cursor;
        f.cursor += 1;
        if let Some(&am) = f.ma.get(k) {
            let pos = f.matches[k];
            if pos == NONE {
                self.emit_remove(len, &member_key(d.a, am));
                return Next::Continue;
            }
            let bm = f.mb[pos as usize];
            if d.a.nodes[am as usize].hash == d.b.nodes[bm as usize].hash {
                return Next::Continue;
            }
            let seg = member_key(d.a, am);
            return Next::Descend { a: am, b: bm, seg };
        }
        let j = k - f.ma.len();
        let Some(&bm) = f.mb.get(j) else {
            return Next::Pop;
        };
        if !f.matched[j] {
            self.emit_value("add", len, Some(&member_key(d.b, bm)), d.b, bm);
        }
        Next::Continue
    }

    fn array_step(&mut self, diff: &DiffJob, d: Docs<'_>, len: usize) -> Next {
        let Some(Frame::Array(f)) = self.stack.last_mut() else {
            return Next::Pop;
        };
        let Some(rec) = diff.array_record(f.node) else {
            return Next::Pop;
        };
        let p = f.p;
        let (next, emit) = array_action(f, rec, d);
        match emit {
            Emit::Nothing => {}
            Emit::Remove(k) => self.emit_remove(len, &index_segment(p + k)),
            Emit::Add(k, node) => {
                self.emit_value("add", len, Some(&index_segment(p + k)), d.b, node);
            }
            Emit::Move(from, to) => self.emit_move(len, p + from, p + to),
        }
        next
    }
}

/// An op an array frame asks for, in middle positions.
enum Emit {
    Nothing,
    Remove(u32),
    /// Middle B position and B node.
    Add(u32, u32),
    Move(u32, u32),
}

/// One step of the array simulation (SPEC §13 steps 1–4).
fn array_action(f: &mut ArrayFrame, rec: &ArrayRecord, d: Docs<'_>) -> (Next, Emit) {
    match &mut f.phase {
        ArrayPhase::Removes { i } => match next_removed(rec, i) {
            Some(k) => (Next::Continue, Emit::Remove(k)),
            None => {
                f.phase = ArrayPhase::Nested { i: 0, removed: 0 };
                (Next::Continue, Emit::Nothing)
            }
        },
        ArrayPhase::Nested { i, removed } => {
            match next_nested((&f.items_a, &f.items_b), rec, d, i, removed) {
                Some((a, b, current)) => {
                    let seg = index_segment(f.p + current);
                    (Next::Descend { a, b, seg }, Emit::Nothing)
                }
                None => {
                    f.phase = moves_phase(rec);
                    (Next::Continue, Emit::Nothing)
                }
            }
        }
        ArrayPhase::Moves {
            j,
            t,
            rank,
            unsettled,
        } => {
            let Some(k) = next_paired(rec, j) else {
                f.phase = ArrayPhase::Adds { j: 0 };
                return (Next::Continue, Emit::Nothing);
            };
            let r = rank[rec.pair_b[k as usize] as usize] as usize;
            // Unsettled items keep their relative A order after the
            // settled ones.
            let current = *t + unsettled.prefix(r);
            let target = *t;
            unsettled.clear(r);
            *t += 1;
            let emit = if current == target {
                Emit::Nothing
            } else {
                Emit::Move(current, target)
            };
            (Next::Continue, emit)
        }
        ArrayPhase::Adds { j } => match next_added(rec, j) {
            Some(k) => (Next::Continue, Emit::Add(k, f.items_b[k as usize])),
            None => (Next::Pop, Emit::Nothing),
        },
    }
}

/// Step 3 setup: A ranks of the paired items (in A order) and a tree marking
/// all of them unsettled.
fn moves_phase(rec: &ArrayRecord) -> ArrayPhase {
    let mut rank = vec![NONE; rec.pair_a.len()];
    let mut n = 0u32;
    for (i, &j) in rec.pair_a.iter().enumerate() {
        if j != NONE {
            rank[i] = n;
            n += 1;
        }
    }
    ArrayPhase::Moves {
        j: 0,
        t: 0,
        rank,
        unsettled: Fenwick::ones(n as usize),
    }
}

/// The next pair at or after middle A index `*i` whose items differ, as
/// `(A node, B node, current position)`; moves the cursor past it.
fn next_nested(
    (items_a, items_b): (&[u32], &[u32]),
    rec: &ArrayRecord,
    d: Docs<'_>,
    i: &mut usize,
    removed: &mut u32,
) -> Option<(u32, u32, u32)> {
    while *i < rec.pair_a.len() {
        let k = *i;
        *i += 1;
        let j = rec.pair_a[k];
        if j == NONE {
            *removed += 1;
            continue;
        }
        let (a, b) = (items_a[k], items_b[j as usize]);
        if d.a.nodes[a as usize].hash != d.b.nodes[b as usize].hash {
            return Some((a, b, k as u32 - *removed));
        }
    }
    None
}

/// Whether two paired numbers are within tolerance (SPEC §10.6): no op.
fn numbers_equivalent(diff: &DiffJob, d: Docs<'_>, a: u32, b: u32) -> bool {
    let Some(tol) = diff.options().number_tolerance else {
        return false;
    };
    let ra = d.a.raw(&d.a.nodes[a as usize]);
    let rb = d.b.raw(&d.b.nodes[b as usize]);
    within_tolerance(tol, ra, rb) == Some(true)
}

/// The next removed middle A index below `*i`, moving the cursor past it.
fn next_removed(rec: &ArrayRecord, i: &mut usize) -> Option<u32> {
    while *i > 0 {
        *i -= 1;
        if rec.pair_a[*i] == NONE {
            return Some(*i as u32);
        }
    }
    None
}

/// The next added middle B index at or after `*j`, moving the cursor past it.
fn next_added(rec: &ArrayRecord, j: &mut usize) -> Option<u32> {
    while *j < rec.pair_b.len() {
        let k = *j;
        *j += 1;
        if rec.pair_b[k] == NONE {
            return Some(k as u32);
        }
    }
    None
}

/// The next paired middle B index at or after `*j`, moving the cursor past it.
fn next_paired(rec: &ArrayRecord, j: &mut usize) -> Option<u32> {
    while *j < rec.pair_b.len() {
        let k = *j;
        *j += 1;
        if rec.pair_b[k] != NONE {
            return Some(k as u32);
        }
    }
    None
}

/// Exports the whole patch of a finished diff in one string.
pub fn patch(diff: &DiffJob, a: &Document, b: &Document) -> String {
    let mut job = PatchJob::new();
    job.begin(diff, a, b);
    let mut out = String::new();
    loop {
        let chunk = job.step(diff, a, b, 1 << 20);
        if chunk.is_empty() {
            return out;
        }
        out.push_str(&chunk);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fenwick_counts_unsettled_slots() {
        let mut f = Fenwick::ones(10);
        assert_eq!(f.prefix(10), 10);
        f.clear(3);
        f.clear(0);
        assert_eq!(f.prefix(3), 2);
        assert_eq!(f.prefix(4), 2);
        assert_eq!(f.prefix(10), 8);
        assert_eq!(Fenwick::ones(0).prefix(0), 0);
    }

    #[test]
    fn char_floor_backs_up_to_a_boundary() {
        let s = "aé".as_bytes();
        assert_eq!(char_floor(s, 2, 0), 1);
        assert_eq!(char_floor(s, 3, 0), 3);
        assert_eq!(key_segment(b"a/~b"), b"a~1~0b");
    }
}
