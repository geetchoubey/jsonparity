//! A Fenwick (binary indexed) tree of row counts: prefix sums, point
//! updates and "which entry holds row r" in O(log n).

#[derive(Debug, Default)]
pub(super) struct Fenwick {
    /// 1-based tree; `tree[0]` is unused.
    tree: Vec<u64>,
    total: u64,
}

impl Fenwick {
    /// Builds the tree from per-entry counts in O(n).
    pub(super) fn from_counts(counts: impl Iterator<Item = u64>) -> Fenwick {
        let mut tree = vec![0];
        tree.extend(counts);
        let total = tree.iter().sum();
        let n = tree.len();
        for i in 1..n {
            let parent = i + i.isolate_lowest_one();
            if parent < n {
                tree[parent] += tree[i];
            }
        }
        Fenwick { tree, total }
    }

    pub(super) fn len(&self) -> usize {
        self.tree.len() - 1
    }

    pub(super) fn total(&self) -> u64 {
        self.total
    }

    /// Sum of the counts of entries `[0, i)`.
    pub(super) fn prefix(&self, i: usize) -> u64 {
        let mut i = i;
        let mut sum = 0;
        while i > 0 {
            sum += self.tree[i];
            i &= i - 1;
        }
        sum
    }

    /// Adds `delta` (wrapping, so negative deltas work) to entry `i`.
    pub(super) fn add(&mut self, i: usize, delta: i64) {
        self.total = self.total.wrapping_add_signed(delta);
        let mut i = i + 1;
        while i < self.tree.len() {
            self.tree[i] = self.tree[i].wrapping_add_signed(delta);
            i += i.isolate_lowest_one();
        }
    }

    /// The entry holding row `r` (`r < total`) and the row's offset in it.
    /// Entries with a count of 0 are never returned.
    pub(super) fn find(&self, r: u64) -> (usize, u64) {
        let n = self.len();
        let mut pos = 0;
        let mut rest = r;
        let mut step = if n == 0 {
            0
        } else {
            1 << (usize::BITS - 1 - n.leading_zeros())
        };
        while step > 0 {
            let next = pos + step;
            if next <= n && self.tree[next] <= rest {
                pos = next;
                rest -= self.tree[next];
            }
            step >>= 1;
        }
        (pos, rest)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn prefix_find_and_update() {
        let counts = [1u64, 0, 5, 2, 1, 1, 0, 3];
        let mut f = Fenwick::from_counts(counts.iter().copied());
        assert_eq!(f.total(), 13);
        let mut acc = 0;
        for (i, &c) in counts.iter().enumerate() {
            assert_eq!(f.prefix(i), acc);
            for off in 0..c {
                assert_eq!(f.find(acc + off), (i, off));
            }
            acc += c;
        }
        f.add(1, 4);
        f.add(2, -5);
        assert_eq!(f.total(), 12);
        assert_eq!(f.find(1), (1, 0));
        assert_eq!(f.find(5), (3, 0));
        assert_eq!(f.prefix(8), 12);
    }
}
