//! Objects (SPEC §10.4).

use super::hasher::{FixedMap, fixed_map};
use super::{DiffJob, Docs, Op, OpKind, Work, side};
use crate::path::Segment;
use crate::tape::flags;

/// Linear key scan when either object has at most this many members.
const LINEAR_MAX: usize = 8;
const NONE: u32 = u32::MAX;

/// Whether member `am` of A and member `bm` of B have the same decoded key.
fn keys_equal(d: Docs<'_>, am: u32, bm: u32) -> bool {
    let (na, nb) = (&d.a.nodes[am as usize], &d.b.nodes[bm as usize]);
    let (ka, kb) = (&d.a.keys[na.key as usize], &d.b.keys[nb.key as usize]);
    if ka.hash64 != kb.hash64 {
        return false;
    }
    if (na.flags | nb.flags) & flags::KEY_HAS_ESCAPES == 0 {
        return d.a.key_raw(ka) == d.b.key_raw(kb);
    }
    d.a.key_decoded(na.key) == d.b.key_decoded(nb.key)
}

/// Finds B members by key: linear scan, or `key_hash64 → member` with a
/// collision chain.
enum Finder {
    Linear,
    Map {
        heads: FixedMap<u64, u32>,
        next: Vec<u32>,
    },
}

impl Finder {
    fn new(d: Docs<'_>, a_len: usize, mb: &[u32]) -> Finder {
        if a_len <= LINEAR_MAX || mb.len() <= LINEAR_MAX {
            return Finder::Linear;
        }
        let mut heads = fixed_map::<u64, u32>(mb.len());
        let mut next = vec![NONE; mb.len()];
        for (pos, &bm) in mb.iter().enumerate().rev() {
            let h = d.b.keys[d.b.nodes[bm as usize].key as usize].hash64;
            if let Some(old) = heads.insert(h, pos as u32) {
                next[pos] = old;
            }
        }
        Finder::Map { heads, next }
    }

    fn find(&self, d: Docs<'_>, am: u32, mb: &[u32]) -> Option<usize> {
        match self {
            Finder::Linear => mb.iter().position(|&bm| keys_equal(d, am, bm)),
            Finder::Map { heads, next } => {
                let h = d.a.keys[d.a.nodes[am as usize].key as usize].hash64;
                let mut pos = *heads.get(&h)?;
                while pos != NONE {
                    if keys_equal(d, am, mb[pos as usize]) {
                        return Some(pos as usize);
                    }
                    pos = next[pos as usize];
                }
                None
            }
        }
    }
}

/// For each A member (in order), the position in `mb` of the
/// B member with the same key, or `u32::MAX` (SPEC §10.4 step 2).
pub(crate) fn match_members(d: Docs<'_>, ma: &[u32], mb: &[u32]) -> Vec<u32> {
    let finder = Finder::new(d, ma.len(), mb);
    ma.iter()
        .map(|&am| finder.find(d, am, mb).map_or(NONE, |pos| pos as u32))
        .collect()
}

impl DiffJob {
    pub(super) fn diff_object(&mut self, d: Docs<'_>, a: usize, b: usize, pa: u32, pb: u32) -> u64 {
        let mut ma = std::mem::take(&mut self.members_a);
        let mut mb = std::mem::take(&mut self.members_b);
        let mut matched = std::mem::take(&mut self.matched);
        ma.clear();
        ma.extend(d.a.compared_children(a).map(|c| c as u32));
        mb.clear();
        mb.extend(d.b.compared_children(b).map(|c| c as u32));
        matched.clear();
        matched.resize(mb.len(), false);
        let finder = Finder::new(d, ma.len(), &mb);
        for &am in &ma {
            match finder.find(d, am, &mb) {
                Some(pos) => {
                    matched[pos] = true;
                    self.member_pair(d, am, mb[pos], pa, pb);
                }
                None => self.member_only(OpKind::Remove, am, d.a.nodes[am as usize].key, pa),
            }
        }
        for (pos, &bm) in mb.iter().enumerate() {
            if !matched[pos] {
                self.member_only(OpKind::Add, bm, d.b.nodes[bm as usize].key, pb);
            }
        }
        self.flush_entries();
        let units = 1 + (ma.len() + 2 * mb.len()) as u64;
        self.members_a = ma;
        self.members_b = mb;
        self.matched = matched;
        units
    }

    fn member_pair(&mut self, d: Docs<'_>, am: u32, bm: u32, pa: u32, pb: u32) {
        let (x, y) = (&d.a.nodes[am as usize], &d.b.nodes[bm as usize]);
        if x.hash == y.hash {
            return;
        }
        let (ka, kb) = (Segment::Key(x.key), Segment::Key(y.key));
        let (pa, pb) = self.push_paths(pa, ka, pb, kb);
        self.entries.push(Work::Pair {
            a: am,
            b: bm,
            pa,
            pb,
        });
    }

    /// A `remove` (A member) or `add` (B member) for the whole member.
    fn member_only(&mut self, kind: OpKind, node: u32, key: u32, parent: u32) {
        let arena = if kind == OpKind::Add {
            &mut self.paths_b
        } else {
            &mut self.paths_a
        };
        let path = arena.push(parent, Segment::Key(key));
        let s = side(node as usize, path);
        let (a, b) = if kind == OpKind::Add {
            (None, s)
        } else {
            (s, None)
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
