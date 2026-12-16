//! Exact matching of array items by hash (SPEC §10.5 step 2): Myers' O(ND)
//! diff in linear space with a snake-step budget, and a patience fallback.
//!
//! To keep the diff symmetric (swapping A and B swaps adds and removes and
//! nothing else), the matcher always runs in a canonical orientation: the
//! shorter sequence first, ties broken by lexicographic hash order, and the
//! result is transposed back when needed.

use super::hasher::fixed_map;
use super::lis::weighted_lis;

/// Myers budget per array, in snake steps (SPEC §10.5).
pub const MYERS_BUDGET: u64 = 20_000_000;

/// Result of matching two hash sequences.
#[derive(Debug, Default)]
pub(crate) struct Matches {
    /// `(i, j)` pairs, increasing in both coordinates.
    pub pairs: Vec<(u32, u32)>,
    /// Snake steps (Myers) or comparable work (patience) spent.
    pub steps: u64,
    /// The Myers budget ran out and patience matching was used.
    pub patience: bool,
}

/// Matches `a` and `b` (the middle parts of two arrays) with the given
/// Myers budget, in one go.
#[cfg(test)]
pub(crate) fn match_items(a: &[u128], b: &[u128], budget: u64) -> Matches {
    let mut matcher = Matcher::new(a, b, budget);
    loop {
        if let Some(m) = matcher.advance(a, b, u64::MAX) {
            return m;
        }
    }
}

/// A resumable matching of two hash sequences (SPEC §10.1): Myers runs in
/// slices of at most `limit` snake steps per [`Matcher::advance`] call, so a
/// large array is matched across several `diff_step` calls. The patience
/// fallback runs in one go (it is O(N log N)).
#[derive(Debug)]
pub(crate) struct Matcher {
    swap: bool,
    myers: Myers,
}

impl Matcher {
    pub(crate) fn new(a: &[u128], b: &[u128], budget: u64) -> Matcher {
        let swap = (b.len(), b) < (a.len(), a);
        let (n, m) = if swap {
            (b.len(), a.len())
        } else {
            (a.len(), b.len())
        };
        Matcher {
            swap,
            myers: Myers::new(n, m, budget),
        }
    }

    /// Snake steps spent so far.
    pub(crate) fn steps(&self) -> u64 {
        self.myers.total_steps()
    }

    /// Runs up to about `limit` more snake steps; returns the matches once
    /// finished. `a` and `b` must be the sequences given to [`Matcher::new`].
    pub(crate) fn advance(&mut self, a: &[u128], b: &[u128], limit: u64) -> Option<Matches> {
        let (x, y) = if self.swap { (b, a) } else { (a, b) };
        let mut m = match self.myers.advance(x, y, limit)? {
            Ok(()) => {
                let mut m = std::mem::take(&mut self.myers.out);
                m.pairs.sort_unstable();
                m
            }
            Err(()) => {
                let mut m = patience(x, y);
                m.steps += self.myers.total_steps();
                m
            }
        };
        if self.swap {
            for p in &mut m.pairs {
                *p = (p.1, p.0);
            }
            m.pairs.sort_unstable();
        }
        Some(m)
    }
}

// ----- Myers -------------------------------------------------------------------------

/// A sub-problem: half-open ranges of `a` and `b`.
type Range4 = (usize, usize, usize, usize);

/// Linear-space Myers with an explicit stack of sub-problems, resumable
/// between middle-snake rounds. The pairs come out unordered.
#[derive(Debug)]
struct Myers {
    budget: u64,
    out: Matches,
    stack: Vec<Range4>,
    /// The sub-problem whose middle snake is being searched.
    current: Option<(Range4, BisectState)>,
    v1: Vec<isize>,
    v2: Vec<isize>,
}

impl Myers {
    fn new(n: usize, m: usize, budget: u64) -> Myers {
        Myers {
            budget,
            out: Matches::default(),
            stack: vec![(0, n, 0, m)],
            current: None,
            v1: Vec::new(),
            v2: Vec::new(),
        }
    }

    fn total_steps(&self) -> u64 {
        self.out.steps + self.current.as_ref().map_or(0, |(_, s)| s.steps)
    }

    /// `None` when paused after about `limit` steps, `Some(Ok)` when done,
    /// `Some(Err)` when the budget ran out.
    fn advance(&mut self, a: &[u128], b: &[u128], limit: u64) -> Option<Result<(), ()>> {
        let pause_at = self.total_steps().saturating_add(limit);
        loop {
            if self.current.is_none() {
                let Some(range) = self.stack.pop() else {
                    return Some(Ok(()));
                };
                if !self.trim(a, b, range) {
                    continue;
                }
            }
            if self.total_steps() >= pause_at {
                return None;
            }
            let ((a0, a1, b0, b1), mut state) = self.current.take()?;
            let mut bis = Bisect {
                a: &a[a0..a1],
                b: &b[b0..b1],
                v1: &mut self.v1,
                v2: &mut self.v2,
                s: &mut state,
            };
            let over = self.budget.saturating_sub(self.out.steps);
            let pause = pause_at.saturating_sub(self.out.steps);
            match bis.run(over, pause) {
                Round::Paused => {
                    self.current = Some(((a0, a1, b0, b1), state));
                    return None;
                }
                Round::Over => {
                    self.out.steps += state.steps;
                    return Some(Err(()));
                }
                Round::Split(split) => {
                    self.out.steps += state.steps;
                    if let Some((x, y)) = split {
                        self.stack.push((a0 + x, a1, b0 + y, b1));
                        self.stack.push((a0, a0 + x, b0, b0 + y));
                    }
                }
            }
        }
    }

    /// Matches the common ends of a sub-problem; if something is left on
    /// both sides, starts its middle-snake search and returns `true`.
    fn trim(&mut self, a: &[u128], b: &[u128], (mut a0, mut a1, mut b0, mut b1): Range4) -> bool {
        while a0 < a1 && b0 < b1 && a[a0] == b[b0] {
            self.out.pairs.push((a0 as u32, b0 as u32));
            a0 += 1;
            b0 += 1;
        }
        while a0 < a1 && b0 < b1 && a[a1 - 1] == b[b1 - 1] {
            a1 -= 1;
            b1 -= 1;
            self.out.pairs.push((a1 as u32, b1 as u32));
        }
        self.out.steps += 1;
        if a0 == a1 || b0 == b1 {
            return false;
        }
        let state = BisectState::new(a1 - a0, b1 - b0, &mut self.v1, &mut self.v2);
        self.current = Some(((a0, a1, b0, b1), state));
        true
    }
}

/// Outcome of a slice of middle-snake search.
enum Round {
    Paused,
    Over,
    Split(Option<(usize, usize)>),
}

/// The resumable state of one middle-snake search.
#[derive(Debug)]
struct BisectState {
    n: isize,
    m: isize,
    off: isize,
    delta: isize,
    front: bool,
    k1s: isize,
    k1e: isize,
    k2s: isize,
    k2e: isize,
    /// The next `d` to explore.
    d: isize,
    steps: u64,
}

impl BisectState {
    fn new(n: usize, m: usize, v1: &mut Vec<isize>, v2: &mut Vec<isize>) -> BisectState {
        let n = n as isize;
        let m = m as isize;
        let max_d = (n + m + 1) / 2;
        let len = (2 * max_d + 2) as usize;
        v1.clear();
        v1.resize(len, -1);
        v2.clear();
        v2.resize(len, -1);
        v1[(max_d + 1) as usize] = 0;
        v2[(max_d + 1) as usize] = 0;
        BisectState {
            n,
            m,
            off: max_d,
            delta: n - m,
            front: (n - m) % 2 != 0,
            k1s: 0,
            k1e: 0,
            k2s: 0,
            k2e: 0,
            d: 0,
            steps: 0,
        }
    }
}

/// Middle-snake search (Myers 1986, §4b) on sequences that differ in their
/// first and last elements, over a [`BisectState`].
struct Bisect<'a> {
    a: &'a [u128],
    b: &'a [u128],
    v1: &'a mut Vec<isize>,
    v2: &'a mut Vec<isize>,
    s: &'a mut BisectState,
}

impl Bisect<'_> {
    /// Explores further values of `d`. `Over` once more than `over` steps
    /// are spent; `Paused` (resumable) once `pause` steps are reached.
    fn run(&mut self, over: u64, pause: u64) -> Round {
        while self.s.d < self.s.off {
            if self.s.steps > over {
                return Round::Over;
            }
            if self.s.steps >= pause {
                return Round::Paused;
            }
            let d = self.s.d;
            self.s.d += 1;
            if let Some(s) = self.forward(d).or_else(|| self.backward(d)) {
                return Round::Split(self.proper(s));
            }
        }
        Round::Split(None)
    }

    /// Rejects a degenerate split that would not shrink the problem.
    fn proper(&self, (x, y): (isize, isize)) -> Option<(usize, usize)> {
        let degenerate = (x <= 0 && y <= 0) || (x >= self.s.n && y >= self.s.m);
        (!degenerate).then_some((x as usize, y as usize))
    }

    fn in_range(&self, k: isize) -> bool {
        k >= 0 && (k as usize) < self.v1.len()
    }

    fn start_x(v: &[isize], ko: usize, k: isize, d: isize) -> isize {
        if k == -d || (k != d && v[ko - 1] < v[ko + 1]) {
            v[ko + 1]
        } else {
            v[ko - 1] + 1
        }
    }

    fn forward(&mut self, d: isize) -> Option<(isize, isize)> {
        let (n, m, off) = (self.s.n, self.s.m, self.s.off);
        let mut steps = 0u64;
        let mut k1 = -d + self.s.k1s;
        let mut found = None;
        while k1 <= d - self.s.k1e {
            let ko = (off + k1) as usize;
            let x0 = Self::start_x(self.v1, ko, k1, d);
            let x1 = x0 + snake_len(self.a, self.b, x0, x0 - k1, false);
            let y1 = x1 - k1;
            steps += (x1 - x0) as u64 + 1;
            self.v1[ko] = x1;
            if x1 > n {
                self.s.k1e += 2;
            } else if y1 > m {
                self.s.k1s += 2;
            } else if self.s.front && self.overlaps_backward(k1, x1) {
                found = Some((x1, y1));
                break;
            }
            k1 += 2;
        }
        self.s.steps += steps;
        found
    }

    fn overlaps_backward(&self, k1: isize, x1: isize) -> bool {
        let k2o = self.s.off + self.s.delta - k1;
        self.in_range(k2o) && self.v2[k2o as usize] != -1 && x1 >= self.s.n - self.v2[k2o as usize]
    }

    fn backward(&mut self, d: isize) -> Option<(isize, isize)> {
        let (n, m, off) = (self.s.n, self.s.m, self.s.off);
        let mut steps = 0u64;
        let mut k2 = -d + self.s.k2s;
        let mut found = None;
        while k2 <= d - self.s.k2e {
            let ko = (off + k2) as usize;
            let x0 = Self::start_x(self.v2, ko, k2, d);
            let x2 = x0 + snake_len(self.a, self.b, x0, x0 - k2, true);
            let y2 = x2 - k2;
            steps += (x2 - x0) as u64 + 1;
            self.v2[ko] = x2;
            if x2 > n {
                self.s.k2e += 2;
            } else if y2 > m {
                self.s.k2s += 2;
            } else if !self.s.front
                && let Some(split) = self.overlaps_forward(k2, x2)
            {
                found = Some(split);
                break;
            }
            k2 += 2;
        }
        self.s.steps += steps;
        found
    }

    fn overlaps_forward(&self, k2: isize, x2: isize) -> Option<(isize, isize)> {
        let k1o = self.s.off + self.s.delta - k2;
        if !self.in_range(k1o) || self.v1[k1o as usize] == -1 {
            return None;
        }
        let x1 = self.v1[k1o as usize];
        let y1 = self.s.off + x1 - k1o;
        (x1 >= self.s.n - x2).then_some((x1, y1))
    }
}

/// Length of the diagonal run of equal items starting at `(x, y)`, read
/// from the ends of the sequences when `reverse` is set.
#[inline]
fn snake_len(a: &[u128], b: &[u128], x: isize, y: isize, reverse: bool) -> isize {
    let (x, y) = (x.max(0) as usize, y.max(0) as usize);
    if x >= a.len() || y >= b.len() {
        return 0;
    }
    let (ra, rb) = (a.len() - x, b.len() - y);
    let len = if reverse {
        a[..ra]
            .iter()
            .rev()
            .zip(b[..rb].iter().rev())
            .take_while(|(p, q)| p == q)
            .count()
    } else {
        a[x..]
            .iter()
            .zip(&b[y..])
            .take_while(|(p, q)| p == q)
            .count()
    };
    len as isize
}

// ----- patience ----------------------------------------------------------------------

/// Patience matching: hashes that occur exactly once on each side are
/// anchors; the LIS of the anchors by B position gives the pairs.
fn patience(a: &[u128], b: &[u128]) -> Matches {
    // hash -> (count in a, index in a, count in b, index in b)
    let mut seen = fixed_map::<u128, (u32, u32, u32, u32)>(a.len() + b.len());
    for (i, h) in a.iter().enumerate() {
        let e = seen.entry(*h).or_insert((0, 0, 0, 0));
        e.0 += 1;
        e.1 = i as u32;
    }
    for (j, h) in b.iter().enumerate() {
        if let Some(e) = seen.get_mut(h) {
            e.2 += 1;
            e.3 = j as u32;
        }
    }
    let anchors: Vec<(u32, u32)> = a
        .iter()
        .filter_map(|h| {
            let e = seen[h];
            (e.0 == 1 && e.2 == 1).then_some((e.1, e.3))
        })
        .collect();
    let items: Vec<(u32, bool)> = anchors.iter().map(|&(_, j)| (j, true)).collect();
    let keep = weighted_lis(&items);
    let pairs = anchors
        .into_iter()
        .zip(keep)
        .filter_map(|(p, k)| k.then_some(p))
        .collect();
    let n = (a.len() + b.len()) as u64;
    Matches {
        pairs,
        steps: n * u64::from(n.max(2).ilog2()),
        patience: true,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn lcs_len(a: &[u128], b: &[u128]) -> usize {
        let mut dp = vec![vec![0usize; b.len() + 1]; a.len() + 1];
        for i in (0..a.len()).rev() {
            for j in (0..b.len()).rev() {
                dp[i][j] = if a[i] == b[j] {
                    dp[i + 1][j + 1] + 1
                } else {
                    dp[i + 1][j].max(dp[i][j + 1])
                };
            }
        }
        dp[0][0]
    }

    fn check(a: &[u128], b: &[u128]) {
        let m = match_items(a, b, MYERS_BUDGET);
        assert!(!m.patience);
        assert_eq!(m.pairs.len(), lcs_len(a, b), "{a:?} {b:?}");
        for w in m.pairs.windows(2) {
            assert!(w[0].0 < w[1].0 && w[0].1 < w[1].1);
        }
        for &(i, j) in &m.pairs {
            assert_eq!(a[i as usize], b[j as usize]);
        }
    }

    #[test]
    fn myers_finds_an_lcs() {
        let mut seed = 7u64;
        let mut next = || {
            seed = seed
                .wrapping_mul(6364136223846793005)
                .wrapping_add(1442695040888963407);
            (seed >> 33) as u128 % 4
        };
        for len_a in 0..12 {
            for len_b in 0..12 {
                let a: Vec<u128> = (0..len_a).map(|_| next()).collect();
                let b: Vec<u128> = (0..len_b).map(|_| next()).collect();
                check(&a, &b);
            }
        }
        check(&[1, 2, 3, 4, 5], &[5, 4, 3, 2, 1]);
        check(&[1, 2, 3], &[4, 5, 6]);
    }

    #[test]
    fn falls_back_to_patience_over_budget() {
        let a: Vec<u128> = (0..200).collect();
        let b: Vec<u128> = (0..200).rev().collect();
        let m = match_items(&a, &b, 100);
        assert!(m.patience);
        assert_eq!(m.pairs.len(), 1);
    }

    #[test]
    fn sliced_matching_equals_one_shot() {
        let mut seed = 11u64;
        let mut next = || {
            seed = seed
                .wrapping_mul(6364136223846793005)
                .wrapping_add(1442695040888963407);
            (seed >> 33) as u128 % 6
        };
        for budget in [40, MYERS_BUDGET] {
            for len in [5usize, 30, 120] {
                let a: Vec<u128> = (0..len).map(|_| next()).collect();
                let b: Vec<u128> = (0..len + 3).map(|_| next()).collect();
                let whole = match_items(&a, &b, budget);
                let mut matcher = Matcher::new(&a, &b, budget);
                let mut calls = 0;
                let sliced = loop {
                    calls += 1;
                    if let Some(m) = matcher.advance(&a, &b, 3) {
                        break m;
                    }
                };
                assert_eq!(sliced.pairs, whole.pairs);
                assert_eq!(sliced.patience, whole.patience);
                assert!(len < 30 || calls > 1);
            }
        }
    }
}
