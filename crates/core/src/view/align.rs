//! Alignment of one container pair's children into row order (SPEC §14.4).

use crate::diff::object::match_members;
use crate::diff::{ArrayRecord, Docs, removal_anchors};
use crate::tape::{Document, Kind};

const NONE: u32 = u32::MAX;

/// One aligned child. Indices point into the children lists (all children,
/// shadowed members included) of the A and B containers.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Item {
    Pair(u32, u32),
    OnlyA(u32),
    OnlyB(u32),
    /// A shadowed member of A, shown on the left only.
    ShadowA(u32),
    /// A shadowed member of B, shown on the right only.
    ShadowB(u32),
    /// Ignored members (SPEC §8.5), paired by key when both sides have one.
    Ignored(Option<u32>, Option<u32>),
}

/// The children of a container pair in row order. `record` is the diff's
/// pairing when the arrays differ (else items pair by position).
pub(super) fn align(
    d: Docs<'_>,
    a: u32,
    (kids_a, kids_b): (&[u32], &[u32]),
    record: Option<&ArrayRecord>,
    sort_keys: bool,
) -> Vec<Item> {
    if d.a.nodes[a as usize].kind != Kind::Object {
        return match record {
            Some(rec) => array_items(rec, kids_a.len() as u32, kids_b.len() as u32),
            None => positional(kids_a.len() as u32, kids_b.len() as u32),
        };
    }
    let items = object_items(d, kids_a, kids_b);
    if sort_keys {
        sorted(d, items, kids_a, kids_b)
    } else {
        items
    }
}

fn positional(n: u32, m: u32) -> Vec<Item> {
    let common = n.min(m);
    let mut out: Vec<Item> = (0..common).map(|k| Item::Pair(k, k)).collect();
    out.extend((common..n).map(Item::OnlyA));
    out.extend((common..m).map(Item::OnlyB));
    out
}

/// Arrays in B order: the common prefix, the middle as the diff laid it out
/// (removed items after the nearest earlier paired A item), the suffix.
fn array_items(rec: &ArrayRecord, n: u32, m: u32) -> Vec<Item> {
    let p = rec.p;
    let s = n - p - rec.pair_a.len() as u32;
    let mut out: Vec<Item> = (0..p).map(|k| Item::Pair(k, k)).collect();
    let removed = removal_anchors(&rec.pair_a);
    let mut r = 0;
    let mut removes_until = |out: &mut Vec<Item>, key: u32| {
        while let Some(&(k, i)) = removed.get(r) {
            if k != key {
                break;
            }
            out.push(Item::OnlyA(p + i));
            r += 1;
        }
    };
    removes_until(&mut out, 0);
    for (j, &i) in rec.pair_b.iter().enumerate() {
        let j = j as u32;
        if i == NONE {
            out.push(Item::OnlyB(p + j));
            continue;
        }
        out.push(Item::Pair(p + i, p + j));
        removes_until(&mut out, j + 1);
    }
    out.extend((0..s).map(|k| Item::Pair(n - s + k, m - s + k)));
    out
}

fn is_shadowed(doc: &Document, node: u32) -> bool {
    doc.nodes[node as usize].is_shadowed()
}

/// For each B child (by index into `kids_b`), the indices of B's shadowed
/// members it overrides; empty when B has none. Winners are the
/// non-shadowed members, ignored ones included.
fn shadows_by_winner(d: Docs<'_>, kids_b: &[u32]) -> Vec<Vec<u32>> {
    let (shadowed, winners): (Vec<u32>, Vec<u32>) =
        (0..kids_b.len() as u32).partition(|&k| is_shadowed(d.b, kids_b[k as usize]));
    if shadowed.is_empty() {
        return Vec::new();
    }
    let nodes: Vec<u32> = shadowed.iter().map(|&k| kids_b[k as usize]).collect();
    let live: Vec<u32> = winners.iter().map(|&k| kids_b[k as usize]).collect();
    let own = Docs { a: d.b, b: d.b };
    let mut out = vec![Vec::new(); kids_b.len()];
    for (k, pos) in match_members(own, &nodes, &live).into_iter().enumerate() {
        if let Some(&w) = winners.get(pos as usize) {
            out[w as usize].push(shadowed[k]);
        }
    }
    out
}

/// One side's object members split by role: compared (live) and ignored,
/// as indices into the children list.
struct Members {
    live: Vec<u32>,
    ignored: Vec<u32>,
}

impl Members {
    fn new(doc: &Document, kids: &[u32]) -> Members {
        let mut m = Members {
            live: Vec::new(),
            ignored: Vec::new(),
        };
        for (k, &node) in kids.iter().enumerate() {
            let n = &doc.nodes[node as usize];
            if n.is_ignored() {
                m.ignored.push(k as u32);
            } else if !n.is_shadowed() {
                m.live.push(k as u32);
            }
        }
        m
    }
}

fn nodes_of(kids: &[u32], list: &[u32]) -> Vec<u32> {
    list.iter().map(|&k| kids[k as usize]).collect()
}

/// Pairing state of an object pair's layout.
struct ObjectLayout {
    b: Members,
    /// Per live (ignored) A member, the position of its B partner among
    /// B's live (ignored) members, or `NONE`.
    live_match: Vec<u32>,
    ignored_match: Vec<u32>,
    /// B children already placed, by index.
    placed_b: Vec<bool>,
    before: Vec<Vec<u32>>,
    out: Vec<Item>,
}

impl ObjectLayout {
    /// Emits the shadowed B members overridden by B child `k`, then `item`.
    fn push_b(&mut self, k: u32, item: Item) {
        self.placed_b[k as usize] = true;
        if let Some(list) = self.before.get(k as usize) {
            self.out.extend(list.iter().map(|&s| Item::ShadowB(s)));
        }
        self.out.push(item);
    }

    /// The partner of the next live or ignored A member.
    fn partner(&self, ignored: bool, cursor: usize) -> Option<u32> {
        let (matches, list) = if ignored {
            (&self.ignored_match, &self.b.ignored)
        } else {
            (&self.live_match, &self.b.live)
        };
        let pos = matches[cursor];
        (pos != NONE).then(|| list[pos as usize])
    }
}

/// Objects: A's member order (shadowed A members in place), then B-only
/// members in B order. A shadowed B member comes right before the member
/// that overrides it. Ignored members pair among themselves and show as
/// [`Item::Ignored`] (SPEC §14.4).
fn object_items(d: Docs<'_>, kids_a: &[u32], kids_b: &[u32]) -> Vec<Item> {
    let (a, b) = (Members::new(d.a, kids_a), Members::new(d.b, kids_b));
    let live_match = match_members(d, &nodes_of(kids_a, &a.live), &nodes_of(kids_b, &b.live));
    let ignored_match = match_members(
        d,
        &nodes_of(kids_a, &a.ignored),
        &nodes_of(kids_b, &b.ignored),
    );
    let mut l = ObjectLayout {
        b,
        live_match,
        ignored_match,
        placed_b: vec![false; kids_b.len()],
        before: shadows_by_winner(d, kids_b),
        out: Vec::with_capacity(kids_a.len() + kids_b.len()),
    };
    let (mut live, mut ignored) = (0, 0);
    for (i, &node) in kids_a.iter().enumerate() {
        let i = i as u32;
        let n = &d.a.nodes[node as usize];
        if n.is_shadowed() {
            l.out.push(Item::ShadowA(i));
        } else if n.is_ignored() {
            match l.partner(true, ignored) {
                Some(k) => l.push_b(k, Item::Ignored(Some(i), Some(k))),
                None => l.out.push(Item::Ignored(Some(i), None)),
            }
            ignored += 1;
        } else {
            match l.partner(false, live) {
                Some(k) => l.push_b(k, Item::Pair(i, k)),
                None => l.out.push(Item::OnlyA(i)),
            }
            live += 1;
        }
    }
    for (k, &node) in kids_b.iter().enumerate() {
        let k = k as u32;
        let n = &d.b.nodes[node as usize];
        if l.placed_b[k as usize] || n.is_shadowed() {
            continue;
        }
        let item = if n.is_ignored() {
            Item::Ignored(None, Some(k))
        } else {
            Item::OnlyB(k)
        };
        l.push_b(k, item);
    }
    l.out
}

/// "Sort keys": members ordered by decoded key bytes on both sides; ties
/// keep the unsorted order (so a shadowed member stays before its winner).
fn sorted(d: Docs<'_>, items: Vec<Item>, kids_a: &[u32], kids_b: &[u32]) -> Vec<Item> {
    let key = |item: &Item| -> Vec<u8> {
        let (doc, node) = match *item {
            Item::Pair(i, _) | Item::OnlyA(i) | Item::ShadowA(i) => (d.a, kids_a[i as usize]),
            Item::OnlyB(j) | Item::ShadowB(j) | Item::Ignored(None, Some(j)) => {
                (d.b, kids_b[j as usize])
            }
            Item::Ignored(Some(i), _) => (d.a, kids_a[i as usize]),
            Item::Ignored(None, None) => return Vec::new(),
        };
        doc.key_decoded(doc.nodes[node as usize].key).into_owned()
    };
    let mut keyed: Vec<(Vec<u8>, usize, Item)> = items
        .into_iter()
        .enumerate()
        .map(|(k, item)| (key(&item), k, item))
        .collect();
    keyed.sort_by(|x, y| (&x.0, x.1).cmp(&(&y.0, y.1)));
    keyed.into_iter().map(|(_, _, item)| item).collect()
}
