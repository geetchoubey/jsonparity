//! Ignore rules (SPEC §8.5, §11.1): a resumable re-hash of a parsed tape.
//!
//! Parsing always produces raw hashes. Ignore rules are applied afterwards
//! by a separate pass over the existing tape, never by re-tokenizing:
//!
//! 1. **Restore**: clear [`flags::IGNORED`] on every flagged member and
//!    recompute every modified container (children first), which brings the
//!    tape back to its raw hashes.
//! 2. **Apply**: a pre-order walk with an explicit stack. Each frame holds
//!    the active NFA states `(pattern, step)` of the patterns. A member whose
//!    own concrete path completes a pattern is flagged and not entered; a
//!    subtree with no active state left is skipped whole.
//! 3. **Leave**: a frame whose subtree changed recomputes its container's
//!    hash from its current children (post-order, so they are final).
//! 4. **Finish**: the document's epoch is set to the rules' version.
//!
//! Scalar hashes never change and ignored subtrees keep their raw hashes, so
//! key rules still see an ignored key field's real value. A restart is
//! always safe: a job begins with Restore and the epoch changes only at the
//! end.

use crate::diff::Status;
use crate::hash::{self, ChunkedHasher};
use crate::path::{PathPattern, StepMatch};
use crate::tape::{DocStatus, Document, Kind, flags};

/// Maximum number of ignore patterns (O005).
pub const MAX_IGNORE: usize = 64;

/// Units per `step` call that keep one call short (one unit per node
/// visited or child re-hashed).
pub const STEP_BUDGET: u32 = 1 << 18;

/// Compiled ignore patterns: the patterns and, per key step, the low 64
/// bits of the key's string hash (compared with [`crate::KeyEntry::hash64`]
/// before the bytes).
#[derive(Clone, Debug, Default)]
pub struct IgnoreSet {
    patterns: Vec<PathPattern>,
    key_hashes: Vec<Vec<u64>>,
}

impl IgnoreSet {
    pub fn new(patterns: &[PathPattern]) -> IgnoreSet {
        let key_hashes = patterns
            .iter()
            .map(|p| {
                p.steps
                    .iter()
                    .map(|s| match &s.matcher {
                        StepMatch::Key(name) => hash::string_hash(name) as u64,
                        _ => 0,
                    })
                    .collect()
            })
            .collect();
        IgnoreSet {
            patterns: patterns.to_vec(),
            key_hashes,
        }
    }

    pub fn is_empty(&self) -> bool {
        self.patterns.is_empty()
    }

    /// The initial states (every pattern at its first step).
    fn start(&self) -> impl Iterator<Item = State> + '_ {
        (0..self.patterns.len() as u32)
            .filter(|&p| !self.patterns[p as usize].steps.is_empty())
            .map(|p| State { p, s: 0 })
    }
}

/// An NFA state: pattern `p` has matched its first `s` steps.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
struct State {
    p: u32,
    s: u32,
}

/// The concrete step into a child: its member node, or its array position.
#[derive(Clone, Copy, Debug)]
enum Step {
    Member(usize),
    Index(u32),
}

/// Whether member `node`'s key is `name` (whose hash's low bits are `h64`).
fn key_is(doc: &Document, node: usize, name: &[u8], h64: u64) -> bool {
    let n = &doc.nodes[node];
    let key = &doc.keys[n.key as usize];
    if key.hash64 != h64 {
        return false;
    }
    if n.flags & flags::KEY_HAS_ESCAPES == 0 {
        return doc.key_raw(key) == name;
    }
    *doc.key_decoded(n.key) == *name
}

/// Whether step `st` of the set accepts concrete step `c`.
fn accepts(set: &IgnoreSet, doc: &Document, st: State, c: Step) -> bool {
    let matcher = &set.patterns[st.p as usize].steps[st.s as usize].matcher;
    match (matcher, c) {
        (StepMatch::Key(name), Step::Member(node)) => key_is(
            doc,
            node,
            name,
            set.key_hashes[st.p as usize][st.s as usize],
        ),
        (StepMatch::AnyKey, Step::Member(_)) | (StepMatch::AnyIndex, Step::Index(_)) => true,
        (StepMatch::Index(n), Step::Index(i)) => *n == i,
        _ => false,
    }
}

/// Appends the states reached from `from` by concrete step `c` to `out`
/// (sorted, without duplicates). Returns whether some pattern completed.
fn advance_states(
    set: &IgnoreSet,
    doc: &Document,
    from: &[State],
    c: Step,
    out: &mut Vec<State>,
) -> bool {
    let start = out.len();
    let mut done = false;
    for &st in from {
        let pattern = &set.patterns[st.p as usize];
        if pattern.steps[st.s as usize].descendant {
            out.push(st);
        }
        if accepts(set, doc, st, c) {
            let next = State {
                p: st.p,
                s: st.s + 1,
            };
            if next.s as usize == pattern.steps.len() {
                done = true;
            } else {
                out.push(next);
            }
        }
    }
    let fresh = &mut out[start..];
    fresh.sort_unstable();
    let kept = dedup_len(fresh);
    out.truncate(start + kept);
    done
}

/// Moves the distinct values of sorted `v` to its front; returns their count.
fn dedup_len(v: &mut [State]) -> usize {
    if v.is_empty() {
        return 0;
    }
    let mut w = 1;
    for r in 1..v.len() {
        if v[r] != v[w - 1] {
            v[w] = v[r];
            w += 1;
        }
    }
    w
}

/// The hash of object `index` from its compared members (SPEC §8.1).
fn recompute_object(doc: &Document, index: usize) -> u128 {
    let mut acc = 0u128;
    let mut n = 0u64;
    for c in doc.compared_children(index) {
        let key = hash::string_hash(&doc.key_decoded(doc.nodes[c].key));
        acc = acc.wrapping_add(hash::pair_hash(key, doc.nodes[c].hash128()));
        n += 1;
    }
    hash::object_hash(n, acc)
}

/// The hash of array `index` from its items (SPEC §8.1).
fn recompute_array(doc: &Document, index: usize, hasher: &mut ChunkedHasher) -> u128 {
    hasher.begin(hash::TAG_ARRAY);
    let mut count = 0u64;
    for c in doc.children(index) {
        hasher.push(&doc.nodes[c].hash128().to_le_bytes());
        count += 1;
    }
    hasher.push(&count.to_le_bytes());
    hasher.finish()
}

/// Recomputes container `index`'s hash from its current children; returns
/// the units spent (one per child).
fn recompute(doc: &mut Document, index: usize, hasher: &mut ChunkedHasher) -> u64 {
    let node = doc.nodes[index];
    let h = match node.kind {
        Kind::Object => recompute_object(doc, index),
        _ => recompute_array(doc, index, hasher),
    };
    doc.nodes[index].hash = hash::split(h);
    1 + u64::from(node.child_count)
}

/// One open container of the Apply walk.
#[derive(Clone, Copy, Debug)]
struct Frame {
    node: u32,
    /// Next child to visit.
    next: u32,
    /// End of the container's subtree.
    end: u32,
    /// Position of the next child (array items).
    pos: u32,
    /// Start of this frame's states in [`RehashJob::states`].
    states: u32,
    /// A descendant was flagged or re-hashed: recompute on leave.
    dirty: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Phase {
    /// Clearing flags (`flags`) then recomputing modified containers.
    Restore {
        flags: usize,
        containers: usize,
    },
    Apply,
    Done,
}

/// A resumable re-hash of one document under one [`IgnoreSet`].
#[derive(Debug)]
pub struct RehashJob {
    phase: Phase,
    stack: Vec<Frame>,
    states: Vec<State>,
    /// The parent's states while a child's are computed.
    scratch: Vec<State>,
    hasher: ChunkedHasher,
    /// The epoch to record when done.
    epoch: u64,
}

impl RehashJob {
    /// A job that brings `doc`'s hashes to `set`, recording `epoch`.
    pub fn new(epoch: u64) -> RehashJob {
        RehashJob {
            phase: Phase::Restore {
                flags: 0,
                containers: 0,
            },
            stack: Vec::new(),
            states: Vec::new(),
            scratch: Vec::new(),
            hasher: ChunkedHasher::default(),
            epoch,
        }
    }

    /// Runs up to about `budget` units. The document must stay the same
    /// between calls (else drop the job and start a new one).
    pub fn step(&mut self, doc: &mut Document, set: &IgnoreSet, budget: u32) -> Status {
        if doc.status != DocStatus::Ready {
            self.phase = Phase::Done;
        }
        let budget = u64::from(budget.max(1));
        let mut used = 0u64;
        while used < budget {
            used += match self.phase {
                Phase::Restore { .. } => self.restore_step(doc, set, budget - used),
                Phase::Apply => self.apply_step(doc, set, budget - used),
                Phase::Done => break,
            };
        }
        if self.phase == Phase::Done {
            doc.ignore_epoch = self.epoch;
            return Status::Done;
        }
        Status::Running
    }

    /// Restore, up to `budget` units; moves to Apply when finished.
    fn restore_step(&mut self, doc: &mut Document, set: &IgnoreSet, budget: u64) -> u64 {
        let Phase::Restore {
            mut flags,
            mut containers,
        } = self.phase
        else {
            return 0;
        };
        let mut used = 0;
        while used < budget && flags < doc.ignored.len() {
            let node = doc.ignored[flags] as usize;
            doc.nodes[node].flags &= !flags::IGNORED;
            flags += 1;
            used += 1;
        }
        while used < budget && flags == doc.ignored.len() && containers < doc.modified.len() {
            let node = doc.modified[containers] as usize;
            used += recompute(doc, node, &mut self.hasher);
            containers += 1;
        }
        if flags < doc.ignored.len() || containers < doc.modified.len() {
            self.phase = Phase::Restore { flags, containers };
            return used.max(1);
        }
        doc.ignored.clear();
        doc.modified.clear();
        self.begin_apply(doc, set);
        used.max(1)
    }

    fn begin_apply(&mut self, doc: &Document, set: &IgnoreSet) {
        self.phase = Phase::Done;
        let Some(root) = doc.nodes.first() else {
            return;
        };
        if set.is_empty() || !root.kind.is_container() {
            return;
        }
        self.states.clear();
        self.states.extend(set.start());
        self.stack.clear();
        self.stack.push(Frame {
            node: 0,
            next: 1,
            end: root.subtree_len,
            pos: 0,
            states: 0,
            dirty: false,
        });
        self.phase = Phase::Apply;
    }

    /// Apply, up to `budget` units; moves to Done when the walk ends.
    fn apply_step(&mut self, doc: &mut Document, set: &IgnoreSet, budget: u64) -> u64 {
        let mut used = 0;
        while used < budget {
            let Some(top) = self.stack.last_mut() else {
                self.phase = Phase::Done;
                return used.max(1);
            };
            if top.next >= top.end {
                used += self.leave_frame(doc);
                continue;
            }
            let child = top.next as usize;
            let pos = top.pos;
            top.next += doc.nodes[child].subtree_len;
            top.pos += 1;
            used += 1;
            if !doc.nodes[child].is_shadowed() {
                self.enter_child(doc, set, child, pos);
            }
        }
        used
    }

    /// Visits `child` (array position `pos`) of the top frame: flags it if
    /// a pattern completes, else opens it if some state is still active.
    fn enter_child(&mut self, doc: &mut Document, set: &IgnoreSet, child: usize, pos: u32) {
        let top = *self.stack.last().expect("open frame");
        let step = match doc.nodes[top.node as usize].kind {
            Kind::Object => Step::Member(child),
            _ => Step::Index(pos),
        };
        let start = self.states.len();
        self.scratch.clear();
        self.scratch
            .extend_from_slice(&self.states[top.states as usize..start]);
        let done = advance_states(set, doc, &self.scratch, step, &mut self.states);
        if done {
            doc.nodes[child].flags |= flags::IGNORED;
            doc.ignored.push(child as u32);
            self.states.truncate(start);
            self.stack.last_mut().expect("open frame").dirty = true;
            return;
        }
        let node = &doc.nodes[child];
        if self.states.len() == start || node.subtree_len == 1 {
            self.states.truncate(start);
            return;
        }
        self.stack.push(Frame {
            node: child as u32,
            next: child as u32 + 1,
            end: child as u32 + node.subtree_len,
            pos: 0,
            states: start as u32,
            dirty: false,
        });
    }

    /// Closes the top frame, re-hashing its container if it changed.
    fn leave_frame(&mut self, doc: &mut Document) -> u64 {
        let frame = self.stack.pop().expect("open frame");
        self.states.truncate(frame.states as usize);
        if !frame.dirty {
            return 1;
        }
        let used = recompute(doc, frame.node as usize, &mut self.hasher);
        doc.modified.push(frame.node);
        if let Some(parent) = self.stack.last_mut() {
            parent.dirty = true;
        }
        used
    }
}

/// Brings `doc`'s hashes to `patterns` in one call (tests, the CLI).
pub fn apply(doc: &mut Document, patterns: &[PathPattern]) {
    let set = IgnoreSet::new(patterns);
    let mut job = RehashJob::new(doc.ignore_epoch.wrapping_add(1));
    while job.step(doc, &set, STEP_BUDGET) == Status::Running {}
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::path::ConcreteStep;

    fn patterns(srcs: &[&str]) -> Vec<PathPattern> {
        srcs.iter()
            .map(|s| PathPattern::parse(s.as_bytes()).unwrap())
            .collect()
    }

    fn hash_of(text: &str) -> u128 {
        Document::parse(text.as_bytes()).root_hash().unwrap()
    }

    fn hash_under(text: &str, rules: &[&str]) -> u128 {
        let mut doc = Document::parse(text.as_bytes());
        apply(&mut doc, &patterns(rules));
        doc.root_hash().unwrap()
    }

    /// Every member path of `doc` as concrete steps, with its node.
    fn member_paths(doc: &Document) -> Vec<(usize, Vec<ConcreteStep<'_>>)> {
        let mut out = Vec::new();
        let mut stack = vec![(0usize, Vec::new())];
        while let Some((node, path)) = stack.pop() {
            let is_obj = doc.nodes[node].kind == Kind::Object;
            for (pos, c) in doc.children(node).enumerate() {
                let mut p: Vec<ConcreteStep<'_>> = path.clone();
                if is_obj {
                    p.push(ConcreteStep::Key(doc.key_decoded(doc.nodes[c].key)));
                    out.push((c, p.clone()));
                } else {
                    p.push(ConcreteStep::Index(pos as u32));
                }
                stack.push((c, p));
            }
        }
        out
    }

    /// The flagged members are exactly the topmost members whose path a
    /// pattern matches (shadowed members never).
    fn check_against_dp(text: &str, rules: &[&str]) {
        let mut doc = Document::parse(text.as_bytes());
        let pats = patterns(rules);
        apply(&mut doc, &pats);
        let snapshot = Document::parse(text.as_bytes());
        let mut expected: Vec<u32> = Vec::new();
        for (node, path) in member_paths(&snapshot) {
            let hit = pats.iter().any(|p| p.matches(&path));
            let covered = expected.iter().any(|&e| {
                let e = e as usize;
                node > e && node < e + snapshot.nodes[e].subtree_len as usize
            });
            let shadowed = snapshot.nodes[node].is_shadowed()
                || snapshot.shadowed_nodes().iter().any(|&s| {
                    node > s as usize
                        && node < (s + snapshot.nodes[s as usize].subtree_len) as usize
                });
            if hit && !covered && !shadowed {
                expected.push(node as u32);
            }
        }
        expected.sort_unstable();
        assert_eq!(doc.ignored_nodes(), expected, "{text} with {rules:?}");
    }

    #[test]
    fn nfa_agrees_with_the_dp_matcher() {
        let text = r#"{"a":{"b":1,"c":{"b":2}},"items":[{"etag":1,"x":{"etag":2}},{"etag":3}],"b":[{"b":1}]}"#;
        for rules in [
            &["$.a.b"][..],
            &["$..b"],
            &["$.items[*].etag"],
            &["$.items[1].etag"],
            &["$..etag"],
            &["$.*"],
            &["$..*"],
            &["$..[*].b"],
            &["$.a..b"],
            &["$.missing"],
            &["$..x.etag", "$.a.c"],
        ] {
            check_against_dp(text, rules);
        }
    }

    #[test]
    fn escaped_keys_and_empty_keys() {
        let text = r#"{"ab":1,"":2,"c":3}"#;
        check_against_dp(text, &["$.ab"]);
        check_against_dp(text, &[r#"$[""]"#]);
        assert_eq!(
            hash_under(text, &["$.ab", r#"$[""]"#]),
            hash_of(r#"{"c":3}"#)
        );
    }

    #[test]
    fn ignored_members_leave_the_hash() {
        assert_eq!(hash_under(r#"{"ts":1}"#, &["$.ts"]), hash_of("{}"));
        assert_eq!(
            hash_under(r#"{"a":[{"u":1,"v":2},{"u":3}],"u":4}"#, &["$..u"]),
            hash_of(r#"{"a":[{"v":2},{}]}"#)
        );
        assert_eq!(
            hash_under(r#"{"a":{"b":{"c":1,"d":2}}}"#, &["$.a.b.c"]),
            hash_of(r#"{"a":{"b":{"d":2}}}"#)
        );
        // No match: the raw hash.
        let raw = r#"{"a":[1,{"b":2}]}"#;
        assert_eq!(hash_under(raw, &["$.zzz"]), hash_of(raw));
    }

    #[test]
    fn shadowed_members_stay_shadowed() {
        // Ignoring the winner of a duplicate key leaves the key absent.
        let text = r#"{"k":1,"k":2,"x":3}"#;
        assert_eq!(hash_under(text, &["$.k"]), hash_of(r#"{"x":3}"#));
        check_against_dp(text, &["$.k"]);
    }

    #[test]
    fn restore_returns_to_raw_and_rules_replace() {
        let text = r#"{"a":{"ts":1,"b":[{"ts":2}]},"ts":3}"#;
        let mut doc = Document::parse(text.as_bytes());
        let raw: Vec<_> = doc.nodes.clone();
        apply(&mut doc, &patterns(&["$..ts"]));
        assert_ne!(doc.nodes, raw);
        apply(&mut doc, &patterns(&["$.a.b"]));
        let mut direct = Document::parse(text.as_bytes());
        apply(&mut direct, &patterns(&["$.a.b"]));
        assert_eq!(doc.nodes, direct.nodes);
        apply(&mut doc, &[]);
        assert_eq!(doc.nodes, raw);
        assert!(doc.ignored_nodes().is_empty());
        assert_eq!(doc.raw_root_hash(), Some(hash_of(text)));
    }

    #[test]
    fn small_budgets_match_one_shot() {
        let text = r#"{"a":{"ts":1,"b":[{"ts":2},{"q":{"ts":5}}]},"ts":3,"z":[[{"ts":0}]]}"#;
        let pats = patterns(&["$..ts", "$.a.b[1].q"]);
        let set = IgnoreSet::new(&pats);
        let mut one = Document::parse(text.as_bytes());
        apply(&mut one, &pats);
        for budget in [1, 2, 3, 5] {
            let mut doc = Document::parse(text.as_bytes());
            apply(&mut doc, &patterns(&["$.z"]));
            let mut job = RehashJob::new(9);
            while job.step(&mut doc, &set, budget) == Status::Running {}
            assert_eq!(doc.nodes, one.nodes, "budget {budget}");
            assert_eq!(doc.ignore_epoch, 9);
        }
    }

    #[test]
    fn pruning_skips_unmatched_subtrees() {
        let text = format!(r#"{{"a":{{"b":1}},"big":[{}]}}"#, vec!["1"; 1000].join(","));
        let mut doc = Document::parse(text.as_bytes());
        let set = IgnoreSet::new(&patterns(&["$.a.b"]));
        let mut job = RehashJob::new(1);
        // Restore (1) + root, "a", "b", "big" visits and two leaves: far
        // below the 1,000 items of "big".
        assert_eq!(job.step(&mut doc, &set, 50), Status::Done);
    }
}
