//! Arrays: the default strategy (SPEC §10.5), key rules with mixed items
//! (§10.7) and move detection (§10.8).

use super::hasher::fixed_map;
use super::lis::weighted_lis;
use super::matching::{MYERS_BUDGET, Matcher, Matches};
use super::{ArrayRecord, DiffJob, Docs, Op, OpKind, Side, Work, keyed, same_kind, side};
use crate::path::Segment;

const NONE: u32 = u32::MAX;

/// Pairing of the middle parts (after prefix/suffix) of two arrays.
struct Plan {
    /// Middle B index paired with each middle A index, or `NONE`.
    pair_a: Vec<u32>,
    /// Middle A index paired with each middle B index, or `NONE`.
    pair_b: Vec<u32>,
    /// Zipped items of different kinds (by middle A index): reported as one
    /// `replace` at the B position, and not pairs, so never moves (§10.5
    /// step 4, §10.8).
    replaced: Vec<bool>,
}

impl Plan {
    fn new(na: usize, nb: usize) -> Plan {
        Plan {
            pair_a: vec![NONE; na],
            pair_b: vec![NONE; nb],
            replaced: vec![false; na],
        }
    }

    fn link(&mut self, i: u32, j: u32) {
        self.pair_a[i as usize] = j;
        self.pair_b[j as usize] = i;
    }
}

/// Runs of unmatched items between consecutive exact matches:
/// `(a0, a1, b0, b1)` half-open ranges.
fn hunks(matches: &[(u32, u32)], na: u32, nb: u32) -> Vec<(u32, u32, u32, u32)> {
    let mut out = Vec::new();
    let (mut ai, mut bj) = (0u32, 0u32);
    for &(i, j) in matches.iter().chain(std::iter::once(&(na, nb))) {
        if i > ai || j > bj {
            out.push((ai, i, bj, j));
        }
        ai = i + 1;
        bj = j + 1;
    }
    out
}

/// Step 3: pair unpaired items with equal hashes, FIFO by A position.
fn move_matching(plan: &mut Plan, ha: &[u128], hb: &[u128]) -> u64 {
    // hash -> (head, tail) of a linked list of unpaired A indices.
    let mut queues = fixed_map::<u128, (u32, u32)>(16);
    let mut next = vec![NONE; ha.len()];
    for (i, h) in ha.iter().enumerate() {
        if plan.pair_a[i] != NONE {
            continue;
        }
        let i = i as u32;
        match queues.get_mut(h) {
            Some(q) => {
                next[q.1 as usize] = i;
                q.1 = i;
            }
            None => {
                queues.insert(*h, (i, i));
            }
        }
    }
    if queues.is_empty() {
        return 1;
    }
    for (j, h) in hb.iter().enumerate() {
        if plan.pair_b[j] != NONE {
            continue;
        }
        let Some(q) = queues.get_mut(h) else {
            continue;
        };
        let i = q.0;
        if i == NONE {
            continue;
        }
        q.0 = next[i as usize];
        plan.link(i, j as u32);
    }
    (ha.len() + hb.len()) as u64
}

/// Step 4: pair the leftovers of each hunk in order; items of different
/// kinds become a `replace` instead of a pair.
fn zip_hunks(plan: &mut Plan, hunks: &[(u32, u32, u32, u32)], same: impl Fn(u32, u32) -> bool) {
    for &(a0, a1, b0, b1) in hunks {
        let free_a: Vec<u32> = (a0..a1)
            .filter(|&i| plan.pair_a[i as usize] == NONE)
            .collect();
        let free_b: Vec<u32> = (b0..b1)
            .filter(|&j| plan.pair_b[j as usize] == NONE)
            .collect();
        for (i, j) in free_a.into_iter().zip(free_b) {
            plan.link(i, j);
            plan.replaced[i as usize] = !same(i, j);
        }
    }
}

/// Steps 3–4 after exact matching: hash moves and zip pairing over the
/// matcher's sequences, mapped back to middle indices and combined with the
/// fixed pairs. Returns the plan and the units used.
fn plan(d: Docs<'_>, task: &ArrayTask, matches: &Matches) -> (Plan, u64) {
    let (ha, hb) = task.sub_hashes();
    let mut sub = Plan::new(ha.len(), hb.len());
    for &(i, j) in &matches.pairs {
        sub.link(i, j);
    }
    let mut units = matches.pairs.len() as u64;
    units += move_matching(&mut sub, ha, hb);
    let hunks = hunks(&matches.pairs, ha.len() as u32, hb.len() as u32);
    zip_hunks(&mut sub, &hunks, |i, j| {
        same_kinds(
            d,
            &task.ma,
            &task.mb,
            task.to_middle_a(i),
            task.to_middle_b(j),
        )
    });
    units += (ha.len() + hb.len()) as u64;
    let Sub::Mapped { a, b, .. } = &task.sub else {
        return (sub, units);
    };
    let mut full = Plan::new(task.ma.items.len(), task.mb.items.len());
    for &(i, j) in &task.fixed {
        full.link(i, j);
    }
    for (i, &j) in sub.pair_a.iter().enumerate() {
        if j != NONE {
            full.link(a[i], b[j as usize]);
            full.replaced[a[i] as usize] = sub.replaced[i];
        }
    }
    (full, units + task.fixed.len() as u64)
}

/// Whether middle items `ma[i]` and `mb[j]` are of the same kind.
fn same_kinds(d: Docs<'_>, ma: &Middle, mb: &Middle, i: u32, j: u32) -> bool {
    let ka = d.a.nodes[ma.items[i as usize] as usize].kind;
    let kb = d.b.nodes[mb.items[j as usize] as usize].kind;
    same_kind(ka, kb)
}

/// Middle-part item indices and hashes of one array.
#[derive(Debug)]
struct Middle {
    items: Vec<u32>,
    hashes: Vec<u128>,
}

impl Middle {
    fn new(items: &[u32], doc: &crate::Document) -> Middle {
        let node = |c: &u32| &doc.nodes[*c as usize];
        Middle {
            items: items.to_vec(),
            hashes: items.iter().map(|c| node(c).hash128()).collect(),
        }
    }
}

/// The sequences given to the matcher, in terms of middle indices.
#[derive(Debug)]
enum Sub {
    /// The whole middle part (default strategy, SPEC §10.5).
    Whole,
    /// Key rule (SPEC §10.7 step 4): the unkeyed items left after their own
    /// common prefix and suffix, as middle indices, with their hashes.
    Mapped {
        a: Vec<u32>,
        b: Vec<u32>,
        ha: Vec<u128>,
        hb: Vec<u128>,
    },
}

/// Which items of a keyed array carry an identity (SPEC §10.7).
#[derive(Debug)]
struct KeyedItems {
    rule: usize,
    a: Vec<bool>,
    b: Vec<bool>,
}

/// An array being diffed. With the default strategy the middle is the part
/// between the common prefix and suffix; with a key rule it is the whole
/// array (`p == 0`) and `fixed` holds the identity pairs and the unkeyed
/// prefix/suffix pairs. Matching of `sub` is resumable across `step` calls
/// (SPEC §10.1: 64 Myers snake steps are one unit).
#[derive(Debug)]
pub(super) struct ArrayTask {
    ma: Middle,
    mb: Middle,
    sub: Sub,
    fixed: Vec<(u32, u32)>,
    keyed: Option<KeyedItems>,
    matcher: Option<Matcher>,
    /// Common prefix length (global index of middle item 0).
    p: u32,
    /// The array's A node.
    node: u32,
    pa: u32,
    pb: u32,
}

impl ArrayTask {
    fn sub_hashes(&self) -> (&[u128], &[u128]) {
        match &self.sub {
            Sub::Whole => (&self.ma.hashes, &self.mb.hashes),
            Sub::Mapped { ha, hb, .. } => (ha, hb),
        }
    }

    fn to_middle_a(&self, i: u32) -> u32 {
        match &self.sub {
            Sub::Whole => i,
            Sub::Mapped { a, .. } => a[i as usize],
        }
    }

    fn to_middle_b(&self, j: u32) -> u32 {
        match &self.sub {
            Sub::Whole => j,
            Sub::Mapped { b, .. } => b[j as usize],
        }
    }

    /// Whether matching is needed: otherwise the leftovers form one hunk.
    fn needs_matcher(&self) -> bool {
        let (ha, hb) = self.sub_hashes();
        !(ha.is_empty() || hb.is_empty() || (ha.len() == 1 && hb.len() == 1))
    }
}

/// Lengths of the common prefix and suffix of two sequences.
fn prefix_suffix<T: PartialEq>(
    n: usize,
    m: usize,
    ha: impl Fn(usize) -> T,
    hb: impl Fn(usize) -> T,
) -> (usize, usize) {
    let mut p = 0;
    while p < n && p < m && ha(p) == hb(p) {
        p += 1;
    }
    let mut s = 0;
    while s < n - p && s < m - p && ha(n - 1 - s) == hb(m - 1 - s) {
        s += 1;
    }
    (p, s)
}

/// Snake steps per work unit (SPEC §10.1).
const STEPS_PER_UNIT: u64 = 64;

/// Items collected within the step that reaches an array pair; larger
/// arrays continue collecting in later steps.
const GATHER_INLINE: u64 = 4096;

/// The item node indices of an array pair, collected a budget at a time
/// (one unit per item). Each item is one node read, spread over the whole
/// tape for large items, so collecting a huge array is memory-bound and
/// would otherwise make one step far exceed its budget (SPEC §10.1).
#[derive(Debug)]
pub(super) struct Gather {
    /// The array's A node.
    a: u32,
    pa: u32,
    pb: u32,
    ia: Vec<u32>,
    ib: Vec<u32>,
    /// Next child to read and end of the array's subtree, per side.
    next: [usize; 2],
    end: [usize; 2],
}

impl Gather {
    fn new(d: Docs<'_>, a: usize, b: usize, pa: u32, pb: u32) -> Gather {
        let span = |doc: &crate::Document, i: usize| (i + 1, i + doc.nodes[i].subtree_len as usize);
        let (na, ea) = span(d.a, a);
        let (nb, eb) = span(d.b, b);
        Gather {
            a: a as u32,
            pa,
            pb,
            ia: Vec::new(),
            ib: Vec::new(),
            next: [na, nb],
            end: [ea, eb],
        }
    }

    fn done(&self) -> bool {
        self.next[0] >= self.end[0] && self.next[1] >= self.end[1]
    }

    /// Reads up to `limit` more items, A's first. Returns the items read.
    fn advance(&mut self, d: Docs<'_>, limit: u64) -> u64 {
        let used = collect(d.a, &mut self.next[0], self.end[0], &mut self.ia, limit);
        used + collect(
            d.b,
            &mut self.next[1],
            self.end[1],
            &mut self.ib,
            limit - used,
        )
    }
}

/// Appends up to `limit` child indices from `*next` (before `end`) to `out`.
fn collect(
    doc: &crate::Document,
    next: &mut usize,
    end: usize,
    out: &mut Vec<u32>,
    limit: u64,
) -> u64 {
    let mut used = 0;
    while *next < end && used < limit {
        out.push(*next as u32);
        *next += doc.nodes[*next].subtree_len as usize;
        used += 1;
    }
    used
}

impl DiffJob {
    /// Starts an array pair: collects its items (across `step` calls for
    /// huge arrays), then plans the match. Returns the units used.
    pub(super) fn diff_array(&mut self, d: Docs<'_>, a: usize, b: usize, pa: u32, pb: u32) -> u64 {
        let mut gather = Gather::new(d, a, b, pa, pb);
        let units = gather.advance(d, GATHER_INLINE);
        if !gather.done() {
            self.gathering = Some(Box::new(gather));
            return units;
        }
        units + self.start_array(d, gather)
    }

    /// Continues collecting the items of a huge array pair with up to
    /// `budget` units; once collected, plans the match.
    pub(super) fn advance_gather(&mut self, d: Docs<'_>, budget: u64) -> u64 {
        let Some(mut gather) = self.gathering.take() else {
            return 0;
        };
        let units = gather.advance(d, budget.max(1));
        if !gather.done() {
            self.gathering = Some(gather);
            return units;
        }
        units + self.start_array(d, *gather)
    }

    /// Prefix/suffix (or key-rule split) of a collected array pair, then
    /// matching (resumable) or, when none is needed, the layout.
    fn start_array(&mut self, d: Docs<'_>, gather: Gather) -> u64 {
        let Gather {
            a, pa, pb, ia, ib, ..
        } = gather;
        let (mut task, units) = match self.rule_for(d, pa) {
            Some(rule) => self.keyed_task(d, rule, &ia, &ib, (pa, pb)),
            None => default_task(d, &ia, &ib, pa, pb),
        };
        task.node = a;
        if !task.needs_matcher() {
            return units + self.finish_array(d, task, &Matches::default());
        }
        let (ha, hb) = task.sub_hashes();
        task.matcher = Some(Matcher::new(ha, hb, MYERS_BUDGET));
        self.pending = Some(Box::new(task));
        units
    }

    /// Continues the pending array match with up to `budget` units; once
    /// matched, plans and lays out the array. Returns the units used.
    pub(super) fn advance_array(&mut self, d: Docs<'_>, budget: u64) -> u64 {
        let Some(mut task) = self.pending.take() else {
            return 0;
        };
        let Some(mut matcher) = task.matcher.take() else {
            return self.finish_array(d, *task, &Matches::default());
        };
        let before = matcher.steps();
        let limit = budget.max(1).saturating_mul(STEPS_PER_UNIT);
        let (ha, hb) = task.sub_hashes();
        let done = matcher.advance(ha, hb, limit);
        // Once finished, the matcher hands its counters over to `matches`
        // (patience work included).
        let after = done.as_ref().map_or(matcher.steps(), |m| m.steps);
        let units = after.saturating_sub(before).div_ceil(STEPS_PER_UNIT).max(1);
        let Some(matches) = done else {
            task.matcher = Some(matcher);
            self.pending = Some(task);
            return units;
        };
        self.stats.myers_steps += matches.steps;
        self.stats.patience_fallbacks += u64::from(matches.patience);
        units + self.finish_array(d, *task, &matches)
    }

    /// Steps 3–5 and output. Returns the units used.
    fn finish_array(&mut self, d: Docs<'_>, task: ArrayTask, matches: &Matches) -> u64 {
        let (plan, units) = plan(d, &task, matches);
        self.lay_out(d, &task, &plan);
        self.flush_entries();
        self.arrays.insert(
            task.node,
            ArrayRecord {
                p: task.p,
                pair_a: plan.pair_a,
                pair_b: plan.pair_b,
            },
        );
        units + 1
    }

    /// The first key rule matching the array's A-side concrete path.
    fn rule_for(&self, d: Docs<'_>, pa: u32) -> Option<usize> {
        if self.rules.is_empty() {
            return None;
        }
        keyed::find_rule(&self.rules, &self.paths_a.concrete(pa, d.a))
    }

    /// SPEC §10.7 steps 1–3 and the unkeyed prefix/suffix of step 4.
    fn keyed_task(
        &mut self,
        d: Docs<'_>,
        rule: usize,
        ia: &[u32],
        ib: &[u32],
        (pa, pb): (u32, u32),
    ) -> (ArrayTask, u64) {
        let sa = keyed::split(&self.rules[rule], d.a, ia);
        let sb = keyed::split(&self.rules[rule], d.b, ib);
        self.warn_w004(d, rule, Side::A, ia, &sa.duplicates);
        self.warn_w004(d, rule, Side::B, ib, &sb.duplicates);
        let ma = Middle::new(ia, d.a);
        let mb = Middle::new(ib, d.b);
        let mut fixed = Vec::new();
        for (j, &node) in ib.iter().enumerate() {
            if !sb.keyed[j] {
                continue;
            }
            let id = self.rules[rule].identity(d.b, node as usize);
            if let Some(&i) = id.and_then(|id| sa.first.get(&id)) {
                fixed.push((i, j as u32));
            }
        }
        let ua: Vec<u32> = (0..ia.len() as u32)
            .filter(|&i| !sa.keyed[i as usize])
            .collect();
        let ub: Vec<u32> = (0..ib.len() as u32)
            .filter(|&j| !sb.keyed[j as usize])
            .collect();
        let (p, s) = prefix_suffix(
            ua.len(),
            ub.len(),
            |k| ma.hashes[ua[k] as usize],
            |k| mb.hashes[ub[k] as usize],
        );
        let tail = |k: usize, len: usize| len - s + k;
        fixed.extend((0..p).map(|k| (ua[k], ub[k])));
        fixed.extend((0..s).map(|k| (ua[tail(k, ua.len())], ub[tail(k, ub.len())])));
        let a = ua[p..ua.len() - s].to_vec();
        let b = ub[p..ub.len() - s].to_vec();
        let ha = a.iter().map(|&i| ma.hashes[i as usize]).collect();
        let hb = b.iter().map(|&j| mb.hashes[j as usize]).collect();
        // Identities are recomputed for B lookups: count both splits, the
        // lookups and the unkeyed scan.
        let units = (2 * ia.len() + 3 * ib.len()) as u64 + 1;
        let task = ArrayTask {
            ma,
            mb,
            sub: Sub::Mapped { a, b, ha, hb },
            fixed,
            keyed: Some(KeyedItems {
                rule,
                a: sa.keyed,
                b: sb.keyed,
            }),
            matcher: None,
            p: 0,
            node: 0,
            pa,
            pb,
        };
        (task, units)
    }

    /// Step 5 and output: move detection, then entries in row order.
    fn lay_out(&mut self, d: Docs<'_>, task: &ArrayTask, plan: &Plan) {
        let (ma, mb) = (&task.ma, &task.mb);
        let moved = moved_flags(ma, mb, plan);
        let removed = removal_anchors(&plan.pair_a);
        let mut r = 0;
        r = self.removes_until(d, task, &removed, r, 0);
        for j in 0..mb.items.len() {
            let i = plan.pair_b[j];
            if i == NONE {
                self.item_only(d, task, Side::B, j as u32);
                continue;
            }
            let exact = ma.hashes[i as usize] == mb.hashes[j];
            self.item_pair(d, task, (i, j as u32, moved[i as usize], exact));
            r = self.removes_until(d, task, &removed, r, j as u32 + 1);
        }
    }

    /// Emits removes whose anchor key is `key`, starting at `removed[r]`.
    fn removes_until(
        &mut self,
        d: Docs<'_>,
        task: &ArrayTask,
        removed: &[(u32, u32)],
        mut r: usize,
        key: u32,
    ) -> usize {
        while let Some(&(k, i)) = removed.get(r) {
            if k != key {
                break;
            }
            self.item_only(d, task, Side::A, i);
            r += 1;
        }
        r
    }

    /// The path segment of middle item `i` on one side: `Keyed` for items
    /// with an identity (SPEC §12.2), else `Index`.
    fn item_segment(&mut self, d: Docs<'_>, task: &ArrayTask, side: Side, i: u32) -> Segment {
        let index = task.p + i;
        let Some(keyed) = &task.keyed else {
            return Segment::Index(index);
        };
        let (flags, doc, items, arena) = match side {
            Side::A => (&keyed.a, d.a, &task.ma.items, &mut self.paths_a),
            Side::B => (&keyed.b, d.b, &task.mb.items, &mut self.paths_b),
        };
        if !flags[i as usize] {
            return Segment::Index(index);
        }
        let label = self.rules[keyed.rule].label(doc, items[i as usize] as usize);
        Segment::Keyed {
            index,
            identity: arena.add_label(label),
        }
    }

    fn item_pair(
        &mut self,
        d: Docs<'_>,
        task: &ArrayTask,
        (i, j, moved, exact): (u32, u32, bool, bool),
    ) {
        if !moved && exact {
            return;
        }
        let sa = self.item_segment(d, task, Side::A, i);
        let sb = self.item_segment(d, task, Side::B, j);
        let (path_a, path_b) = self.push_paths(task.pa, sa, task.pb, sb);
        let (node_a, node_b) = (task.ma.items[i as usize], task.mb.items[j as usize]);
        if moved {
            self.entries.push(Work::Emit(Op {
                kind: OpKind::Move,
                a: side(node_a as usize, path_a),
                b: side(node_b as usize, path_b),
                from: Some(task.p + i),
                to: Some(task.p + j),
            }));
        }
        if !exact {
            self.entries.push(Work::Pair {
                a: node_a,
                b: node_b,
                pa: path_a,
                pb: path_b,
            });
        }
    }

    /// A whole-item `remove` (A) or `add` (B) of middle item `i`.
    fn item_only(&mut self, d: Docs<'_>, task: &ArrayTask, which: Side, i: u32) {
        let seg = self.item_segment(d, task, which, i);
        let (arena, node, parent) = match which {
            Side::A => (&mut self.paths_a, task.ma.items[i as usize], task.pa),
            Side::B => (&mut self.paths_b, task.mb.items[i as usize], task.pb),
        };
        let s = side(node as usize, arena.push(parent, seg));
        let (kind, a, b) = match which {
            Side::A => (OpKind::Remove, s, None),
            Side::B => (OpKind::Add, None, s),
        };
        self.entries.push(Work::Emit(Op {
            kind,
            a,
            b,
            from: None,
            to: None,
        }));
    }
}

/// The default strategy's prefix/suffix (SPEC §10.5 step 1).
fn default_task(d: Docs<'_>, ia: &[u32], ib: &[u32], pa: u32, pb: u32) -> (ArrayTask, u64) {
    let (n, m) = (ia.len(), ib.len());
    let (p, s) = prefix_suffix(
        n,
        m,
        |k| d.a.nodes[ia[k] as usize].hash,
        |k| d.b.nodes[ib[k] as usize].hash,
    );
    let task = ArrayTask {
        ma: Middle::new(&ia[p..n - s], d.a),
        mb: Middle::new(&ib[p..m - s], d.b),
        sub: Sub::Whole,
        fixed: Vec::new(),
        keyed: None,
        matcher: None,
        p: p as u32,
        node: 0,
        pa,
        pb,
    };
    (task, (n + m) as u64)
}

/// Step 5 (SPEC §10.8): per middle A item, whether its pair is off the
/// LIS. Replaced items are not pairs and never move.
fn moved_flags(ma: &Middle, mb: &Middle, plan: &Plan) -> Vec<bool> {
    let is_pair = |i: usize| plan.pair_a[i] != NONE && !plan.replaced[i];
    let paired: Vec<(u32, bool)> = (0..ma.items.len())
        .filter(|&i| is_pair(i))
        .map(|i| {
            let j = plan.pair_a[i] as usize;
            (j as u32, ma.hashes[i] == mb.hashes[j])
        })
        .collect();
    let in_lis = weighted_lis(&paired);
    let mut moved = vec![false; ma.items.len()];
    let mut k = 0;
    for (i, flag) in moved.iter_mut().enumerate() {
        if is_pair(i) {
            *flag = !in_lis[k];
            k += 1;
        }
    }
    moved
}

/// For each unpaired A item: `(key, i)` where key is 0 when no earlier A item
/// is paired, else 1 + the B index of the nearest earlier paired A item.
/// Sorted by key, then A order (SPEC §14.4).
pub(crate) fn removal_anchors(pair_a: &[u32]) -> Vec<(u32, u32)> {
    let mut key = 0;
    let mut out = Vec::new();
    for (i, &j) in pair_a.iter().enumerate() {
        if j == NONE {
            out.push((key, i as u32));
        } else {
            key = j + 1;
        }
    }
    out.sort_by_key(|&(k, _)| k);
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hunks_between_matches() {
        assert_eq!(
            hunks(&[(1, 0), (2, 2)], 4, 3),
            vec![(0, 1, 0, 0), (2, 2, 1, 2), (3, 4, 3, 3)]
        );
        assert_eq!(hunks(&[], 2, 1), vec![(0, 2, 0, 1)]);
        assert_eq!(hunks(&[(0, 0)], 1, 1), vec![]);
    }

    #[test]
    fn zipped_items_of_different_kinds_never_move() {
        // Patience-style result with no exact matches: A = [1, 2],
        // B = [2, "s"]. The hash move pairs A1 with B0; the zip pairs A0 with
        // B1 (number vs string), which is a replace, not a pair, so it can't
        // be "out of place" relative to the hash move.
        let check = |b_text: &str, replaced: Vec<bool>, moved: Vec<bool>| {
            let a = crate::Document::parse(b"[1,2]");
            let b = crate::Document::parse(b_text.as_bytes());
            let d = Docs { a: &a, b: &b };
            let middle = |hashes: Vec<u128>| Middle {
                items: vec![1, 2],
                hashes,
            };
            let task = ArrayTask {
                ma: middle(vec![10, 20]),
                mb: middle(vec![20, 30]),
                sub: Sub::Whole,
                fixed: Vec::new(),
                keyed: None,
                matcher: None,
                p: 0,
                node: 0,
                pa: 0,
                pb: 0,
            };
            let (pl, _) = plan(d, &task, &Matches::default());
            assert_eq!(pl.pair_a, vec![1, 0]);
            assert_eq!(pl.replaced, replaced);
            assert_eq!(moved_flags(&task.ma, &task.mb, &pl), moved);
        };
        check("[2,\"s\"]", vec![true, false], vec![false, false]);
        // Same kinds: a real pair, and the non-exact one moves.
        check("[2,3]", vec![false, false], vec![true, false]);
    }

    #[test]
    fn anchors_follow_b_order_of_pairs() {
        // A: 0 paired with B 2, 1 removed, 2 paired with B 0, 3 removed.
        let pair_a = [2, NONE, 0, NONE];
        assert_eq!(removal_anchors(&pair_a), vec![(1, 3), (3, 1)]);
    }
}
