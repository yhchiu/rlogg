//! Compact sets of line numbers.

use roaring::RoaringTreemap;
use std::ops::Range;

/// A sorted, compressed set of line numbers. Takes at most about one bit per
/// line of the file, and far less when matches are rare.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct LineSet(RoaringTreemap);

impl LineSet {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn len(&self) -> u64 {
        self.0.len()
    }

    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    pub fn contains(&self, line: u64) -> bool {
        self.0.contains(line)
    }

    pub fn insert(&mut self, line: u64) -> bool {
        self.0.insert(line)
    }

    pub fn remove(&mut self, line: u64) -> bool {
        self.0.remove(line)
    }

    /// Removes `line` and everything after it.
    pub fn truncate(&mut self, line: u64) {
        self.0.remove_range(line..);
    }

    /// Adds lines that are sorted and come after all present ones.
    pub fn append(&mut self, lines: impl IntoIterator<Item = u64>) {
        let result = self.0.append(lines);
        debug_assert!(result.is_ok(), "lines must be sorted");
    }

    /// The line at position `n`, counting from 0.
    pub fn nth(&self, n: u64) -> Option<u64> {
        self.0.select(n)
    }

    /// Number of lines in the set that are smaller than `line`.
    pub fn count_before(&self, line: u64) -> u64 {
        line.checked_sub(1).map_or(0, |l| self.0.rank(l))
    }

    pub fn count_in(&self, lines: Range<u64>) -> u64 {
        self.0.range_cardinality(lines)
    }

    pub fn iter(&self) -> impl Iterator<Item = u64> + '_ {
        self.0.iter()
    }

    /// Iterates from the first line that is not smaller than `line`.
    pub fn iter_from(&self, line: u64) -> impl Iterator<Item = u64> + '_ {
        let mut iter = self.0.iter();
        iter.advance_to(line);
        iter
    }
}

impl FromIterator<u64> for LineSet {
    fn from_iter<I: IntoIterator<Item = u64>>(iter: I) -> Self {
        LineSet(iter.into_iter().collect())
    }
}

/// The union of a large set and a few extra lines, such as matches and marks.
///
/// Only the extra lines are stored, so the large set is never copied. Build it
/// again after either set changes.
#[derive(Clone, Debug, Default)]
pub struct Union {
    /// Lines that are only in the small set, with their position in the union.
    extra: Vec<(u64, u64)>,
}

impl Union {
    pub fn new(large: &LineSet, small: &LineSet) -> Self {
        let extra = small
            .iter()
            .filter(|&line| !large.contains(line))
            .enumerate()
            .map(|(i, line)| (large.count_before(line) + i as u64, line))
            .collect();
        Union { extra }
    }

    pub fn len(&self, large: &LineSet) -> u64 {
        large.len() + self.extra.len() as u64
    }

    pub fn is_empty(&self, large: &LineSet) -> bool {
        self.len(large) == 0
    }

    pub fn nth(&self, large: &LineSet, n: u64) -> Option<u64> {
        match self.extra.binary_search_by_key(&n, |&(at, _)| at) {
            Ok(i) => Some(self.extra[i].1),
            Err(i) => large.nth(n - i as u64),
        }
    }

    pub fn count_before(&self, large: &LineSet, line: u64) -> u64 {
        large.count_before(line) + self.extra.partition_point(|&(_, l)| l < line) as u64
    }
}

/// Uncompressed set of small numbers: the lines of one block.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct BitSet {
    words: Vec<u64>,
}

impl BitSet {
    pub fn insert(&mut self, bit: usize) {
        let word = bit / 64;
        if word >= self.words.len() {
            self.words.resize(word + 1, 0);
        }
        self.words[word] |= 1 << (bit % 64);
    }

    pub fn is_empty(&self) -> bool {
        self.words.iter().all(|&w| w == 0)
    }

    pub fn iter(&self) -> impl Iterator<Item = usize> + '_ {
        self.words.iter().enumerate().flat_map(|(i, &word)| {
            std::iter::successors(Some(word), |&w| (w != 0).then(|| w & (w - 1)))
                .take_while(|&w| w != 0)
                .map(move |w| i * 64 + w.trailing_zeros() as usize)
        })
    }

    pub fn union(mut self, other: &BitSet) -> BitSet {
        if self.words.len() < other.words.len() {
            self.words.resize(other.words.len(), 0);
        }
        for (a, b) in self.words.iter_mut().zip(&other.words) {
            *a |= b;
        }
        self
    }

    pub fn intersection(mut self, other: &BitSet) -> BitSet {
        self.words.truncate(other.words.len());
        for (a, b) in self.words.iter_mut().zip(&other.words) {
            *a &= b;
        }
        self
    }

    /// All numbers below `len` that are not in this set.
    pub fn complement(mut self, len: usize) -> BitSet {
        self.words.resize(len.div_ceil(64), 0);
        for word in &mut self.words {
            *word = !*word;
        }
        if !len.is_multiple_of(64) {
            if let Some(last) = self.words.last_mut() {
                *last &= (1 << (len % 64)) - 1;
            }
        }
        self
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use proptest::prelude::*;
    use std::collections::BTreeSet;

    #[test]
    fn line_set_positions() {
        let set: LineSet = [2, 5, 9_000_000_000].into_iter().collect();
        assert_eq!(set.nth(1), Some(5));
        assert_eq!(set.nth(3), None);
        assert_eq!(set.count_before(0), 0);
        assert_eq!(set.count_before(5), 1);
        assert_eq!(set.count_before(6), 2);
        assert_eq!(set.count_in(3..9_000_000_001), 2);
        assert_eq!(set.iter_from(3).collect::<Vec<_>>(), [5, 9_000_000_000]);
    }

    proptest! {
        #[test]
        fn union_equals_a_merged_set(
            large in proptest::collection::btree_set(0..200u64, 0..80),
            small in proptest::collection::btree_set(0..200u64, 0..20),
        ) {
            let merged: Vec<u64> = large.union(&small).copied().collect();
            let large: LineSet = large.into_iter().collect();
            let small: LineSet = small.into_iter().collect();
            let union = Union::new(&large, &small);
            prop_assert_eq!(union.len(&large), merged.len() as u64);
            for (i, &line) in merged.iter().enumerate() {
                prop_assert_eq!(union.nth(&large, i as u64), Some(line));
                prop_assert_eq!(union.count_before(&large, line), i as u64);
            }
            prop_assert_eq!(union.nth(&large, merged.len() as u64), None);
        }

        #[test]
        fn bit_set_operations(
            a in proptest::collection::btree_set(0..300usize, 0..100),
            b in proptest::collection::btree_set(0..300usize, 0..100),
        ) {
            let set = |s: &BTreeSet<usize>| {
                let mut bits = BitSet::default();
                s.iter().for_each(|&i| bits.insert(i));
                bits
            };
            let list = |s: BitSet| s.iter().collect::<BTreeSet<_>>();
            prop_assert_eq!(list(set(&a)), a.clone());
            prop_assert_eq!(list(set(&a).union(&set(&b))), &a | &b);
            prop_assert_eq!(list(set(&a).intersection(&set(&b))), &a & &b);
            let rest: BTreeSet<usize> = (0..300).filter(|i| !a.contains(i)).collect();
            prop_assert_eq!(list(set(&a).complement(300)), rest);
        }
    }
}
