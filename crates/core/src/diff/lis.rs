//! Longest increasing subsequence with a secondary weight (SPEC §10.8):
//! among the longest chains, prefer the one with the most exact pairs.
//! O(P log P) with a Fenwick tree of prefix maxima.

const NONE: u32 = u32::MAX;

/// `items[k] = (j, exact)` in increasing A order, with distinct `j`.
/// Returns, per item, whether it is in the chosen chain.
pub(crate) fn weighted_lis(items: &[(u32, bool)]) -> Vec<bool> {
    let p = items.len();
    let mut in_lis = vec![false; p];
    if p == 0 {
        return in_lis;
    }
    if items.windows(2).all(|w| w[0].0 < w[1].0) {
        in_lis.fill(true);
        return in_lis;
    }
    let mut order: Vec<u32> = (0..p as u32).collect();
    order.sort_unstable_by_key(|&k| items[k as usize].0);
    let mut rank = vec![0u32; p];
    for (r, &k) in order.iter().enumerate() {
        rank[k as usize] = r as u32;
    }
    let mut tree = vec![(0u64, NONE); p + 1];
    let mut prev = vec![NONE; p];
    let mut best = (0u64, NONE);
    for k in 0..p {
        let (score, pred) = query(&tree, rank[k] as usize);
        let here = score + (1 << 32) + u64::from(items[k].1);
        prev[k] = pred;
        update(&mut tree, rank[k] as usize + 1, (here, k as u32));
        if here > best.0 {
            best = (here, k as u32);
        }
    }
    let mut k = best.1;
    while k != NONE {
        in_lis[k as usize] = true;
        k = prev[k as usize];
    }
    in_lis
}

/// Maximum over Fenwick positions `1..=r` (ranks `< r`).
fn query(tree: &[(u64, u32)], mut r: usize) -> (u64, u32) {
    let mut best = (0u64, NONE);
    while r > 0 {
        if tree[r].0 > best.0 {
            best = tree[r];
        }
        r &= r - 1;
    }
    best
}

fn update(tree: &mut [(u64, u32)], mut pos: usize, value: (u64, u32)) {
    while pos < tree.len() {
        if value.0 > tree[pos].0 {
            tree[pos] = value;
        }
        pos += pos.isolate_lowest_one();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn chain(items: &[(u32, bool)]) -> Vec<u32> {
        weighted_lis(items)
            .iter()
            .zip(items)
            .filter(|(f, _)| **f)
            .map(|(_, it)| it.0)
            .collect()
    }

    #[test]
    fn longest_chain() {
        let items: Vec<(u32, bool)> = [3, 1, 4, 5, 9, 2, 6].iter().map(|&j| (j, true)).collect();
        assert_eq!(chain(&items), vec![3, 4, 5, 9]);
    }

    #[test]
    fn prefers_exact_pairs_among_equal_lengths() {
        // Pairs (0,1) non-exact and (1,0) exact: one must move.
        assert_eq!(chain(&[(1, false), (0, true)]), vec![0]);
        assert_eq!(chain(&[(1, true), (0, false)]), vec![1]);
        // Length still wins over exactness.
        assert_eq!(chain(&[(2, true), (0, false), (1, false)]), vec![0, 1]);
    }
}
