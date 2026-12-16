//! The semantic diff (SPEC §10) as a resumable job.
//!
//! [`DiffJob::begin`] handles the roots (§10.2) and seeds an explicit work
//! stack; [`DiffJob::step`] processes up to `budget` units and returns
//! [`Status::Running`] or [`Status::Done`]. The job holds no borrows: the
//! caller passes the same two documents to every call.
//!
//! **Op order.** Each container is processed in one unit of work that lays
//! out its entries (ops and child pairs to descend into) in row order
//! (SPEC §14.4): objects in A's member order followed by B-only members in
//! B order; arrays in B's item order, with a removed item placed right after
//! the nearest earlier paired A item (or first), and a move reported at its B
//! position before the item's nested ops. The entries are pushed onto the
//! stack in reverse, so popping yields a depth-first walk in row order and
//! ops are appended in the order the results view shows them. The `row`
//! numbers themselves are assigned by the row model ([`crate::view`]).
//!
//! **Units.** A pair comparison, an emitted op, a member visited or a map
//! insertion/lookup is one unit; Myers counts one unit per 64 snake steps.
//! Myers matching of an array's middle part is resumable and spreads over
//! as many calls as its budget needs. Everything else about a container
//! (member matching, the patience fallback, hash moves, zip pairing, move
//! detection and laying out its entries) runs in one go, so one call may
//! overshoot `budget` by the linear (or, for patience and the LIS,
//! O(N log N)) cost of the last container.

mod array;
mod hasher;
mod keyed;
mod lis;
mod matching;
pub(crate) mod object;
pub(crate) mod ops;

pub(crate) use array::removal_anchors;
pub use hasher::{FixedHasher, FixedMap, fixed_map};
pub use matching::MYERS_BUDGET;
pub use ops::{Counts, Op, OpKind, OpSide, PREVIEW_CHARS, UI_OP_LIMIT};

use crate::diag::{Code, Diagnostic, LineIndex, Position};
use crate::json;
use crate::options::{DiffOptions, Tolerance};
use crate::path::{PathArena, ROOT_PATH, Segment};
use crate::tape::{Document, Kind, Node};
use std::fmt::Write as _;

/// Budget the worker passes to each [`DiffJob::step`] call (SPEC §10.1).
pub const STEP_BUDGET: u32 = 50_000;

/// Result of a [`DiffJob::step`] call.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Status {
    Running,
    Done,
}

/// Which document a warning points into.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Side {
    A,
    B,
}

/// A warning raised while diffing (W004, W005, W000). At most
/// [`MAX_WARNINGS`] are kept per side; the next one becomes W000.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DiffWarning {
    pub side: Side,
    pub diagnostic: Diagnostic,
}

/// Warnings kept per side (SPEC §18).
pub const MAX_WARNINGS: usize = 100;

/// W004 lists at most this many positions.
const W004_POSITIONS: usize = 10;

/// Counters describing the work done.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct DiffStats {
    pub units: u64,
    pub myers_steps: u64,
    /// Arrays whose Myers budget ran out (patience matching used).
    pub patience_fallbacks: u64,
}

/// Final figures of a diff.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Summary {
    pub counts: Counts,
    /// More ops than the UI receives (SPEC §12.3).
    pub truncated: bool,
    /// Root hashes are equal (SPEC §9).
    pub identical: bool,
    /// Root hashes differ but there are no ops (tolerance).
    pub equivalent: bool,
}

#[derive(Clone, Copy, Debug)]
enum Work {
    Pair { a: u32, b: u32, pa: u32, pb: u32 },
    Emit(Op),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Phase {
    Idle,
    Running,
    Done,
}

/// Both documents of a diff.
#[derive(Clone, Copy)]
pub(crate) struct Docs<'d> {
    pub(crate) a: &'d Document,
    pub(crate) b: &'d Document,
}

/// The pairing of one differing array, kept for patch export (SPEC §13).
/// Indices are relative to the middle part: item `k` of the middle is item
/// `p + k` of the array. The common prefix and suffix outside it are exact,
/// in-place pairs. Zipped items of different kinds (reported as `replace`)
/// are linked here like pairs.
#[derive(Debug)]
pub(crate) struct ArrayRecord {
    /// Length of the common prefix (0 with a key rule).
    pub(crate) p: u32,
    /// Middle B index paired with each middle A item, or `u32::MAX`.
    pub(crate) pair_a: Vec<u32>,
    /// Middle A index paired with each middle B item, or `u32::MAX`.
    pub(crate) pair_b: Vec<u32>,
}

/// A resumable diff (SPEC §10.1).
#[derive(Debug)]
pub struct DiffJob {
    options: DiffOptions,
    /// Key rules compiled once per options change (SPEC §11.2).
    rules: Vec<keyed::CompiledRule>,
    stack: Vec<Work>,
    entries: Vec<Work>,
    paths_a: PathArena,
    paths_b: PathArena,
    ops: Vec<Op>,
    counts: Counts,
    warnings: Vec<DiffWarning>,
    /// Warnings raised per side (A, B), suppressed ones included.
    warned: [usize; 2],
    w005: bool,
    stats: DiffStats,
    phase: Phase,
    identical: bool,
    /// Ignored members of A and B when the diff began (SPEC §8.5).
    ignored: [usize; 2],
    members_a: Vec<u32>,
    members_b: Vec<u32>,
    matched: Vec<bool>,
    /// An array being matched across `step` calls; the stack is not popped
    /// until it is laid out.
    pending: Option<Box<array::ArrayTask>>,
    /// A huge array pair whose items are being collected across `step`
    /// calls (before `pending`); the stack is not popped meanwhile.
    gathering: Option<Box<array::Gather>>,
    /// Pairing of every differing array visited, by A node (patch export).
    arrays: FixedMap<u32, ArrayRecord>,
}

/// `true`/`false` are one kind ("boolean") for the diff (SPEC §10.3).
pub(crate) fn same_kind(x: Kind, y: Kind) -> bool {
    x.as_str() == y.as_str()
}

fn side(node: usize, path: u32) -> Option<OpSide> {
    Some(OpSide {
        node: node as u32,
        path,
    })
}

/// Whether two numbers are within tolerance; `None` if either is out of
/// `f64` range (SPEC §10.6).
pub(crate) fn within_tolerance(tol: Tolerance, ra: &[u8], rb: &[u8]) -> Option<bool> {
    let parse = |r: &[u8]| -> Option<f64> {
        let v: f64 = std::str::from_utf8(r).ok()?.parse().ok()?;
        v.is_finite().then_some(v)
    };
    let (x, y) = (parse(ra)?, parse(rb)?);
    let diff = (x - y).abs();
    Some(match tol {
        Tolerance::Abs(eps) => diff <= eps,
        Tolerance::Rel(eps) => diff <= eps * x.abs().max(y.abs()),
    })
}

impl DiffJob {
    pub fn new(options: DiffOptions) -> DiffJob {
        let rules = keyed::compile(&options.array_keys);
        DiffJob::with_rules(options, rules)
    }

    fn with_rules(options: DiffOptions, rules: Vec<keyed::CompiledRule>) -> DiffJob {
        DiffJob {
            options,
            rules,
            stack: Vec::new(),
            entries: Vec::new(),
            paths_a: PathArena::new(),
            paths_b: PathArena::new(),
            ops: Vec::new(),
            counts: Counts::default(),
            warnings: Vec::new(),
            warned: [0; 2],
            w005: false,
            stats: DiffStats::default(),
            phase: Phase::Idle,
            identical: false,
            ignored: [0; 2],
            members_a: Vec::new(),
            members_b: Vec::new(),
            matched: Vec::new(),
            pending: None,
            gathering: None,
            arrays: FixedMap::default(),
        }
    }

    pub fn options(&self) -> &DiffOptions {
        &self.options
    }

    /// Starts (or restarts) the diff of `a` and `b` (SPEC §10.2). Both must
    /// be `Ready`; otherwise the job is done with no ops.
    pub fn begin(&mut self, a: &Document, b: &Document) {
        let options = std::mem::take(&mut self.options);
        let rules = std::mem::take(&mut self.rules);
        *self = DiffJob::with_rules(options, rules);
        self.phase = Phase::Done;
        self.ignored = [a.ignored_nodes().len(), b.ignored_nodes().len()];
        let (Some(ra), Some(rb)) = (a.root(), b.root()) else {
            return;
        };
        if ra.hash == rb.hash {
            self.identical = true;
            return;
        }
        if !same_kind(ra.kind, rb.kind) {
            self.emit_pair_op(OpKind::Replace, 0, 0, ROOT_PATH, ROOT_PATH);
            return;
        }
        self.phase = Phase::Running;
        self.stack.push(Work::Pair {
            a: 0,
            b: 0,
            pa: ROOT_PATH,
            pb: ROOT_PATH,
        });
    }

    /// Processes up to `budget` units of work.
    pub fn step(&mut self, a: &Document, b: &Document, budget: u32) -> Status {
        let docs = Docs { a, b };
        let mut used = 0u64;
        while self.phase == Phase::Running && used < u64::from(budget) {
            if self.gathering.is_some() {
                used += self.advance_gather(docs, u64::from(budget) - used);
                continue;
            }
            if self.pending.is_some() {
                used += self.advance_array(docs, u64::from(budget) - used);
                continue;
            }
            used += match self.stack.pop() {
                Some(Work::Emit(op)) => {
                    self.emit(op);
                    1
                }
                Some(Work::Pair { a, b, pa, pb }) => {
                    self.pair(docs, a as usize, b as usize, pa, pb)
                }
                None => {
                    self.phase = Phase::Done;
                    0
                }
            };
        }
        if self.stack.is_empty() && self.pending.is_none() && self.gathering.is_none() {
            self.phase = Phase::Done;
        }
        self.stats.units += used;
        self.status()
    }

    /// Runs to completion.
    pub fn run(&mut self, a: &Document, b: &Document) {
        while self.step(a, b, STEP_BUDGET) == Status::Running {}
    }

    pub fn status(&self) -> Status {
        match self.phase {
            Phase::Running => Status::Running,
            Phase::Idle | Phase::Done => Status::Done,
        }
    }

    /// All ops, in row order (not capped).
    pub fn ops(&self) -> &[Op] {
        &self.ops
    }

    pub fn counts(&self) -> Counts {
        self.counts
    }

    pub fn warnings(&self) -> &[DiffWarning] {
        &self.warnings
    }

    pub fn stats(&self) -> DiffStats {
        self.stats
    }

    pub fn paths_a(&self) -> &PathArena {
        &self.paths_a
    }

    pub fn paths_b(&self) -> &PathArena {
        &self.paths_b
    }

    /// The pairing of the differing array at A node `node`, once laid out.
    pub(crate) fn array_record(&self, node: u32) -> Option<&ArrayRecord> {
        self.arrays.get(&node)
    }

    pub fn summary(&self) -> Summary {
        let total = self.counts.total();
        Summary {
            counts: self.counts,
            truncated: total > UI_OP_LIMIT as u64,
            identical: self.identical,
            equivalent: !self.identical && self.phase == Phase::Done && total == 0,
        }
    }

    /// Ignored members of A and B in the diffed documents.
    pub fn ignored(&self) -> [usize; 2] {
        self.ignored
    }

    /// Summary JSON: `{counts, total, truncated, totalRows, identical,
    /// equivalent, warnings, ignored, stats}` with `totalRows: null` (the row model's
    /// [`crate::view::View::summary_json`] fills it).
    pub fn summary_json(&self) -> String {
        self.summary_json_with_rows(None)
    }

    /// [`DiffJob::summary_json`] with `totalRows` set.
    pub fn summary_json_with_rows(&self, total_rows: Option<u64>) -> String {
        let s = self.summary();
        let mut out = String::from("{\"counts\":{");
        for (k, kind) in OpKind::ALL.iter().enumerate() {
            let sep = if k == 0 { "" } else { "," };
            let _ = write!(out, "{sep}\"{}\":{}", kind.as_str(), s.counts.get(*kind));
        }
        let _ = write!(
            out,
            "}},\"total\":{},\"truncated\":{},\"totalRows\":",
            s.counts.total(),
            s.truncated,
        );
        json::push_opt_u64(&mut out, total_rows);
        let _ = write!(
            out,
            ",\"identical\":{},\"equivalent\":{},\"warnings\":[",
            s.identical, s.equivalent
        );
        for (k, w) in self.warnings.iter().enumerate() {
            if k > 0 {
                out.push(',');
            }
            write_warning(&mut out, w);
        }
        let st = self.stats;
        let _ = write!(
            out,
            "],\"ignored\":{{\"A\":{},\"B\":{}}},\"stats\":{{\"units\":{},\"myersSteps\":{},\"patienceFallbacks\":{}}}}}",
            self.ignored[0], self.ignored[1], st.units, st.myers_steps, st.patience_fallbacks
        );
        out
    }

    /// JSON array of ops `[start, start + count)` (SPEC §12.2), limited to
    /// the first [`UI_OP_LIMIT`] ops, with `row: null` (the row model's
    /// [`crate::view::View::ops_json`] fills it).
    pub fn ops_json(&self, a: &Document, b: &Document, start: usize, count: usize) -> String {
        let end = start
            .saturating_add(count)
            .min(self.ops.len())
            .min(UI_OP_LIMIT);
        let sides = ops::Sides {
            a,
            b,
            paths_a: &self.paths_a,
            paths_b: &self.paths_b,
        };
        let mut out = String::from("[");
        for i in start.min(end)..end {
            if i > start {
                out.push(',');
            }
            ops::write_op(&mut out, i, &self.ops[i], &sides, None);
        }
        out.push(']');
        out
    }

    // ----- work -------------------------------------------------------------------------

    fn emit(&mut self, op: Op) {
        self.counts.bump(op.kind);
        self.ops.push(op);
    }

    fn emit_pair_op(&mut self, kind: OpKind, a: usize, b: usize, pa: u32, pb: u32) {
        self.emit(Op {
            kind,
            a: side(a, pa),
            b: side(b, pb),
            from: None,
            to: None,
        });
    }

    /// Pushes the laid-out entries so that they pop in row order.
    fn flush_entries(&mut self) {
        self.stack.extend(self.entries.drain(..).rev());
    }

    /// One pair popped from the stack (SPEC §10.3). Returns the units used.
    fn pair(&mut self, d: Docs<'_>, a: usize, b: usize, pa: u32, pb: u32) -> u64 {
        let (x, y): (&Node, &Node) = (&d.a.nodes[a], &d.b.nodes[b]);
        if x.hash == y.hash {
            return 1;
        }
        if !same_kind(x.kind, y.kind) {
            self.emit_pair_op(OpKind::Replace, a, b, pa, pb);
            return 1;
        }
        match x.kind {
            Kind::Object => self.diff_object(d, a, b, pa, pb),
            Kind::Array => self.diff_array(d, a, b, pa, pb),
            Kind::Number => self.numbers(d, a, b, pa, pb),
            _ => {
                self.emit_pair_op(OpKind::Change, a, b, pa, pb);
                1
            }
        }
    }

    fn numbers(&mut self, d: Docs<'_>, a: usize, b: usize, pa: u32, pb: u32) -> u64 {
        if let Some(tol) = self.options.number_tolerance {
            let (ra, rb) = (d.a.raw(&d.a.nodes[a]), d.b.raw(&d.b.nodes[b]));
            match within_tolerance(tol, ra, rb) {
                Some(true) => return 1,
                Some(false) => {}
                None => self.warn_w005(d, a, b),
            }
        }
        self.emit_pair_op(OpKind::Change, a, b, pa, pb);
        1
    }

    /// W005, once per diff, pointing at the out-of-range number.
    fn warn_w005(&mut self, d: Docs<'_>, a: usize, b: usize) {
        if self.w005 {
            return;
        }
        self.w005 = true;
        let a_finite = std::str::from_utf8(d.a.raw(&d.a.nodes[a]))
            .ok()
            .and_then(|s| s.parse::<f64>().ok())
            .is_some_and(f64::is_finite);
        let (side, doc, node) = if a_finite {
            (Side::B, d.b, b)
        } else {
            (Side::A, d.a, a)
        };
        let message = Code::W005.default_message().to_string();
        self.warn(side, doc, Code::W005, node, message, None);
    }

    /// W004 for each duplicated identity of one side of a keyed array:
    /// points at the first later duplicate, `related` at the first item.
    fn warn_w004(
        &mut self,
        d: Docs<'_>,
        rule: usize,
        side: Side,
        items: &[u32],
        groups: &[Vec<u32>],
    ) {
        let doc = match side {
            Side::A => d.a,
            Side::B => d.b,
        };
        for positions in groups {
            let label = self.rules[rule].label(doc, items[positions[0] as usize] as usize);
            let mut list: Vec<String> = positions
                .iter()
                .take(W004_POSITIONS)
                .map(u32::to_string)
                .collect();
            if positions.len() > W004_POSITIONS {
                list.push("…".into());
            }
            let message = format!(
                "Duplicate array key '[{label}]' at positions {}; the later items are matched by content",
                list.join(", ")
            );
            let first = items[positions[0] as usize] as usize;
            let later = items[positions[1] as usize] as usize;
            self.warn(side, doc, Code::W004, later, message, Some(first));
        }
    }

    /// Records a warning at `node` (optionally related to `related`), with
    /// the per-side cap.
    fn warn(
        &mut self,
        side: Side,
        doc: &Document,
        code: Code,
        node: usize,
        message: String,
        related: Option<usize>,
    ) {
        let slot = &mut self.warned[side as usize];
        *slot += 1;
        let (code, message, related) = match (*slot).cmp(&(MAX_WARNINGS + 1)) {
            std::cmp::Ordering::Less => (code, message, related),
            std::cmp::Ordering::Equal => {
                (Code::W000, Code::W000.default_message().to_string(), None)
            }
            std::cmp::Ordering::Greater => return,
        };
        let mut lines = LineIndex::default();
        let locate = |lines: &mut LineIndex, node: usize| {
            let offset = doc.nodes[node].span_start;
            let (line, col) = lines.locate(&doc.src, offset as usize);
            Position { offset, line, col }
        };
        let related = related.map(|r| locate(&mut lines, r));
        let at = locate(&mut LineIndex::default(), node);
        self.warnings.push(DiffWarning {
            side,
            diagnostic: Diagnostic {
                code,
                severity: code.severity(),
                message,
                offset: at.offset,
                line: at.line,
                col: at.col,
                related,
                hint: None,
            },
        });
    }

    fn push_paths(&mut self, pa: u32, sa: Segment, pb: u32, sb: Segment) -> (u32, u32) {
        (self.paths_a.push(pa, sa), self.paths_b.push(pb, sb))
    }
}

fn write_warning(out: &mut String, w: &DiffWarning) {
    let doc = match w.side {
        Side::A => "A",
        Side::B => "B",
    };
    crate::diag::push_json(out, &w.diagnostic, Some(doc));
}

/// Diffs `a` and `b` to completion.
pub fn diff(a: &Document, b: &Document, options: DiffOptions) -> DiffJob {
    let mut job = DiffJob::new(options);
    job.begin(a, b);
    job.run(a, b);
    job
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tolerance_math() {
        assert_eq!(
            within_tolerance(Tolerance::Abs(0.1), b"1", b"1.05"),
            Some(true)
        );
        assert_eq!(
            within_tolerance(Tolerance::Abs(0.1), b"1", b"1.2"),
            Some(false)
        );
        assert_eq!(
            within_tolerance(Tolerance::Rel(0.01), b"100", b"101"),
            Some(true)
        );
        assert_eq!(
            within_tolerance(Tolerance::Rel(0.01), b"100", b"102"),
            Some(false)
        );
        assert_eq!(within_tolerance(Tolerance::Abs(1.0), b"1e400", b"1"), None);
    }
}
