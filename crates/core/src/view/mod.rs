//! The results view (SPEC §14): pretty-printing, the aligned row model with
//! folds, and the one-pane view of a single document (§14.7).
//!
//! **Model.** Rows live in a tree of *groups*. A group is one open container
//! pair: its entries are the opening row, one entry per aligned child
//! (§14.4) and the closing row. An entry is a single row, a one-sided
//! subtree (added, removed or shadowed member), a `replace` or a pair of
//! ignored members (both values full height, padded with fillers), a
//! nested group, or a *fold*. Each
//! group keeps its entries' row counts in a Fenwick tree, so finding row `r`
//! and the row of an entry take O(depth · log n), and expanding a fold
//! updates the counts on its ancestor path only.
//!
//! **Building.** Containers on the path to a change are laid out eagerly
//! when the view is built (cost proportional to their child counts); every
//! other container pair is a fold. A fold expanded one level gets a group
//! whose children are folds again. "Expand all" marks every fold *deep*: its
//! row count is the fully expanded count (from `subtree_lines`, §14.2, or a
//! walk when shadowed or ignored members make the sides differ), and its group is only
//! built when a `rows` request reaches it. So expanding everything costs
//! O(number of folds) and memory grows only with the parts actually viewed.
//!
//! **Ops.** Every op sits at the first row of exactly one entry: the
//! changed row, the one-sided subtree, the replace, or a moved item's
//! opening (or fold) row, i.e. moves show at the B position (§12.2). Ops
//! never lie inside a collapsed fold (containers with changes are always
//! open), so [`View::locate`] never has to expand anything. Op rows depend
//! on the fold state and are computed when requested ([`View::ops_json`],
//! [`View::op_row`]), so they always reflect earlier expansions.
//!
//! **Order.** With the default member order, the view's op order is the
//! diff's op order. With "Sort keys" the rows change order, and the view
//! numbers ops in its own row order (`i` in [`View::ops_json`], the `op`
//! field of rows, and the argument of [`View::locate`]) so navigation stays
//! monotonic; patch export is unaffected.
//!
//! **Line numbers** are each side's pretty-view line numbers (1-based) of
//! the document's own order ([`format`]), so they match the one-pane view
//! and stay the same when "Sort keys" is toggled. The left pane isn't in A
//! order when moves exist, and neither pane is under "Sort keys".

mod align;
mod fenwick;
mod pane;
mod pretty;

pub use pane::{pane_rows_json, pane_total};
pub use pretty::{DISPLAY_CHARS, FORMAT_MAX_BYTES, PIECE_BYTES, format, full_text};

use crate::diff::{DiffJob, Docs, FixedMap, OpKind, Side, UI_OP_LIMIT, ops};
use crate::json;
use crate::tape::Document;
use align::Item;
use fenwick::Fenwick;
use pretty::{Cursor, LineRef, Muted, Part};
use std::fmt::Write as _;

const NONE: u32 = u32::MAX;

/// View settings that change the layout.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ViewOptions {
    /// "Sort keys" (SPEC §14.4): members ordered by decoded key bytes on
    /// both sides instead of A's member order.
    pub sort_keys: bool,
}

/// What a view is built from: the two documents and the finished diff.
#[derive(Clone, Copy)]
pub struct ViewInput<'a> {
    pub a: &'a Document,
    pub b: &'a Document,
    pub job: &'a DiffJob,
}

impl<'a> ViewInput<'a> {
    fn docs(&self) -> Docs<'a> {
        Docs {
            a: self.a,
            b: self.b,
        }
    }

    fn doc(&self, side: Side) -> &'a Document {
        match side {
            Side::A => self.a,
            Side::B => self.b,
        }
    }
}

/// Line kinds (SPEC §14.3).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum LineKind {
    Same,
    Add,
    Remove,
    Change,
    Replace,
    Move,
    Shadowed,
    Ignored,
}

impl LineKind {
    fn as_str(self) -> &'static str {
        match self {
            LineKind::Same => "same",
            LineKind::Add => "add",
            LineKind::Remove => "remove",
            LineKind::Change => "change",
            LineKind::Replace => "replace",
            LineKind::Move => "move",
            LineKind::Shadowed => "shadowed",
            LineKind::Ignored => "ignored",
        }
    }

    /// The kind of a line inside a muted member, else `kind`.
    fn muted(muted: Muted, kind: LineKind) -> LineKind {
        match muted {
            Muted::None => kind,
            Muted::Shadowed => LineKind::Shadowed,
            Muted::Ignored => LineKind::Ignored,
        }
    }
}

/// Where a node's first line goes on its side: line index (0-based),
/// indentation depth, whether a comma follows its last line, and the
/// node's `subtree_lines`.
#[derive(Clone, Copy, Debug)]
struct Place {
    node: u32,
    n: u32,
    depth: u32,
    lines: u32,
    comma: bool,
}

impl Place {
    /// 0-based line number of `part` (the closing line is the last one).
    fn line_number(&self, part: Part) -> u32 {
        match part {
            Part::Close => self.n + self.lines - 1,
            _ => self.n,
        }
    }

    fn line(&self, part: Part) -> LineRef {
        LineRef {
            node: self.node,
            part,
            depth: self.depth,
            comma: self.comma,
            muted: Muted::None,
        }
    }
}

/// One side of a single-row entry: the node's place and which of its lines.
type RowSide = Option<(Place, Part)>;

/// `moved to [to]` on the left, `moved from [from]` on the right.
type Badge = Option<(u32, u32)>;

#[derive(Clone, Copy, Debug)]
enum Entry {
    /// One row. `op` is a diff op index or `NONE`.
    Row {
        a: RowSide,
        b: RowSide,
        kind: LineKind,
        op: u32,
        badge: Badge,
    },
    /// A whole subtree on one side (added, removed or shadowed member).
    Side {
        side: Side,
        at: Place,
        kind: LineKind,
        op: u32,
    },
    /// Both values full height side by side.
    Replace {
        a: Place,
        b: Place,
        op: u32,
    },
    /// Ignored members (SPEC §8.5), full height side by side; at least one
    /// side is present.
    Ignored {
        a: Option<Place>,
        b: Option<Place>,
    },
    Fold(u32),
    Group(u32),
}

#[derive(Debug)]
struct Group {
    entries: Vec<Entry>,
    rows: Fenwick,
    /// Parent group and the entry there that this group expands, or `NONE`.
    parent: u32,
    slot: u32,
}

#[derive(Clone, Copy, Debug)]
enum FoldState {
    Collapsed,
    /// Expanded one level.
    Open(u32),
    /// Fully expanded ("Expand all"); the group is built on first use.
    Deep {
        group: Option<u32>,
        rows: u64,
    },
}

#[derive(Debug)]
struct Fold {
    a: Place,
    b: Place,
    /// A `move` op of an unchanged moved item, or `NONE`.
    op: u32,
    badge: Badge,
    group: u32,
    slot: u32,
    state: FoldState,
}

/// How a group's children are laid out.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Mode {
    /// On the path to a change: children may carry ops or be groups.
    Changed,
    /// Inside an unchanged pair; `deep` makes child folds fully expanded.
    Unchanged { deep: bool },
}

/// A change-path group waiting to be filled.
#[derive(Clone, Copy, Debug)]
struct Task {
    group: u32,
    a: Place,
    b: Place,
    op: u32,
    badge: Badge,
}

/// Ops by node, for placing them while laying out.
#[derive(Debug, Default)]
struct OpIndex {
    /// A node of `remove`, `change` and `replace` ops.
    by_a: FixedMap<u32, u32>,
    /// B node of `add` ops.
    add_b: FixedMap<u32, u32>,
    /// B node of `move` ops.
    move_b: FixedMap<u32, u32>,
    /// A `change` or `replace` op on a moved pair → that pair's `move` op
    /// (a moved scalar that also differs: both ops share one row).
    move_of: FixedMap<u32, u32>,
    /// All op nodes per side, sorted (for "has ops inside" checks).
    nodes_a: Vec<u32>,
    nodes_b: Vec<u32>,
}

impl OpIndex {
    fn new(job: &DiffJob) -> OpIndex {
        let mut ix = OpIndex::default();
        for (i, op) in job.ops().iter().enumerate() {
            let i = i as u32;
            let (a, b) = (op.a.map(|s| s.node), op.b.map(|s| s.node));
            ix.nodes_a.extend(a);
            ix.nodes_b.extend(b);
            match (op.kind, a, b) {
                (OpKind::Add, _, Some(b)) => ix.add_b.insert(b, i),
                (OpKind::Move, _, Some(b)) => ix.move_b.insert(b, i),
                (_, Some(a), _) => {
                    if let Some(&m) = b.and_then(|b| ix.move_b.get(&b)) {
                        ix.move_of.insert(i, m);
                    }
                    ix.by_a.insert(a, i)
                }
                _ => None,
            };
        }
        ix.nodes_a.sort_unstable();
        ix.nodes_b.sort_unstable();
        ix
    }
}

/// Whether `sorted` holds a value in `(node, node + len)`.
fn any_inside(sorted: &[u32], node: u32, len: u32) -> bool {
    let first = sorted.partition_point(|&v| v <= node);
    sorted.get(first).is_some_and(|&v| v < node + len)
}

/// Whether `sorted` holds a value in `[node, node + len)`.
fn any_within(sorted: &[u32], node: u32, len: u32) -> bool {
    let first = sorted.partition_point(|&v| v < node);
    sorted.get(first).is_some_and(|&v| v < node + len)
}

/// The children of the container at `parent`, with their places.
fn places(doc: &Document, parent: Place) -> Vec<Place> {
    let end = parent.node + doc.nodes[parent.node as usize].subtree_len;
    let mut n = parent.n + 1;
    doc.children(parent.node as usize)
        .map(|c| {
            let node = &doc.nodes[c];
            let p = Place {
                node: c as u32,
                n,
                depth: parent.depth + 1,
                lines: node.subtree_lines,
                comma: c as u32 + node.subtree_len < end,
            };
            n += node.subtree_lines;
            p
        })
        .collect()
}

/// The opening and closing lines of a container in a group.
fn ends(doc: &Document, at: Place) -> (RowSide, RowSide) {
    if doc.nodes[at.node as usize].subtree_len == 1 {
        return (Some((at, Part::Leaf)), None);
    }
    (Some((at, Part::Open)), Some((at, Part::Close)))
}

/// Shadowed and ignored nodes of `doc`, sorted.
fn muted_nodes(doc: &Document) -> Vec<u32> {
    let mut nodes = doc.shadowed_nodes();
    if !doc.ignored_nodes().is_empty() {
        nodes.extend_from_slice(doc.ignored_nodes());
        nodes.sort_unstable();
    }
    nodes
}

fn lines(doc: &Document, node: u32) -> u64 {
    u64::from(doc.nodes[node as usize].subtree_lines)
}

/// The aligned row model of a finished diff (SPEC §14.3).
#[derive(Debug)]
pub struct View {
    options: ViewOptions,
    groups: Vec<Group>,
    folds: Vec<Fold>,
    index: OpIndex,
    /// Shadowed and ignored node indices of A and B, sorted: inside them
    /// equal hashes don't imply equal shapes.
    muted: [Vec<u32>; 2],
    /// Fully expanded row counts of pairs whose sides differ in shape.
    deep_memo: FixedMap<(u32, u32), u64>,
    /// View op index → diff op index.
    order: Vec<u32>,
    /// Diff op index → view op index.
    view_of: Vec<u32>,
    /// Per view op: the group and entry holding it (`NONE` if unplaced).
    locs: Vec<(u32, u32)>,
}

impl View {
    /// Builds the initial view (every unchanged subtree folded). Empty when
    /// either document isn't `Ready`.
    pub fn new(input: ViewInput<'_>, options: ViewOptions) -> View {
        let mut view = View {
            options,
            groups: Vec::new(),
            folds: Vec::new(),
            index: OpIndex::new(input.job),
            muted: [muted_nodes(input.a), muted_nodes(input.b)],
            deep_memo: FixedMap::default(),
            order: Vec::new(),
            view_of: Vec::new(),
            locs: Vec::new(),
        };
        view.build(input);
        view
    }

    pub fn options(&self) -> ViewOptions {
        self.options
    }

    /// Changes the options and rebuilds the view (folds collapse again).
    /// Returns the new total row count.
    pub fn set_options(&mut self, input: ViewInput<'_>, options: ViewOptions) -> u64 {
        self.options = options;
        self.build(input);
        self.total_rows()
    }

    /// Total number of rows.
    pub fn total_rows(&self) -> u64 {
        self.groups.first().map_or(0, |g| g.rows.total())
    }

    /// Number of folds created so far (fold ids are `0..fold_count()`).
    pub fn fold_count(&self) -> u32 {
        self.folds.len() as u32
    }

    // ----- building ---------------------------------------------------------------------

    fn build(&mut self, input: ViewInput<'_>) {
        self.groups.clear();
        self.folds.clear();
        self.order.clear();
        self.locs.clear();
        self.view_of = vec![NONE; input.job.ops().len()];
        self.new_group(NONE, NONE);
        if input.a.root().is_some() && input.b.root().is_some() {
            let root = |doc: &Document| Place {
                node: 0,
                n: 0,
                depth: 0,
                lines: doc.nodes[0].subtree_lines,
                comma: false,
            };
            let roots = (root(input.a), root(input.b));
            let mut tasks = Vec::new();
            let entry = self.pair_entry(input, (0, 0), roots, Mode::Changed, &mut tasks);
            self.groups[0].entries.push(entry);
            while let Some(t) = tasks.pop() {
                self.fill_group(input, t, Mode::Changed, &mut tasks);
            }
        }
        self.recount_all();
        self.number_ops(input.job.ops().len());
    }

    fn new_group(&mut self, parent: u32, slot: u32) -> u32 {
        self.groups.push(Group {
            entries: Vec::new(),
            rows: Fenwick::default(),
            parent,
            slot,
        });
        (self.groups.len() - 1) as u32
    }

    /// Lays out one container pair: opening row, aligned children, closing
    /// row.
    fn fill_group(&mut self, input: ViewInput<'_>, t: Task, mode: Mode, tasks: &mut Vec<Task>) {
        let head_kind = if t.op == NONE {
            LineKind::Same
        } else {
            LineKind::Move
        };
        // An empty container paired with a non-empty one shows `{}` on the
        // opening row and a filler on the closing row.
        let (open_a, close_a) = ends(input.a, t.a);
        let (open_b, close_b) = ends(input.b, t.b);
        let mut entries = vec![Entry::Row {
            a: open_a,
            b: open_b,
            kind: head_kind,
            op: t.op,
            badge: t.badge,
        }];
        let kids_a = places(input.a, t.a);
        let kids_b = places(input.b, t.b);
        let items = self.align(input, t.a.node, &kids_a, &kids_b, mode);
        entries.reserve(items.len() + 1);
        for item in items {
            let at = (t.group, entries.len() as u32);
            let entry = match item {
                Item::Pair(i, j) => {
                    let pair = (kids_a[i as usize], kids_b[j as usize]);
                    self.pair_entry(input, at, pair, mode, tasks)
                }
                Item::OnlyA(i) => self.side_entry(Side::A, kids_a[i as usize], LineKind::Remove),
                Item::OnlyB(j) => self.side_entry(Side::B, kids_b[j as usize], LineKind::Add),
                Item::ShadowA(i) => {
                    self.side_entry(Side::A, kids_a[i as usize], LineKind::Shadowed)
                }
                Item::ShadowB(j) => {
                    self.side_entry(Side::B, kids_b[j as usize], LineKind::Shadowed)
                }
                Item::Ignored(i, j) => Entry::Ignored {
                    a: i.map(|i| kids_a[i as usize]),
                    b: j.map(|j| kids_b[j as usize]),
                },
            };
            entries.push(entry);
        }
        entries.push(Entry::Row {
            a: close_a,
            b: close_b,
            kind: LineKind::Same,
            op: NONE,
            badge: None,
        });
        self.groups[t.group as usize].entries = entries;
    }

    fn align(
        &self,
        input: ViewInput<'_>,
        a: u32,
        kids_a: &[Place],
        kids_b: &[Place],
        mode: Mode,
    ) -> Vec<Item> {
        let na: Vec<u32> = kids_a.iter().map(|p| p.node).collect();
        let nb: Vec<u32> = kids_b.iter().map(|p| p.node).collect();
        let record = match mode {
            Mode::Changed => input.job.array_record(a),
            Mode::Unchanged { .. } => None,
        };
        align::align(input.docs(), a, (&na, &nb), record, self.options.sort_keys)
    }

    fn side_entry(&self, side: Side, at: Place, kind: LineKind) -> Entry {
        let map = match kind {
            LineKind::Remove => Some(&self.index.by_a),
            LineKind::Add => Some(&self.index.add_b),
            _ => None,
        };
        let op = map.and_then(|m| m.get(&at.node).copied()).unwrap_or(NONE);
        Entry::Side { side, at, kind, op }
    }

    /// The entry of a paired child at `(group, slot)`.
    fn pair_entry(
        &mut self,
        input: ViewInput<'_>,
        (group, slot): (u32, u32),
        (a, b): (Place, Place),
        mode: Mode,
        tasks: &mut Vec<Task>,
    ) -> Entry {
        if let Some(entry) = self.changed_entry(input, a, b) {
            return entry;
        }
        let op = self.index.move_b.get(&b.node).copied().unwrap_or(NONE);
        let badge = (op != NONE)
            .then(|| input.job.ops()[op as usize])
            .and_then(|o| Some((o.from?, o.to?)));
        let (na, nb) = (
            &input.a.nodes[a.node as usize],
            &input.b.nodes[b.node as usize],
        );
        if na.subtree_len == 1 && nb.subtree_len == 1 {
            let kind = if op == NONE {
                LineKind::Same
            } else {
                LineKind::Move
            };
            return Entry::Row {
                a: Some((a, Part::Leaf)),
                b: Some((b, Part::Leaf)),
                kind,
                op,
                badge,
            };
        }
        if mode == Mode::Changed && self.has_ops_inside(input, a.node, b.node) {
            let g = self.new_group(group, slot);
            tasks.push(Task {
                group: g,
                a,
                b,
                op,
                badge,
            });
            return Entry::Group(g);
        }
        let state = match mode {
            Mode::Unchanged { deep: true } => FoldState::Deep {
                group: None,
                rows: self.deep_rows(input, a.node, b.node),
            },
            _ => FoldState::Collapsed,
        };
        self.folds.push(Fold {
            a,
            b,
            op,
            badge,
            group,
            slot,
            state,
        });
        Entry::Fold((self.folds.len() - 1) as u32)
    }

    /// A `change` row or a `replace` entry, when the pair has one.
    fn changed_entry(&self, input: ViewInput<'_>, a: Place, b: Place) -> Option<Entry> {
        let &op = self.index.by_a.get(&a.node)?;
        match input.job.ops()[op as usize].kind {
            OpKind::Replace => Some(Entry::Replace { a, b, op }),
            OpKind::Change => Some(Entry::Row {
                a: Some((a, Part::Leaf)),
                b: Some((b, Part::Leaf)),
                kind: LineKind::Change,
                op,
                badge: self.move_badge(input, op),
            }),
            _ => None,
        }
    }

    /// The `moved from/to` badge of a changed scalar that also moved.
    fn move_badge(&self, input: ViewInput<'_>, op: u32) -> Option<(u32, u32)> {
        let &m = self.index.move_of.get(&op)?;
        let o = input.job.ops()[m as usize];
        Some((o.from?, o.to?))
    }

    fn has_ops_inside(&self, input: ViewInput<'_>, a: u32, b: u32) -> bool {
        let (la, lb) = (
            input.a.nodes[a as usize].subtree_len,
            input.b.nodes[b as usize].subtree_len,
        );
        any_inside(&self.index.nodes_a, a, la) || any_inside(&self.index.nodes_b, b, lb)
    }

    // ----- row counts -------------------------------------------------------------------

    fn fold_rows(&self, f: u32) -> u64 {
        match self.folds[f as usize].state {
            FoldState::Collapsed => 1,
            FoldState::Open(g) | FoldState::Deep { group: Some(g), .. } => {
                self.groups[g as usize].rows.total()
            }
            FoldState::Deep { group: None, rows } => rows,
        }
    }

    /// Rebuilds group `g`'s counts from its entries (its child groups must be
    /// up to date).
    fn recount(&mut self, g: u32) {
        let group = &self.groups[g as usize];
        let rows = Fenwick::from_counts(group.entries.iter().map(|e| self.entry_rows(e)));
        self.groups[g as usize].rows = rows;
    }

    /// Recounts every group. A group is always created after its parent, so
    /// going backwards visits children first.
    fn recount_all(&mut self) {
        for g in (0..self.groups.len() as u32).rev() {
            self.recount(g);
        }
    }

    /// Adds `delta` rows to entry `slot` of group `g` and its ancestors.
    fn propagate(&mut self, mut g: u32, mut slot: u32, delta: i64) {
        while g != NONE {
            let group = &mut self.groups[g as usize];
            group.rows.add(slot as usize, delta);
            (g, slot) = (group.parent, group.slot);
        }
    }

    /// Rows of a pair fully expanded: `subtree_lines` when neither side has
    /// shadowed or ignored members inside, else a walk over the aligned children
    /// (memoized; explicit stack, no recursion).
    fn deep_rows(&mut self, input: ViewInput<'_>, a: u32, b: u32) -> u64 {
        if let Some(rows) = self.simple_rows(input, a, b) {
            return rows;
        }
        let mut stack = vec![self.deep_frame(input, a, b)];
        loop {
            let top = stack.last_mut().expect("non-empty stack");
            let Some(&item) = top.items.get(top.pos) else {
                let done = stack.pop().expect("non-empty stack");
                let rows = done.acc + 2;
                self.deep_memo.insert((done.a, done.b), rows);
                match stack.last_mut() {
                    Some(parent) => parent.acc += rows,
                    None => return rows,
                }
                continue;
            };
            top.pos += 1;
            let (x, y) = match item {
                Item::Pair(i, j) => (top.kids_a[i as usize], top.kids_b[j as usize]),
                Item::OnlyA(i) | Item::ShadowA(i) => {
                    top.acc += lines(input.a, top.kids_a[i as usize]);
                    continue;
                }
                Item::OnlyB(j) | Item::ShadowB(j) => {
                    top.acc += lines(input.b, top.kids_b[j as usize]);
                    continue;
                }
                Item::Ignored(i, j) => {
                    let la = i.map_or(0, |i| lines(input.a, top.kids_a[i as usize]));
                    let lb = j.map_or(0, |j| lines(input.b, top.kids_b[j as usize]));
                    top.acc += la.max(lb);
                    continue;
                }
            };
            match self.simple_rows(input, x, y) {
                Some(rows) => top.acc += rows,
                None => stack.push(self.deep_frame(input, x, y)),
            }
        }
    }

    fn simple_rows(&self, input: ViewInput<'_>, a: u32, b: u32) -> Option<u64> {
        let (la, lb) = (
            input.a.nodes[a as usize].subtree_len,
            input.b.nodes[b as usize].subtree_len,
        );
        let plain = !any_within(&self.muted[0], a, la) && !any_within(&self.muted[1], b, lb);
        if plain || (la == 1 && lb == 1) {
            return Some(lines(input.a, a).max(lines(input.b, b)));
        }
        self.deep_memo.get(&(a, b)).copied()
    }

    fn deep_frame(&self, input: ViewInput<'_>, a: u32, b: u32) -> DeepFrame {
        let kids_a: Vec<u32> = input.a.children(a as usize).map(|c| c as u32).collect();
        let kids_b: Vec<u32> = input.b.children(b as usize).map(|c| c as u32).collect();
        let items = align::align(input.docs(), a, (&kids_a, &kids_b), None, false);
        DeepFrame {
            a,
            b,
            kids_a,
            kids_b,
            items,
            pos: 0,
            acc: 0,
        }
    }

    // ----- ops --------------------------------------------------------------------------

    /// Numbers ops in row order (a walk of the group tree).
    fn number_ops(&mut self, n_ops: usize) {
        let mut stack = vec![(0u32, 0u32)];
        while let Some((g, i)) = stack.pop() {
            let Some(&entry) = self.groups[g as usize].entries.get(i as usize) else {
                continue;
            };
            stack.push((g, i + 1));
            let op = match entry {
                Entry::Group(c) => {
                    stack.push((c, 0));
                    NONE
                }
                Entry::Row { op, .. } | Entry::Side { op, .. } | Entry::Replace { op, .. } => op,
                Entry::Fold(f) => self.folds[f as usize].op,
                Entry::Ignored { .. } => NONE,
            };
            if op == NONE {
                continue;
            }
            // A moved scalar that also differs: its move comes first, on
            // the same row, as in the diff's order.
            if let Some(&m) = self.index.move_of.get(&op) {
                self.number_op(m, (g, i));
            }
            self.number_op(op, (g, i));
        }
        // Defensive: an op the layout didn't place keeps its place in the
        // list with no row.
        for op in 0..n_ops as u32 {
            if self.view_of[op as usize] == NONE {
                self.view_of[op as usize] = self.order.len() as u32;
                self.order.push(op);
                self.locs.push((NONE, NONE));
            }
        }
    }

    /// Gives op `op` the next view number, at entry `loc`, unless it has one.
    fn number_op(&mut self, op: u32, loc: (u32, u32)) {
        if self.view_of[op as usize] == NONE {
            self.view_of[op as usize] = self.order.len() as u32;
            self.order.push(op);
            self.locs.push(loc);
        }
    }

    /// The first row of entry `slot` in group `g`.
    fn entry_row(&self, mut g: u32, mut slot: u32) -> u64 {
        let mut row = 0;
        while g != NONE {
            let group = &self.groups[g as usize];
            row += group.rows.prefix(slot as usize);
            (g, slot) = (group.parent, group.slot);
        }
        row
    }

    /// Row of op `op` (view order) in the current fold state.
    pub fn op_row(&self, op: u32) -> Option<u64> {
        let &(g, slot) = self.locs.get(op as usize)?;
        (g != NONE).then(|| self.entry_row(g, slot))
    }

    /// Row index of op `op` (view order), for jumping to it (SPEC §14.5).
    /// Ops never lie inside a collapsed fold (containers on the path to a
    /// change are always open, and a moved unchanged item carries its op on
    /// its own fold row), so no fold needs expanding.
    pub fn locate(&mut self, op: u32) -> Option<u64> {
        self.op_row(op)
    }

    /// Diff op index of view op `op`.
    pub fn diff_op(&self, op: u32) -> Option<u32> {
        self.order.get(op as usize).copied()
    }

    /// View op index of diff op `op`.
    pub fn view_op(&self, op: u32) -> Option<u32> {
        self.view_of.get(op as usize).copied()
    }

    /// JSON array of ops `[start, start + count)` in view (row) order
    /// (SPEC §12.2), limited to the first [`UI_OP_LIMIT`], with `row` set
    /// from the current fold state.
    pub fn ops_json(&self, input: ViewInput<'_>, start: usize, count: usize) -> String {
        let end = start
            .saturating_add(count)
            .min(self.order.len())
            .min(UI_OP_LIMIT);
        let sides = ops::Sides {
            a: input.a,
            b: input.b,
            paths_a: input.job.paths_a(),
            paths_b: input.job.paths_b(),
        };
        let mut out = String::from("[");
        for v in start.min(end)..end {
            if v > start {
                out.push(',');
            }
            let op = &input.job.ops()[self.order[v] as usize];
            ops::write_op(&mut out, v, op, &sides, self.op_row(v as u32));
        }
        out.push(']');
        out
    }

    /// The diff summary with `totalRows` (SPEC §16.1 `diffDone`).
    pub fn summary_json(&self, input: ViewInput<'_>) -> String {
        input.job.summary_json_with_rows(Some(self.total_rows()))
    }

    // ----- folds ------------------------------------------------------------------------

    /// Expands fold `fold` one level (SPEC §14.4). Returns the new total row
    /// count. Already expanded or unknown folds change nothing.
    pub fn expand(&mut self, input: ViewInput<'_>, fold: u32) -> u64 {
        let Some(f) = self.folds.get(fold as usize) else {
            return self.total_rows();
        };
        if !matches!(f.state, FoldState::Collapsed) || !self.is_live(f.group) {
            return self.total_rows();
        }
        let (parent, slot) = (f.group, f.slot);
        let g = self.open_fold(input, fold, Mode::Unchanged { deep: false });
        self.folds[fold as usize].state = FoldState::Open(g);
        let delta = self.groups[g as usize].rows.total() as i64 - 1;
        self.propagate(parent, slot, delta);
        self.total_rows()
    }

    /// Collapses an expanded fold back to one row (SPEC §14.4), whatever
    /// was expanded inside it. Returns the new total row count. Collapsed,
    /// unknown or hidden folds (inside a collapsed ancestor) change nothing.
    /// The fold's old group is dropped from the tree; expanding the fold
    /// again builds a fresh one.
    pub fn collapse(&mut self, fold: u32) -> u64 {
        let Some(f) = self.folds.get(fold as usize) else {
            return self.total_rows();
        };
        if matches!(f.state, FoldState::Collapsed) || !self.is_live(f.group) {
            return self.total_rows();
        }
        let (parent, slot) = (f.group, f.slot);
        let delta = 1 - self.fold_rows(fold) as i64;
        self.folds[fold as usize].state = FoldState::Collapsed;
        self.propagate(parent, slot, delta);
        self.total_rows()
    }

    /// Whether group `g` is part of the current tree: every ancestor link
    /// still points at it (a collapsed fold detaches its group).
    fn is_live(&self, mut g: u32) -> bool {
        while g != 0 {
            let Some(group) = self.groups.get(g as usize) else {
                return false;
            };
            if group.parent == NONE {
                return false;
            }
            let entry = self.groups[group.parent as usize].entries[group.slot as usize];
            let child = match entry {
                Entry::Group(c) => Some(c),
                Entry::Fold(f) => self.fold_group(f),
                _ => None,
            };
            if child != Some(g) {
                return false;
            }
            g = group.parent;
        }
        true
    }

    /// The group of an expanded fold, if built.
    fn fold_group(&self, f: u32) -> Option<u32> {
        match self.folds[f as usize].state {
            FoldState::Open(c) | FoldState::Deep { group: Some(c), .. } => Some(c),
            _ => None,
        }
    }

    /// The expanded fold whose group starts with entry `slot` of group `g`
    /// (its opening row), for the row's `open` field.
    fn opened_fold(&self, g: u32, slot: u32) -> Option<u32> {
        if slot != 0 {
            return None;
        }
        let group = &self.groups[g as usize];
        if group.parent == NONE {
            return None;
        }
        match self.groups[group.parent as usize].entries[group.slot as usize] {
            Entry::Fold(f) if self.fold_group(f) == Some(g) => Some(f),
            _ => None,
        }
    }

    /// Builds and counts the group of fold `fold`.
    fn open_fold(&mut self, input: ViewInput<'_>, fold: u32, mode: Mode) -> u32 {
        let f = &self.folds[fold as usize];
        let task = Task {
            group: NONE,
            a: f.a,
            b: f.b,
            op: f.op,
            badge: f.badge,
        };
        let g = self.new_group(f.group, f.slot);
        let mut none = Vec::new();
        self.fill_group(input, Task { group: g, ..task }, mode, &mut none);
        debug_assert!(none.is_empty());
        self.recount(g);
        g
    }

    /// Expands every fold completely. Returns the new total row count.
    /// Costs O(number of folds); groups are built lazily by [`View::rows_json`].
    pub fn expand_all(&mut self, input: ViewInput<'_>) -> u64 {
        for f in 0..self.folds.len() {
            if let FoldState::Collapsed = self.folds[f].state {
                let (a, b) = (self.folds[f].a.node, self.folds[f].b.node);
                let rows = self.deep_rows(input, a, b);
                self.folds[f].state = FoldState::Deep { group: None, rows };
            }
        }
        self.recount_all();
        self.total_rows()
    }

    /// Back to the initial state: every unchanged subtree folded. Returns
    /// the new total row count.
    pub fn collapse_unchanged(&mut self, input: ViewInput<'_>) -> u64 {
        self.build(input);
        self.total_rows()
    }

    // ----- rows -------------------------------------------------------------------------

    /// The entry holding row `row` and the offset in it, building the
    /// groups of fully expanded folds on the way.
    fn find(&mut self, input: ViewInput<'_>, row: u64) -> (u32, u32, u64) {
        let mut g = 0u32;
        let mut r = row;
        loop {
            let (slot, off) = self.groups[g as usize].rows.find(r);
            let next = match self.groups[g as usize].entries[slot] {
                Entry::Group(c) => c,
                Entry::Fold(f) => match self.folds[f as usize].state {
                    FoldState::Open(c) | FoldState::Deep { group: Some(c), .. } => c,
                    FoldState::Deep { group: None, rows } => {
                        let c = self.open_fold(input, f, Mode::Unchanged { deep: true });
                        debug_assert_eq!(self.groups[c as usize].rows.total(), rows);
                        self.folds[f as usize].state = FoldState::Deep {
                            group: Some(c),
                            rows,
                        };
                        c
                    }
                    FoldState::Collapsed => return (g, slot as u32, off),
                },
                _ => return (g, slot as u32, off),
            };
            g = next;
            r = off;
        }
    }

    /// JSON array of rows `[start, start + count)` (SPEC §14.3), formatted
    /// on request.
    pub fn rows_json(&mut self, input: ViewInput<'_>, start: u64, count: u64) -> String {
        let end = start.saturating_add(count).min(self.total_rows());
        let mut out = RowWriter::new(input);
        let mut row = start;
        while row < end {
            let (g, slot, off) = self.find(input, row);
            let entry = self.groups[g as usize].entries[slot as usize];
            out.open = self.opened_fold(g, slot);
            row += self.write_entry(&mut out, entry, off, end - row);
        }
        out.finish()
    }

    /// Writes up to `max` rows of `entry` from offset `off`; returns how
    /// many were written (at least 1).
    fn write_entry(&self, out: &mut RowWriter<'_>, entry: Entry, off: u64, max: u64) -> u64 {
        let view_op = |op: u32| (op != NONE).then(|| self.view_of[op as usize]);
        match entry {
            Entry::Row {
                a,
                b,
                kind,
                op,
                badge,
            } => {
                let line = |p: RowSide| p.map(|(at, part)| (at.line_number(part), at.line(part)));
                out.row(line(a), line(b), kind, view_op(op), badge);
                1
            }
            Entry::Side { side, at, kind, op } => out.side(side, at, kind, view_op(op), off, max),
            Entry::Replace { a, b, op } => out.both(
                (Some(a), Some(b)),
                (LineKind::Replace, view_op(op)),
                off,
                max,
            ),
            Entry::Ignored { a, b } => out.both((a, b), (LineKind::Ignored, None), off, max),
            Entry::Fold(f) => {
                let fold = &self.folds[f as usize];
                out.fold(f, fold, view_op(fold.op));
                1
            }
            Entry::Group(_) => unreachable!("find never stops at a group"),
        }
    }

    /// Row count of an entry.
    fn entry_rows(&self, e: &Entry) -> u64 {
        match *e {
            Entry::Row { .. } => 1,
            Entry::Side { at, .. } => u64::from(at.lines),
            Entry::Replace { a, b, .. } => u64::from(a.lines.max(b.lines)),
            Entry::Ignored { a, b } => {
                let rows = |p: Option<Place>| p.map_or(0, |p| p.lines);
                u64::from(rows(a).max(rows(b)))
            }
            Entry::Group(g) => self.groups[g as usize].rows.total(),
            Entry::Fold(f) => self.fold_rows(f),
        }
    }
}

struct DeepFrame {
    a: u32,
    b: u32,
    kids_a: Vec<u32>,
    kids_b: Vec<u32>,
    items: Vec<Item>,
    pos: usize,
    acc: u64,
}

/// One side of a full-height entry: its lines from an offset, if any.
struct SideCursor {
    len: u64,
    at: Option<(u32, Cursor)>,
}

impl SideCursor {
    fn new(doc: &Document, place: Option<Place>, off: u64) -> SideCursor {
        let len = place.map_or(0, |p| lines(doc, p.node));
        let at = place
            .filter(|_| off < len)
            .map(|p| (p.n, Cursor::seek(doc, p.node, p.depth, p.comma, off)));
        SideCursor { len, at }
    }

    /// Line `n` of the entry (counted from its first line), or a filler.
    fn next(&mut self, doc: &Document, n: u32) -> Option<(u32, LineRef)> {
        let (first, cursor) = self.at.as_mut()?;
        cursor.next_line(doc).map(|l| (*first + n, l))
    }
}

/// Formats rows as JSON.
struct RowWriter<'a> {
    input: ViewInput<'a>,
    out: String,
    first: bool,
    text: String,
    /// The `open` field of the next single row (an expanded fold's
    /// opening row).
    open: Option<u32>,
}

impl<'a> RowWriter<'a> {
    fn new(input: ViewInput<'a>) -> RowWriter<'a> {
        RowWriter {
            input,
            out: String::from("["),
            first: true,
            text: String::new(),
            open: None,
        }
    }

    fn finish(mut self) -> String {
        self.out.push(']');
        self.out
    }

    fn begin(&mut self) {
        if !self.first {
            self.out.push(',');
        }
        self.first = false;
    }

    /// Writes `Line | null`.
    fn line(&mut self, side: Side, line: Option<(u32, LineRef)>, kind: LineKind) {
        let Some((n, line)) = line else {
            self.out.push_str("null");
            return;
        };
        let doc = self.input.doc(side);
        self.text.clear();
        let cut = pretty::push_line(&mut self.text, doc, &line, true);
        let kind = LineKind::muted(line.muted, kind);
        write_line(&mut self.out, (n, line.depth), &self.text, kind, cut);
    }

    fn tail(&mut self, op: Option<u32>, badge: Badge) {
        self.out.push_str(",\"op\":");
        json::push_opt_u64(&mut self.out, op.map(u64::from));
        self.out.push_str(",\"fold\":null,\"open\":");
        json::push_opt_u64(&mut self.out, self.open.take().map(u64::from));
        self.out.push_str(",\"badge\":");
        write_badge(&mut self.out, badge);
        self.out.push('}');
    }

    fn row(
        &mut self,
        a: Option<(u32, LineRef)>,
        b: Option<(u32, LineRef)>,
        kind: LineKind,
        op: Option<u32>,
        badge: Badge,
    ) {
        self.begin();
        self.out.push_str("{\"l\":");
        self.line(Side::A, a, kind);
        self.out.push_str(",\"r\":");
        self.line(Side::B, b, kind);
        self.tail(op, badge);
    }

    fn side(
        &mut self,
        side: Side,
        at: Place,
        kind: LineKind,
        op: Option<u32>,
        off: u64,
        max: u64,
    ) -> u64 {
        let doc = self.input.doc(side);
        let mut cursor = Cursor::seek(doc, at.node, at.depth, at.comma, off);
        let count = max.min(lines(doc, at.node) - off);
        for k in 0..count {
            let line = cursor.next_line(doc).map(|l| (at.n + (off + k) as u32, l));
            let op = if off + k == 0 { op } else { None };
            match side {
                Side::A => self.row(line, None, kind, op, None),
                Side::B => self.row(None, line, kind, op, None),
            }
        }
        count
    }

    /// Both values full height side by side (a `replace`, or ignored
    /// members with either side possibly absent), padded with fillers.
    fn both(
        &mut self,
        (a, b): (Option<Place>, Option<Place>),
        (kind, op): (LineKind, Option<u32>),
        off: u64,
        max: u64,
    ) -> u64 {
        let (da, db) = (self.input.a, self.input.b);
        let mut ca = SideCursor::new(da, a, off);
        let mut cb = SideCursor::new(db, b, off);
        let count = max.min(ca.len.max(cb.len) - off);
        for k in 0..count {
            let n = (off + k) as u32;
            let l = ca.next(da, n);
            let r = cb.next(db, n);
            let op = if off + k == 0 { op } else { None };
            self.row(l, r, kind, op, None);
        }
        count
    }

    fn fold(&mut self, id: u32, fold: &Fold, op: Option<u32>) {
        let kind = if op.is_some() {
            LineKind::Move
        } else {
            LineKind::Same
        };
        self.open = None;
        self.begin();
        self.out.push_str("{\"l\":");
        self.fold_line(Side::A, fold.a, kind);
        self.out.push_str(",\"r\":");
        self.fold_line(Side::B, fold.b, kind);
        self.out.push_str(",\"op\":");
        json::push_opt_u64(&mut self.out, op.map(u64::from));
        let (da, db) = (self.input.a, self.input.b);
        let (la, lb) = (lines(da, fold.a.node), lines(db, fold.b.node));
        let marker = pretty::fold_marker(da.nodes[fold.a.node as usize].kind, la);
        let _ = write!(
            self.out,
            ",\"fold\":{{\"id\":{id},\"linesA\":{la},\"linesB\":{lb},\"text\":"
        );
        json::push_string(&mut self.out, format!("▸ {marker}").as_bytes());
        self.out.push_str("},\"open\":null,\"badge\":");
        write_badge(&mut self.out, fold.badge);
        self.out.push('}');
    }

    fn fold_line(&mut self, side: Side, at: Place, kind: LineKind) {
        let doc = self.input.doc(side);
        self.text.clear();
        pretty::push_fold_line(&mut self.text, doc, at.node, at.comma);
        write_line(&mut self.out, (at.n, at.depth), &self.text, kind, None);
    }
}

/// `{"n", "depth", "text", "kind", "cut"}` with a 1-based line number;
/// `cut` is the node whose value text was cut, or `null`.
fn write_line(
    out: &mut String,
    (n, depth): (u32, u32),
    text: &str,
    kind: LineKind,
    cut: Option<u32>,
) {
    let _ = write!(
        out,
        "{{\"n\":{},\"depth\":{depth},\"text\":",
        u64::from(n) + 1
    );
    json::push_string(out, text.as_bytes());
    let _ = write!(out, ",\"kind\":\"{}\",\"cut\":", kind.as_str());
    json::push_opt_u64(out, cut.map(u64::from));
    out.push('}');
}

/// `{"l": "moved to [j]", "r": "moved from [i]"}` or `null`.
fn write_badge(out: &mut String, badge: Badge) {
    match badge {
        Some((from, to)) => {
            let _ = write!(
                out,
                "{{\"l\":\"moved to [{to}]\",\"r\":\"moved from [{from}]\"}}"
            );
        }
        None => out.push_str("null"),
    }
}
